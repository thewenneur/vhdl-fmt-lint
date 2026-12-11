// VS Code client for the vfl language server (`vfl lsp`).
//
// The server does the work: diagnostics, quick fixes, formatting,
// navigation, rename, completion and code generation. This file finds the
// `vfl` binary (or offers to download the release of its own version),
// starts it over stdio, one server per workspace folder in a multi-root
// workspace, and restarts it when its settings change. It passes it the
// user's own lint preset and format style, over the `vfl.toml`, asks it
// for generated code and config files, shows its state and the `vfl.toml`
// in effect in the language status, and drops format on type unless
// `vfl.format.onType` is set. Documentation and diagrams are generated on
// demand by running `vfl doc`, never on the server's hot path.

import { execFile } from "node:child_process";
import * as crypto from "node:crypto";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  State,
} from "vscode-languageclient/node";
import { OPEN_PAGE_COMMAND, noPageNote, pageTitle, webviewHtml } from "./docview";
import { registerHierarchy } from "./hierarchy";
import {
  anyDownload,
  downloadAsset,
  downloadServer,
  downloadedServer,
  isNewer,
  latestVersion,
  release,
  releaseTarget,
} from "./download";

const INSTALL_URL = "https://github.com/thewenneur/vhdl-fmt-lint#installation";
const LANGUAGES = ["vhdl", "verilog", "systemverilog"];
/**
 * FPGA vendor files the server lints: Quartus settings, SDC and XDC
 * constraints, and Tcl scripts when a Tcl extension names them so.
 */
const VENDOR_LANGUAGES = ["quartus", "sdc", "lpf", "cst"];
const SERVED_LANGUAGES = [...LANGUAGES, ...VENDOR_LANGUAGES, "tcl"];
/** The config file names, in the order the server prefers them. */
const CONFIG_FILES = ["vfl.toml", ".vfl.toml"];

/**
 * The command of the "N instances" code lenses (`vfl::SHOW_REFERENCES` in
 * the server): internal, so registered through this constant.
 */
const SHOW_REFERENCES_COMMAND = "vfl.showReferences";

/** The kinds of inlay hints, as `vfl.inlayHints.*` settings and server keys. */
const INLAY_HINTS: [string, string][] = [
  ["ports", "ports"],
  ["generics", "generics"],
  ["parameters", "parameters"],
  ["portTypes", "port_types"],
];

/**
 * The language servers, by the workspace folder they serve (its URI), or
 * by "" for the one server of a workspace with one folder or none.
 */
const clients = new Map<string, LanguageClient>();
/** The servers being started, so that each starts once. */
const starting = new Map<string, Promise<void>>();
let output: vscode.LogOutputChannel;
let extensionContext: vscode.ExtensionContext;
let serverStatus: vscode.LanguageStatusItem;
let configStatus: vscode.LanguageStatusItem;

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  extensionContext = context;
  output = vscode.window.createOutputChannel("vfl", { log: true });
  serverStatus = vscode.languages.createLanguageStatusItem("vfl.server", LANGUAGES);
  serverStatus.name = "vfl language server";
  configStatus = vscode.languages.createLanguageStatusItem("vfl.config", LANGUAGES);
  void checkForUpdate();
  configStatus.name = "vfl config file";
  const configWatcher = vscode.workspace.createFileSystemWatcher("**/{vfl,.vfl}.toml");
  context.subscriptions.push(
    output,
    serverStatus,
    configStatus,
    configWatcher,
    configWatcher.onDidCreate(updateStatus),
    configWatcher.onDidDelete(updateStatus),
    vscode.window.onDidChangeActiveTextEditor(updateStatus),
    vscode.workspace.onDidOpenTextDocument((doc) => void ensureClient(doc)),
    vscode.workspace.onDidChangeWorkspaceFolders(() => void restart()),
    vscode.commands.registerCommand("vfl.restartServer", restart),
    vscode.commands.registerCommand("vfl.showOutput", () =>
      (activeClient()?.outputChannel ?? output).show(true),
    ),
    vscode.commands.registerCommand("vfl.fixAll", () =>
      vscode.commands.executeCommand("editor.action.codeAction", {
        kind: "source.fixAll.vfl",
        apply: "first",
      }),
    ),
    vscode.commands.registerCommand("vfl.updateHeader", () =>
      vscode.commands.executeCommand("editor.action.sourceAction", {
        kind: "source.vfl.header",
        apply: "first",
      }),
    ),
    vscode.commands.registerCommand("vfl.generateFixtures", () => {
      // The server offers the action on a selection: a caret alone stands
      // for its line.
      const editor = vscode.window.activeTextEditor;
      if (editor?.selection.isEmpty) {
        const line = editor.document.lineAt(editor.selection.active.line).range;
        editor.selection = new vscode.Selection(line.start, line.end);
      }
      return vscode.commands.executeCommand("editor.action.codeAction", {
        kind: "refactor.rewrite.fixture",
        apply: "first",
      });
    }),
    vscode.commands.registerCommand("vfl.toggleFormatOnType", () => toggleSwitch("onType", "type")),
    vscode.commands.registerCommand("vfl.toggleFormatOnSave", () => toggleSwitch("onSave", "save")),
    vscode.workspace.onWillSaveTextDocument(formatOnSave),
    vscode.commands.registerCommand("vfl.insertInstance", (entity?: string) =>
      insertGenerated("instance", entity),
    ),
    vscode.commands.registerCommand("vfl.insertComponentInstance", (entity?: string) =>
      insertGenerated("component-instance", entity),
    ),
    vscode.commands.registerCommand("vfl.insertComponent", (entity?: string) =>
      insertGenerated("component", entity),
    ),
    vscode.commands.registerCommand("vfl.generateTestbench", generateTestbench),
    vscode.commands.registerCommand("vfl.generateConfig", generateConfig),
    vscode.commands.registerCommand("vfl.generateDocs", generateDocs),
    vscode.commands.registerCommand("vfl.generateSpec", generateSpec),
    vscode.commands.registerCommand("vfl.showDiagrams", showDiagrams),
    // The Design Hierarchy view asks the running server.
    registerHierarchy(() => {
      const client = activeClient();
      return client?.isRunning() ? client : undefined;
    }),
    // The target of the links between pages in the diagrams view.
    vscode.commands.registerCommand(OPEN_PAGE_COMMAND, openDocPage),
    vscode.commands.registerCommand(SHOW_REFERENCES_COMMAND, showReferences),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (diagrams && LANGUAGES.includes(doc.languageId) && doc.uri.scheme === "file") {
        void refreshDiagrams();
      }
    }),
    vscode.window.onDidChangeActiveColorTheme(() => {
      if (diagrams) {
        renderDiagrams(diagrams);
      }
    }),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("vfl.server")) {
        void restart();
      } else if (
        e.affectsConfiguration("vfl.lint.preset") ||
        e.affectsConfiguration("vfl.verilog") ||
        e.affectsConfiguration("vfl.config") ||
        e.affectsConfiguration("vfl.configFile") ||
        e.affectsConfiguration("vfl.format") ||
        e.affectsConfiguration("vfl.inlayHints")
      ) {
        for (const client of clients.values()) {
          if (client.isRunning()) {
            void client.sendNotification("workspace/didChangeConfiguration", {
              settings: editorSettings(),
            });
          }
        }
      }
    }),
  );
  await startAll();
}

export async function deactivate(): Promise<void> {
  await stopAll();
}

// Language servers.

/** Starts the servers the workspace needs now; others start with their first file. */
async function startAll(): Promise<void> {
  const folders = vscode.workspace.workspaceFolders ?? [];
  const keys = new Set<string>();
  if (folders.length <= 1) {
    // As with a single folder, a server from the start.
    keys.add("");
  } else {
    for (const folder of outermostFolders()) {
      if (hasConfig(folder.uri.fsPath)) {
        keys.add(folder.uri.toString());
      }
    }
  }
  for (const doc of vscode.workspace.textDocuments) {
    const key = clientKey(doc);
    if (key !== undefined) {
      keys.add(key);
    }
  }
  await Promise.all([...keys].map(startClient));
  updateStatus();
}

/** Starts the server of `doc`'s folder if it is a VHDL or Verilog file. */
async function ensureClient(doc: vscode.TextDocument): Promise<void> {
  const key = clientKey(doc);
  if (key !== undefined) {
    await startClient(key);
  }
}

/** Which server serves `doc`: see `clients`. */
function clientKey(doc: vscode.TextDocument): string | undefined {
  // A Tcl script alone does not start the server.
  if (doc.uri.scheme !== "file" || ![...LANGUAGES, ...VENDOR_LANGUAGES].includes(doc.languageId)) {
    return undefined;
  }
  return folderKey(doc.uri);
}

function folderKey(uri: vscode.Uri): string | undefined {
  if ((vscode.workspace.workspaceFolders?.length ?? 0) <= 1) {
    return "";
  }
  const folder = vscode.workspace.getWorkspaceFolder(uri);
  return folder && outermost(folder).uri.toString();
}

/** The workspace folders that are not inside another one. */
function outermostFolders(): vscode.WorkspaceFolder[] {
  const folders = vscode.workspace.workspaceFolders ?? [];
  return folders.filter((f) => outermost(f) === f);
}

/** The outermost workspace folder holding `folder`: nested folders share its server. */
function outermost(folder: vscode.WorkspaceFolder): vscode.WorkspaceFolder {
  const inside = (outer: vscode.WorkspaceFolder) => {
    const rel = path.relative(outer.uri.fsPath, folder.uri.fsPath);
    return outer.uri.scheme === folder.uri.scheme && !rel.startsWith("..") && !path.isAbsolute(rel);
  };
  const outers = (vscode.workspace.workspaceFolders ?? []).filter(inside);
  return outers.sort((a, b) => a.uri.fsPath.length - b.uri.fsPath.length)[0] ?? folder;
}

function folderOf(key: string): vscode.WorkspaceFolder | undefined {
  if (key === "") {
    return vscode.workspace.workspaceFolders?.[0];
  }
  return vscode.workspace.workspaceFolders?.find((f) => f.uri.toString() === key);
}

function startClient(key: string): Promise<void> {
  if (clients.has(key)) {
    return Promise.resolve();
  }
  let pending = starting.get(key);
  if (!pending) {
    pending = createClient(key).finally(() => starting.delete(key));
    starting.set(key, pending);
  }
  return pending;
}

async function createClient(key: string): Promise<void> {
  const folder = folderOf(key);
  const command = await serverCommand(folder);
  if (!command || clients.has(key)) {
    updateStatus();
    return;
  }

  // No `transport`: with one, the client appends `--stdio`, which `vfl lsp`
  // rejects. Without, it speaks over stdio all the same.
  const run = {
    command,
    args: ["lsp"],
    options: { env: serverEnv(folder), cwd: folder?.uri.fsPath },
  };
  const serverOptions: ServerOptions = { run, debug: run };
  // The server reads files from disk by path, so only real files; in a
  // multi-root workspace, only those of its folder.
  const pattern = key === "" ? undefined : `${folder!.uri.fsPath.replace(/\\/g, "/")}/**/*`;
  const clientOptions: LanguageClientOptions = {
    documentSelector: SERVED_LANGUAGES.map((language) => ({
      scheme: "file",
      language,
      ...(pattern ? { pattern } : {}),
    })),
    workspaceFolder: key === "" ? undefined : folder,
    outputChannel: output,
    initializationOptions: editorSettings,
    middleware: {
      // `editor.formatOnType` is on for VHDL and Verilog by default; this
      // setting decides.
      provideOnTypeFormattingEdits: (document, position, ch, options, token, next) =>
        vscode.workspace.getConfiguration("vfl", document).get<boolean>("format.onType", false)
          ? next(document, position, ch, options, token)
          : [],
    },
  };

  const name = key === "" ? "vfl Language Server" : `vfl Language Server (${folder!.name})`;
  output.info(`Starting ${command} lsp${key === "" ? "" : ` for ${folder!.uri.fsPath}`}`);
  const client = new LanguageClient("vfl", name, serverOptions, clientOptions);
  clients.set(key, client);
  client.onDidChangeState(updateStatus);
  updateStatus();
  try {
    await client.start();
  } catch (err) {
    if (clients.get(key) === client) {
      clients.delete(key);
    }
    void vscode.window.showErrorMessage(`vfl: the language server failed to start: ${err}`);
  }
  updateStatus();
}

/** The server of the file in front, else the only one, else the first running. */
function activeClient(): LanguageClient | undefined {
  const doc = vscode.window.activeTextEditor?.document;
  const key = doc?.uri.scheme === "file" ? folderKey(doc.uri) : undefined;
  if (key !== undefined && clients.get(key)?.isRunning()) {
    return clients.get(key);
  }
  const all = [...clients.values()];
  return all.length === 1 ? all[0] : all.find((c) => c.isRunning());
}

/** The running server for a request, or an error message and undefined. */
function runningClient(): LanguageClient | undefined {
  const client = activeClient();
  if (!client?.isRunning()) {
    void vscode.window.showErrorMessage("vfl: the language server is not running.");
    return undefined;
  }
  return client;
}

/** The `vfl.toml` sections whose keys have a `vfl.<section>.<key>` setting. */
const KEY_SECTIONS = ["format", "verilog"];

/** The keys of `[section]` that have a `vfl.<section>.<key>` setting. */
function sectionKeys(section: string): string[] {
  const properties = extensionContext.extension.packageJSON.contributes.configuration.properties;
  const prefix = `vfl.${section}.`;
  return Object.keys(properties)
    .filter((name) => name.startsWith(prefix) && name !== "vfl.format.onType" && name !== "vfl.format.onSave")
    .map((name) => name.slice(prefix.length));
}

/** `vfl.toml` keys as `section.key = value` lines' text, for the status. */
function flatten(table: Record<string, unknown>, prefix = ""): string[] {
  return Object.entries(table).flatMap(([key, value]) =>
    value !== null && typeof value === "object" && !Array.isArray(value) && !(prefix === "format.blank_lines.")
      ? flatten(value as Record<string, unknown>, `${prefix}${key}.`)
      : [`${prefix}${key} = ${JSON.stringify(value)}`],
  );
}

/**
 * The user's own settings the server applies over the `vfl.toml`, as
 * `vfl.toml` keys under `config` (only the ones set); and the kinds of inlay hints the user
 * turned on or off, which win over `[lsp.inlay_hints]` in `vfl.toml`.
 */
function editorSettings(): {
  config: Record<string, unknown>;
  inlayHints: Record<string, boolean>;
} {
  const settings = vscode.workspace.getConfiguration("vfl");
  // Only the hints set somewhere: the others follow the project.
  const inlayHints: Record<string, boolean> = {};
  for (const [setting, key] of INLAY_HINTS) {
    const value = settings.inspect<boolean>(`inlayHints.${setting}`);
    const set = value?.workspaceFolderValue ?? value?.workspaceValue ?? value?.globalValue;
    if (set !== undefined) {
      inlayHints[key] = set;
    }
  }
  // Only the keys the user set: `vfl.toml` gives the others. `vfl.config`
  // holds any key; the settings of single keys win over it.
  // A copy: VS Code's value is read-only (and cannot be structured-cloned).
  const config: Record<string, unknown> = JSON.parse(JSON.stringify(settings.get("config") ?? {}));
  const put = (path: string[], value: unknown) => {
    let table = config;
    for (const part of path.slice(0, -1)) {
      const inner = table[part];
      table[part] = inner !== null && typeof inner === "object" ? inner : {};
      table = table[part] as Record<string, unknown>;
    }
    table[path[path.length - 1]] = value;
  };
  // A file of the user's under all that: the server reads it, at each reload.
  const file = settings.get<string>("configFile", "").trim();
  if (file) {
    const folder = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
    config.extends = path.isAbsolute(file) || file.startsWith("~") || !folder ? file : path.join(folder, file);
  }
  const preset = settings.get<string>("lint.preset", "");
  if (preset) {
    put(["lint", "preset"], preset);
  }
  // Every `[format]` key has a `vfl.format.<key>` setting (`align.scope`...),
  // and `mode`, `include_dirs` and `defines` of `[verilog]` a `vfl.verilog.<key>` one.
  for (const section of KEY_SECTIONS) {
    for (const key of sectionKeys(section)) {
      const value = settings.inspect(`${section}.${key}`);
      const set = value?.workspaceFolderValue ?? value?.workspaceValue ?? value?.globalValue;
      if (set !== undefined && set !== null && set !== "") {
        put([section, ...key.split(".")], set);
      }
    }
  }
  return { config, inlayHints };
}

/**
 * Shows the instances a code lens counts, in VS Code's references view:
 * the server sends them as LSP values.
 */
async function showReferences(
  uri: string,
  position: { line: number; character: number },
  locations: { uri: string; range: { start: typeof position; end: typeof position } }[],
): Promise<void> {
  const asPosition = (p: typeof position) => new vscode.Position(p.line, p.character);
  await vscode.commands.executeCommand(
    "editor.action.showReferences",
    vscode.Uri.parse(uri),
    asPosition(position),
    (locations ?? []).map(
      (l) =>
        new vscode.Location(
          vscode.Uri.parse(l.uri),
          new vscode.Range(asPosition(l.range.start), asPosition(l.range.end)),
        ),
    ),
  );
}

async function reportMissingServer(): Promise<void> {
  const choice = await vscode.window.showErrorMessage(
    "vfl: could not find the `vfl` executable. Install it, or set `vfl.server.path`.",
    "Open Settings",
    "How to Install",
  );
  if (choice === "Open Settings") {
    void vscode.commands.executeCommand("workbench.action.openSettings", "vfl.server.path");
  } else if (choice === "How to Install") {
    void vscode.env.openExternal(vscode.Uri.parse(INSTALL_URL));
  }
}

/** The environment of `vfl`: the extension host's, plus `vfl.server.extraEnv`. */
function serverEnv(folder?: vscode.WorkspaceFolder): NodeJS.ProcessEnv {
  const extraEnv = vscode.workspace
    .getConfiguration("vfl", folder)
    .get<Record<string, string>>("server.extraEnv", {});
  return { ...process.env, ...extraEnv };
}

async function stopAll(): Promise<void> {
  const running = [...clients.values()];
  clients.clear();
  await Promise.all(running.map((c) => (c.isRunning() ? c.stop() : undefined)));
  updateStatus();
}

async function restart(): Promise<void> {
  await stopAll();
  await startAll();
}

// The server binary.

/** The extension's version: the release whose binary it downloads. */
function extensionVersion(): string {
  return extensionContext.extension.packageJSON.version as string;
}

/** Where downloaded binaries go. */
function downloadDir(): string {
  return path.join(extensionContext.globalStorageUri.fsPath, "server");
}

/**
 * The `vfl` executable to run: the setting, else `PATH`, else
 * `~/.cargo/bin`, else the release binary downloaded earlier.
 */
function findServer(folder?: vscode.WorkspaceFolder): string | undefined {
  const exe = process.platform === "win32" ? "vfl.exe" : "vfl";
  const setting = vscode.workspace.getConfiguration("vfl", folder).get<string>("server.path", "").trim();
  if (setting) {
    const resolved = expand(setting, folder);
    if (isFile(resolved)) {
      return resolved;
    }
    output.info(`vfl.server.path points to ${resolved}, which is not a file`);
    return undefined;
  }
  const dirs = (process.env.PATH ?? "").split(path.delimiter).filter(Boolean);
  dirs.push(path.join(os.homedir(), ".cargo", "bin"));
  const found = dirs.map((dir) => path.join(dir, exe)).find(isFile);
  const target = releaseTarget(process.platform, process.arch);
  return found ?? (target && downloadedServer(downloadDir(), extensionVersion(), target));
}

/** The download offered in this session, so that it is offered once. */
let offer: Promise<string | undefined> | undefined;

/**
 * The `vfl` executable to run, after offering to download it when there is
 * none and `vfl.server.path` is not set. Undefined after saying why.
 */
async function serverCommand(folder?: vscode.WorkspaceFolder): Promise<string | undefined> {
  const found = findServer(folder);
  if (found) {
    return found;
  }
  const setting = vscode.workspace.getConfiguration("vfl", folder).get<string>("server.path", "").trim();
  const target = releaseTarget(process.platform, process.arch);
  if (setting || !target) {
    void reportMissingServer();
    return undefined;
  }
  // The extension was updated after the user chose to download the server:
  // download the server of the new version without asking again.
  offer ??= anyDownload(downloadDir()) ? download(target) : offerDownload(target);
  return offer;
}

// Updates.

/** When the latest release was last looked up, in `globalState`. */
const LAST_UPDATE_CHECK = "vfl.lastUpdateCheck";
const UPDATE_INTERVAL_MS = 24 * 60 * 60 * 1000;

/**
 * Installs the `.vsix` of the latest GitHub release when it is newer than
 * this extension, at most once a day, unless `vfl.update.automatic` is off.
 * Off the hot path: it runs once at activation and never waits on a server.
 */
async function checkForUpdate(): Promise<void> {
  const automatic = vscode.workspace.getConfiguration("vfl").get<boolean>("update.automatic", true);
  const last = extensionContext.globalState.get<number>(LAST_UPDATE_CHECK, 0);
  if (
    !automatic ||
    // Marketplace build (release.yml sets it): VS Code updates it, ours would fight that.
    extensionContext.extension.packageJSON.vflStore ||
    extensionContext.extensionMode !== vscode.ExtensionMode.Production ||
    Date.now() - last < UPDATE_INTERVAL_MS
  ) {
    return;
  }
  await extensionContext.globalState.update(LAST_UPDATE_CHECK, Date.now());
  try {
    const latest = await latestVersion();
    if (!isNewer(latest, extensionVersion())) {
      return;
    }
    const file = `vfl-${latest}.vsix`;
    const vsix = path.join(extensionContext.globalStorageUri.fsPath, file);
    fs.mkdirSync(path.dirname(vsix), { recursive: true });
    fs.writeFileSync(vsix, await downloadAsset(latest, file));
    await vscode.commands.executeCommand("workbench.extensions.installExtension", vscode.Uri.file(vsix));
    fs.rmSync(vsix, { force: true });
    output.info(`Updated the extension to vfl ${latest}`);
    const choice = await vscode.window.showInformationMessage(
      `vfl was updated to ${latest}. Reload the window to use it.`,
      "Reload",
    );
    if (choice === "Reload") {
      void vscode.commands.executeCommand("workbench.action.reloadWindow");
    }
  } catch (err) {
    // Offline, say: try again at the next start.
    output.warn(`Checking for a vfl update: ${err}`);
    await extensionContext.globalState.update(LAST_UPDATE_CHECK, last);
  }
}

async function offerDownload(target: string): Promise<string | undefined> {
  const version = extensionVersion();
  const choice = await vscode.window.showInformationMessage(
    `vfl: the \`vfl\` executable was not found. Download vfl ${version} for this platform from ` +
      "its GitHub release? It is checked against the release's SHA256SUMS and kept with the extension.",
    "Download",
    "Open Settings",
    "How to Install",
  );
  if (choice === "Open Settings") {
    void vscode.commands.executeCommand("workbench.action.openSettings", "vfl.server.path");
  } else if (choice === "How to Install") {
    void vscode.env.openExternal(vscode.Uri.parse(INSTALL_URL));
  }
  if (choice !== "Download") {
    return undefined;
  }
  return download(target);
}

async function download(target: string): Promise<string | undefined> {
  const version = extensionVersion();
  const archive = release(version, target).archive;
  try {
    const binary = await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: `vfl: downloading ${archive}` },
      () => downloadServer(downloadDir(), version, target),
    );
    output.info(`Downloaded ${binary}`);
    return binary;
  } catch (err) {
    output.error(`Downloading ${archive}: ${err}`);
    void vscode.window.showErrorMessage(
      `vfl: could not download ${archive}: ${err instanceof Error ? err.message : err}`,
    );
    // Offer it again next time, the network may be back.
    offer = undefined;
    return undefined;
  }
}

/**
 * Expands `~` and `${workspaceFolder}`; a relative path is taken from the
 * workspace folder: `folder`, else that of the file in front, else the first.
 */
function expand(value: string, folder?: vscode.WorkspaceFolder): string {
  const active = vscode.window.activeTextEditor?.document.uri;
  const dir = (
    folder ??
    (active && vscode.workspace.getWorkspaceFolder(active)) ??
    vscode.workspace.workspaceFolders?.[0]
  )?.uri.fsPath;
  let result = value.replace(/\$\{workspaceFolder\}/g, dir ?? "");
  if (result === "~" || result.startsWith("~/") || result.startsWith("~\\")) {
    result = path.join(os.homedir(), result.slice(1));
  }
  if (!path.isAbsolute(result) && dir) {
    result = path.join(dir, result);
  }
  return result;
}

function isFile(file: string): boolean {
  try {
    return fs.statSync(file).isFile();
  } catch {
    return false;
  }
}

// Language status: the server and the config file of the file in front.

/** The config file nearest to `file`, as the server finds them. */
function nearestConfig(file: string): string | undefined {
  for (let dir = path.dirname(file); ; dir = path.dirname(dir)) {
    const found = CONFIG_FILES.map((name) => path.join(dir, name)).find(isFile);
    if (found || path.dirname(dir) === dir) {
      return found;
    }
  }
}

function hasConfig(dir: string): boolean {
  return CONFIG_FILES.some((name) => isFile(path.join(dir, name)));
}

function updateStatus(): void {
  if (!serverStatus) {
    return;
  }
  const doc = vscode.window.activeTextEditor?.document;
  const key = doc?.uri.scheme === "file" ? folderKey(doc.uri) : undefined;
  const client = key !== undefined ? clients.get(key) : undefined;
  const restartCommand = { title: "Restart", command: "vfl.restartServer" };
  serverStatus.busy = false;
  serverStatus.severity = vscode.LanguageStatusSeverity.Information;
  if (key !== undefined && starting.has(key) && !client) {
    serverStatus.text = "vfl";
    serverStatus.detail = "finding the language server";
    serverStatus.busy = true;
  } else if (client?.state === State.Running) {
    const version = client.initializeResult?.serverInfo?.version;
    serverStatus.text = version ? `vfl ${version}` : "vfl";
    serverStatus.detail = "language server running";
  } else if (client?.state === State.Starting) {
    serverStatus.text = "vfl";
    serverStatus.detail = "language server starting";
    serverStatus.busy = true;
  } else {
    serverStatus.text = "vfl";
    serverStatus.detail = "language server not running";
    serverStatus.severity = vscode.LanguageStatusSeverity.Error;
  }
  serverStatus.command = restartCommand;

  const config = doc?.uri.scheme === "file" ? nearestConfig(doc.uri.fsPath) : undefined;
  const own = flatten(editorSettings().config).join(", ");
  const over = own ? `, under your settings: ${own}` : "";
  if (config) {
    configStatus.text = vscode.workspace.asRelativePath(config);
    configStatus.detail = `the config file in effect${over}`;
    configStatus.command = {
      title: "Open",
      command: "vscode.open",
      arguments: [vscode.Uri.file(config)],
    };
  } else {
    configStatus.text = "no vfl.toml";
    configStatus.detail = own ? `your settings: ${own}` : "every key at its default";
    configStatus.command = { title: "Generate", command: "vfl.generateConfig" };
  }
}

// Code generation.

type GenerateKind = "testbench" | "instance" | "component" | "component-instance";

interface EntityRef {
  library: string;
  name: string;
  path: string;
  /** What it is written in: an entity is `vhdl`, a module `verilog` or `systemverilog`. */
  language: string;
}

interface Generated {
  text: string;
  /** For a testbench, the file it is meant for. */
  path?: string;
}

/** Asks which entity to generate from, those of the active file first. */
async function pickEntity(placeHolder: string): Promise<string | undefined> {
  const client = runningClient();
  if (!client) {
    return undefined;
  }
  const entities = await client.sendRequest<EntityRef[]>("vfl/entities", {});
  if (entities.length === 0) {
    void vscode.window.showInformationMessage("vfl: no entity in this project.");
    return undefined;
  }
  const active = vscode.window.activeTextEditor?.document.uri.fsPath;
  const here = (e: EntityRef) =>
    active !== undefined && path.resolve(e.path) === path.resolve(active) ? 0 : 1;
  const items = [...entities]
    .sort((a, b) => here(a) - here(b))
    .map((e) => ({
      label: e.name,
      description: e.library,
      detail: vscode.workspace.asRelativePath(e.path),
      entity: `${e.library}.${e.name}`,
    }));
  if (items.length === 1) {
    return items[0].entity;
  }
  const picked = await vscode.window.showQuickPick(items, { placeHolder, matchOnDetail: true });
  return picked?.entity;
}

async function generate(
  kind: GenerateKind,
  entity: string,
  language?: string,
): Promise<Generated | undefined> {
  const client = runningClient();
  if (!client) {
    return undefined;
  }
  try {
    return await client.sendRequest<Generated>("vfl/generate", { kind, entity, language });
  } catch (err) {
    void vscode.window.showErrorMessage(`vfl: ${err instanceof Error ? err.message : err}`);
    return undefined;
  }
}

/** Inserts an instantiation or component declaration at the cursor. */
async function insertGenerated(kind: GenerateKind, entity?: string): Promise<void> {
  const editor = vscode.window.activeTextEditor;
  if (!editor) {
    return;
  }
  entity ??= await pickEntity("Entity to insert");
  if (!entity) {
    return;
  }
  // An instantiation is written in the language of the file it goes in.
  const id = editor.document.languageId;
  const language =
    kind === "instance" && LANGUAGES.includes(id) ? id : undefined;
  const generated = await generate(kind, entity, language);
  if (!generated) {
    return;
  }
  // A snippet, so that the lines after the first follow the cursor's indentation.
  const snippet = new vscode.SnippetString().appendText(generated.text.replace(/\n$/, ""));
  await editor.insertSnippet(snippet);
}

/** Writes a testbench next to the entity and opens it. */
/**
 * Flips `vfl.format.<key>` where it is set: in the workspace folder or the
 * workspace when it is set there, else in the user settings. It is read at each keystroke or
 * save, so the change applies at once.
 */
async function toggleSwitch(key: "onType" | "onSave", label: string): Promise<void> {
  // Scoped to the file in front, as the keystroke and save handlers read it.
  const config = vscode.workspace.getConfiguration(
    "vfl",
    vscode.window.activeTextEditor?.document,
  );
  const on = !config.get<boolean>(`format.${key}`, false);
  const inspected = config.inspect<boolean>(`format.${key}`);
  const target =
    inspected?.workspaceFolderValue !== undefined
      ? vscode.ConfigurationTarget.WorkspaceFolder
      : inspected?.workspaceValue !== undefined
        ? vscode.ConfigurationTarget.Workspace
        : vscode.ConfigurationTarget.Global;
  await config.update(`format.${key}`, on, target);
  vscode.window.setStatusBarMessage(`vfl: format on ${label} ${on ? "on" : "off"}`, 3000);
}

/**
 * With `vfl.format.onSave`, formats a VHDL or Verilog file before it is written. Skipped on
 * auto save after a delay, as `editor.formatOnSave` does, and when `editor.formatOnSave`
 * already formats it.
 */
function formatOnSave(event: vscode.TextDocumentWillSaveEvent): void {
  const document = event.document;
  if (
    event.reason !== vscode.TextDocumentSaveReason.Manual ||
    !LANGUAGES.includes(document.languageId) ||
    !vscode.workspace.getConfiguration("vfl", document).get<boolean>("format.onSave", false) ||
    vscode.workspace.getConfiguration("editor", document).get<boolean>("formatOnSave", false)
  ) {
    return;
  }
  const editor = vscode.window.visibleTextEditors.find((e) => e.document === document);
  const options = {
    tabSize: Number(editor?.options.tabSize ?? 4),
    insertSpaces: Boolean(editor?.options.insertSpaces ?? true),
  };
  event.waitUntil(
    Promise.resolve(
      vscode.commands.executeCommand<vscode.TextEdit[]>(
        "vscode.executeFormatDocumentProvider",
        document.uri,
        options,
      ),
    ).then(
      (edits) => edits ?? [],
      // A failed format must not block the save.
      () => [],
    ),
  );
}

async function generateTestbench(entity?: string): Promise<void> {
  entity ??= await pickEntity("Entity to test");
  if (!entity) {
    return;
  }
  const generated = await generate("testbench", entity);
  if (!generated?.path) {
    return;
  }
  const uri = vscode.Uri.file(generated.path);
  if (isFile(generated.path)) {
    const choice = await vscode.window.showWarningMessage(
      `${path.basename(generated.path)} exists. Replace it?`,
      { modal: true },
      "Replace",
    );
    if (choice !== "Replace") {
      return;
    }
  }
  await vscode.workspace.fs.writeFile(uri, Buffer.from(generated.text, "utf8"));
  await vscode.window.showTextDocument(uri);
}

// Project config.

interface ProjectConfig {
  /** The config file at the project root: the one there, or `vfl.toml`. */
  path: string;
  /** The settings in effect, those at their default as comments. */
  text: string;
  exists: boolean;
}

/**
 * Writes the settings in effect (the `vfl.toml` there is, under
 * `vfl.lint.preset` and `vfl.format.style`) to the project's `vfl.toml` and opens it.
 * Returns the file written.
 */
async function generateConfig(): Promise<string | undefined> {
  const client = runningClient();
  if (!client) {
    return undefined;
  }
  let generated: ProjectConfig;
  try {
    generated = await client.sendRequest<ProjectConfig>("vfl/projectConfig", {});
  } catch (err) {
    void vscode.window.showErrorMessage(`vfl: ${err instanceof Error ? err.message : err}`);
    return undefined;
  }
  if (generated.exists) {
    const choice = await vscode.window.showWarningMessage(
      `${path.basename(generated.path)} exists. Replace it with the settings in effect?`,
      { modal: true },
      "Replace",
    );
    if (choice !== "Replace") {
      return undefined;
    }
  }
  const uri = vscode.Uri.file(generated.path);
  await vscode.workspace.fs.writeFile(uri, Buffer.from(generated.text, "utf8"));
  await vscode.window.showTextDocument(uri);
  return generated.path;
}

// Documentation and diagrams, by running `vfl doc`.

/** Runs `vfl` with `args` from `cwd`; resolves with its standard output. */
async function runVfl(args: string[], cwd: string): Promise<string | undefined> {
  const command = await serverCommand();
  if (!command) {
    return undefined;
  }
  output.info(`Running ${command} ${args.join(" ")}`);
  return new Promise((resolve) => {
    execFile(
      command,
      args,
      { cwd, env: serverEnv(), maxBuffer: 16 * 1024 * 1024 },
      (err, stdout, stderr) => {
        if (stderr.trim()) {
          output.info(stderr.trim());
        }
        if (err) {
          const message = stderr.trim().split(/\r?\n/).pop() || err.message;
          void vscode.window.showErrorMessage(`vfl: ${message}`);
          resolve(undefined);
        } else {
          resolve(stdout);
        }
      },
    );
  });
}

/** The last line `vfl doc` prints: the page to open. */
function printedPath(stdout: string): string | undefined {
  return stdout.trim().split(/\r?\n/).pop()?.trim() || undefined;
}

/** The file or folder to document: the argument, else the active file's folder, else the workspace. */
function docTarget(uri?: vscode.Uri): string | undefined {
  if (uri?.scheme === "file") {
    return uri.fsPath;
  }
  const active = vscode.window.activeTextEditor?.document.uri;
  if (active?.scheme === "file") {
    return vscode.workspace.getWorkspaceFolder(active)?.uri.fsPath ?? active.fsPath;
  }
  return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
}

function directoryOf(target: string): string {
  try {
    return fs.statSync(target).isDirectory() ? target : path.dirname(target);
  } catch {
    return path.dirname(target);
  }
}

/**
 * Writes the documentation of the project around `uri` (or the active file,
 * or the workspace folder) where `[doc]` in `vfl.toml` says, then offers to
 * open its index. Returns the index.
 */
async function generateDocs(uri?: vscode.Uri): Promise<string | undefined> {
  const target = docTarget(uri instanceof vscode.Uri ? uri : undefined);
  if (!target) {
    void vscode.window.showErrorMessage("vfl: open a folder or a VHDL or Verilog file to document.");
    return undefined;
  }
  const stdout = await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Notification, title: "vfl: generating documentation" },
    () => runVfl(["doc", target], directoryOf(target)),
  );
  const index = stdout && printedPath(stdout);
  if (!index) {
    return undefined;
  }
  void vscode.window
    .showInformationMessage(`vfl: documentation written to ${path.dirname(index)}`, "Open")
    .then((choice) => (choice === "Open" ? openIndex(index) : undefined));
  return index;
}

/**
 * Writes the specification of the project around `uri` (or the active file,
 * or the workspace folder) where `[doc.spec]` in `vfl.toml` says, then
 * offers to open the specification of the file's entity or module, else the index.
 * Returns the page offered.
 */
async function generateSpec(uri?: vscode.Uri): Promise<string | undefined> {
  const target = docTarget(uri instanceof vscode.Uri ? uri : undefined);
  if (!target) {
    void vscode.window.showErrorMessage("vfl: open a folder or a VHDL or Verilog file to specify.");
    return undefined;
  }
  const args = ["spec", target];
  const file = uri instanceof vscode.Uri ? uri : vscode.window.activeTextEditor?.document.uri;
  if (file?.scheme === "file" && !directoryIs(file.fsPath)) {
    args.push("--page-for", file.fsPath);
  }
  const stdout = await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Notification, title: "vfl: generating the specification" },
    () => runVfl(args, directoryOf(target)),
  );
  const page = stdout && printedPath(stdout);
  if (!page) {
    return undefined;
  }
  void vscode.window
    .showInformationMessage(`vfl: specification written to ${path.dirname(page)}`, "Open")
    .then((choice) => (choice === "Open" ? openIndex(page) : undefined));
  return page;
}

function directoryIs(target: string): boolean {
  try {
    return fs.statSync(target).isDirectory();
  } catch {
    return false;
  }
}

/** Opens an HTML index in the browser, a Markdown or AsciiDoc one in the editor. */
async function openIndex(index: string): Promise<void> {
  const uri = vscode.Uri.file(index);
  if (index.endsWith(".html")) {
    await vscode.env.openExternal(uri);
  } else {
    await vscode.window.showTextDocument(uri);
  }
}

/** The diagrams webview; there is at most one. */
interface Diagrams {
  panel: vscode.WebviewPanel;
  /** The file whose project is drawn. */
  source: string;
  /** The output directory of `vfl doc`. */
  dir: string;
  /** The page shown, as a file name in `dir`. */
  page: string;
}

let diagrams: Diagrams | undefined;
let refreshing: Promise<void> | undefined;
let refreshAgain = false;

/** Writes the HTML documentation of `source`'s project to `dir`; returns the page of `source`. */
async function drawDiagrams(source: string, dir: string): Promise<string | undefined> {
  const args = ["doc", source, "--format", "html", "-o", dir, "--page-for", source];
  const stdout = await vscode.window.withProgress(
    { location: vscode.ProgressLocation.Window, title: "vfl: drawing diagrams" },
    () => runVfl(args, path.dirname(source)),
  );
  return stdout ? printedPath(stdout) : undefined;
}

/**
 * Shows the documentation page of the entity or module (else package) of `uri` or of
 * the active file, with its diagrams, in a webview beside the editor.
 * Returns the page shown.
 */
async function showDiagrams(uri?: vscode.Uri): Promise<string | undefined> {
  const source = uri instanceof vscode.Uri ? uri : vscode.window.activeTextEditor?.document.uri;
  if (source?.scheme !== "file") {
    void vscode.window.showErrorMessage("vfl: open a VHDL or Verilog file to show its diagrams.");
    return undefined;
  }
  const storage = extensionContext.storageUri ?? extensionContext.globalStorageUri;
  const page = await drawDiagrams(source.fsPath, path.join(storage.fsPath, "diagrams"));
  if (!page) {
    return undefined;
  }
  const state = { source: source.fsPath, dir: path.dirname(page), page: path.basename(page) };
  // Said once, when asked: a save draws the same page again silently.
  const note = noPageNote(state.source, state.page);
  if (note) {
    void vscode.window.showInformationMessage(note);
  }
  if (diagrams) {
    Object.assign(diagrams, state);
    diagrams.panel.reveal(vscode.ViewColumn.Beside, true);
  } else {
    const panel = vscode.window.createWebviewPanel(
      "vfl.diagrams",
      pageTitle(state.page),
      { viewColumn: vscode.ViewColumn.Beside, preserveFocus: true },
      {
        // For the zoom of the diagrams; the page's CSP allows only it.
        enableScripts: true,
        enableCommandUris: [OPEN_PAGE_COMMAND],
        enableFindWidget: true,
        localResourceRoots: [],
      },
    );
    const view = { panel, ...state };
    diagrams = view;
    panel.onDidDispose(() => {
      if (diagrams === view) {
        diagrams = undefined;
      }
    });
  }
  renderDiagrams(diagrams);
  return page;
}

/** Shows another page of the documentation in the diagrams view. */
function openDocPage(page: unknown): void {
  if (!diagrams || typeof page !== "string" || path.basename(page) !== page) {
    return;
  }
  diagrams.page = page;
  renderDiagrams(diagrams);
}

function renderDiagrams(view: Diagrams): void {
  let html: string;
  try {
    html = fs.readFileSync(path.join(view.dir, view.page), "utf8");
  } catch (err) {
    output.error(`Reading ${view.page}: ${err}`);
    return;
  }
  const kind = vscode.window.activeColorTheme.kind;
  const dark = kind === vscode.ColorThemeKind.Dark || kind === vscode.ColorThemeKind.HighContrast;
  view.panel.title = pageTitle(view.page);
  const nonce = crypto.randomBytes(16).toString("base64");
  view.panel.webview.html = webviewHtml(html, view.page, dark, nonce);
}

/** Draws the diagrams again after a save, one run at a time. */
async function refreshDiagrams(): Promise<void> {
  if (refreshing) {
    refreshAgain = true;
    return refreshing;
  }
  refreshing = (async () => {
    do {
      refreshAgain = false;
      const view = diagrams;
      if (!view) {
        break;
      }
      const page = await drawDiagrams(view.source, view.dir);
      if (page && diagrams === view) {
        if (!isFile(path.join(view.dir, view.page))) {
          view.page = path.basename(page);
        }
        renderDiagrams(view);
      }
    } while (refreshAgain);
  })();
  try {
    await refreshing;
  } finally {
    refreshing = undefined;
  }
}
