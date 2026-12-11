// The "Design Hierarchy" view in the Explorer: the instantiation tree of the
// project, from the `vfl/hierarchy` request of the language server.
//
// The server builds the tree from its analysis only when asked: when the
// view is shown, after a save, and after the diagnostics change (that is,
// once the server has analyzed an edit), debounced and only while the view
// is visible. The top is `vfl.hierarchy.top`, chosen with a quick pick and
// remembered in the workspace settings; without one, the tree starts from
// every entity or Verilog module nothing else instantiates. **Search**
// keeps the nodes whose text holds what is typed, with the nodes above and
// below them; it filters the last answer, so the server is not asked.
//
// The extension hands this file a function giving the language client to
// ask (see `registerHierarchy`), so that it does not depend on how clients
// are started.

import * as vscode from "vscode";

/** An LSP location. */
export interface Place {
  uri: string;
  range: {
    start: { line: number; character: number };
    end: { line: number; character: number };
  };
}

/** A node of the tree, as the server sends it. */
export interface HierarchyNode {
  kind: "entity" | "instance" | "generate" | "block";
  label: string;
  name?: string;
  unitKind?: "entity" | "component" | "configuration" | "module";
  library?: string;
  architecture?: string;
  /** The scheme of a generate statement: `for i in 0 to 3`. */
  detail?: string;
  location?: Place;
  /** The whole instantiation statement; the label of a Verilog instance. */
  statementLocation?: Place;
  entityLocation?: Place;
  architectureLocation?: Place;
  unresolved?: boolean;
  recursive?: boolean;
  truncated?: boolean;
  testbench?: boolean;
  children: HierarchyNode[];
  /** Set here: the path of labels from the root, for the view's ids. */
  id?: string;
}

/** An entity to choose a top from. */
export interface Candidate {
  library: string;
  name: string;
  path: string;
  /** No other entity instantiates it. */
  top: boolean;
  testbench: boolean;
}

export interface Hierarchy {
  roots: HierarchyNode[];
  entities: Candidate[];
  message?: string;
}

export interface HierarchyParams {
  top?: string;
  testbenches: boolean;
}

/** What the view needs of a language client. */
export interface HierarchyClient {
  sendRequest<R>(method: string, params: unknown): Promise<R>;
}

export const VIEW_ID = "vfl.hierarchy";

/** The settings of the view, for a workspace. */
function settings(): HierarchyParams {
  const config = vscode.workspace.getConfiguration("vfl.hierarchy");
  const top = config.get<string>("top", "").trim();
  return { top: top || undefined, testbenches: config.get<boolean>("testbenches", true) };
}

/** Gives each node an id from the labels above it, unique among its siblings. */
export function assignIds(nodes: HierarchyNode[], parent = ""): void {
  const seen = new Map<string, number>();
  for (const node of nodes) {
    const key = `${node.kind}:${node.label}`;
    const count = (seen.get(key) ?? 0) + 1;
    seen.set(key, count);
    node.id = `${parent}/${key}${count > 1 ? `#${count}` : ""}`;
    assignIds(node.children, node.id);
  }
}

/** `uart(rtl)`, `lib.fifo(rtl)` outside `work`. */
function unitText(node: HierarchyNode): string {
  let text = node.name ?? "";
  if (node.library && node.library !== "work" && node.kind === "instance") {
    text = `${node.library}.${text}`;
  }
  if (node.architecture) {
    text += `(${node.architecture})`;
  }
  return text;
}

/** What a node shows after its label. */
export function description(node: HierarchyNode): string {
  switch (node.kind) {
    case "generate":
      return node.detail ?? "generate";
    case "block":
      return "block";
    case "entity": {
      const parts = node.architecture ? [`(${node.architecture})`] : [];
      if (node.library && node.library !== "work") {
        parts.unshift(node.library);
      }
      if (node.unitKind === "module") {
        parts.push("module");
      }
      if (node.testbench) {
        parts.push("testbench");
      }
      return parts.join(" ");
    }
    case "instance": {
      const parts = [unitText(node)];
      if (node.unitKind === "component") {
        parts.push("component");
      } else if (node.unitKind === "configuration") {
        parts.push("configuration");
      } else if (node.unitKind === "module") {
        parts.push("module");
      }
      if (node.unresolved) {
        parts.push("not found");
      }
      if (node.recursive) {
        parts.push("recursive");
      }
      if (node.truncated) {
        parts.push("not expanded");
      }
      return parts.join(" · ");
    }
  }
}

/**
 * The codicon of a node. The Notepad++ panel draws a badge for each, see
 * editors/notepadpp/src/icons.rs.
 */
export function iconId(node: HierarchyNode): string {
  switch (node.kind) {
    case "generate":
      return "symbol-array";
    case "block":
      return "symbol-namespace";
  }
  if (node.unresolved) {
    return "warning";
  }
  if (node.recursive) {
    return "sync";
  }
  if (node.truncated) {
    return "ellipsis";
  }
  if (node.kind === "entity") {
    if (node.testbench) {
      return "beaker";
    }
    return node.unitKind === "module" ? "symbol-structure" : "symbol-class";
  }
  switch (node.unitKind) {
    case "component":
      return "symbol-interface";
    case "configuration":
      return "settings-gear";
    case "module":
      return "circuit-board";
    default:
      return "symbol-module";
  }
}

function icon(node: HierarchyNode): vscode.ThemeIcon {
  const id = iconId(node);
  return id === "warning"
    ? new vscode.ThemeIcon(id, new vscode.ThemeColor("list.warningForeground"))
    : new vscode.ThemeIcon(id);
}

/** The context value menus match: `entity` or `module` when the node has one to open. */
export function contextValue(node: HierarchyNode): string {
  if (node.kind === "generate" || node.kind === "block") {
    return node.kind;
  }
  if (!node.entityLocation) {
    return "unit";
  }
  return node.unitKind === "module" ? "module" : "entity";
}

type Pos = { line: number; character: number };

function before(a: Pos, b: Pos): boolean {
  return a.line < b.line || (a.line === b.line && a.character <= b.character);
}

/**
 * The node of a caret at `pos` in the file `uri`: the first instance whose
 * statement holds it, else the first node of the entity or architecture of
 * that file that starts nearest above the caret.
 */
export function nodeAt(roots: HierarchyNode[], uri: string, pos: Pos): HierarchyNode | undefined {
  const all: HierarchyNode[] = [];
  const walk = (nodes: HierarchyNode[]) => {
    for (const node of nodes) {
      all.push(node);
      walk(node.children);
    }
  };
  walk(roots);
  const inFile = (p: Place | undefined) => (p && p.uri === uri ? p : undefined);
  const holding = all.find((n) => {
    const s = inFile(n.statementLocation);
    return s !== undefined && before(s.range.start, pos) && before(pos, s.range.end);
  });
  if (holding) {
    return holding;
  }
  const start = (n: HierarchyNode): Pos | undefined => {
    let best: Pos | undefined;
    for (const p of [inFile(n.architectureLocation), inFile(n.entityLocation)]) {
      if (p && before(p.range.start, pos) && (!best || before(best, p.range.start))) {
        best = p.range.start;
      }
    }
    return best;
  };
  let found: HierarchyNode | undefined;
  let foundAt: Pos | undefined;
  for (const n of all) {
    const at = start(n);
    if (at && (!foundAt || (before(foundAt, at) && !before(at, foundAt)))) {
      found = n;
      foundAt = at;
    }
  }
  return found;
}

/** The text a search looks in: the label and what follows it. */
function searchText(node: HierarchyNode): string {
  return `${node.label} ${description(node)}`.toLowerCase();
}

/**
 * What a search for `query` keeps, case ignored: the nodes whose text
 * holds it, with the nodes above them (`lead`, shown expanded) and the
 * nodes below them.
 */
export function searchNodes(
  roots: HierarchyNode[],
  query: string,
): { keep: Set<HierarchyNode>; lead: Set<HierarchyNode> } {
  const q = query.toLowerCase();
  const keep = new Set<HierarchyNode>();
  const lead = new Set<HierarchyNode>();
  const below = (node: HierarchyNode) => {
    keep.add(node);
    node.children.forEach(below);
  };
  const walk = (nodes: HierarchyNode[], above: HierarchyNode[]) => {
    for (const node of nodes) {
      if (searchText(node).includes(q)) {
        if (!keep.has(node)) {
          below(node);
        }
        for (const a of above) {
          keep.add(a);
          lead.add(a);
        }
      }
      walk(node.children, [...above, node]);
    }
  };
  walk(roots, []);
  return { keep, lead };
}

export function toRange(place: Place): vscode.Range {
  const { start, end } = place.range;
  return new vscode.Range(start.line, start.character, end.line, end.character);
}

/** The tree of the view. */
export class HierarchyProvider implements vscode.TreeDataProvider<HierarchyNode> {
  private readonly changed = new vscode.EventEmitter<HierarchyNode | undefined>();
  readonly onDidChangeTreeData = this.changed.event;
  /** The last answer, for the top quick pick. */
  last: Hierarchy | undefined;
  /** Why the tree is empty, or what is shown instead of it. */
  message: string | undefined;
  /** `message` of the last answer, without the search's. */
  private fetched: string | undefined;
  /** Called with `message` after each fetch. */
  onMessage: ((message: string | undefined) => void) | undefined;
  /** The parent of each node of the last answer, for `reveal`. */
  private parents = new Map<HierarchyNode, HierarchyNode>();
  /** The search typed, empty for the whole tree. */
  query = "";
  /** What the search keeps of the last answer. */
  private found: ReturnType<typeof searchNodes> | undefined;
  /** The next tree reuses the last answer instead of asking the server. */
  private reuse = false;

  constructor(
    private readonly client: () => HierarchyClient | undefined,
    private readonly params: () => HierarchyParams = settings,
  ) {}

  /** Asks the server again. */
  refresh(): void {
    this.changed.fire(undefined);
  }

  /** Filters the last answer by `query`; empty shows it all. */
  search(query: string): void {
    this.query = query.trim();
    this.reuse = this.last !== undefined;
    this.changed.fire(undefined);
  }

  /** Hides what the search does not keep. */
  private shown(nodes: HierarchyNode[]): HierarchyNode[] {
    const found = this.found;
    return found ? nodes.filter((n) => found.keep.has(n)) : nodes;
  }

  dispose(): void {
    this.changed.dispose();
  }

  getParent(node: HierarchyNode): HierarchyNode | undefined {
    return this.parents.get(node);
  }

  async getChildren(node?: HierarchyNode): Promise<HierarchyNode[]> {
    if (node) {
      return this.shown(node.children);
    }
    let tree: Hierarchy | undefined;
    const reused = this.reuse;
    if (reused) {
      this.reuse = false;
      tree = this.last;
    } else {
      tree = await this.fetch();
    }
    this.found = tree && this.query ? searchNodes(tree.roots, this.query) : undefined;
    this.message =
      this.found && this.found.keep.size === 0 && tree?.roots.length
        ? `Nothing matches "${this.query}".`
        : this.fetched;
    // `fetch` told the message of a new answer without a search.
    if (reused || this.found) {
      this.onMessage?.(this.message);
    }
    return this.shown(tree?.roots ?? []);
  }

  /** The hierarchy, or `undefined` with `message` saying why not. */
  async fetch(): Promise<Hierarchy | undefined> {
    const client = this.client();
    let tree: Hierarchy | undefined;
    let message: string | undefined;
    if (!client) {
      message = "The vfl language server is not running.";
    } else {
      try {
        tree = await client.sendRequest<Hierarchy>("vfl/hierarchy", this.params());
        assignIds(tree.roots);
        this.parents.clear();
        const link = (nodes: HierarchyNode[]) => {
          for (const n of nodes) {
            for (const c of n.children) {
              this.parents.set(c, n);
            }
            link(n.children);
          }
        };
        link(tree.roots);
        message = tree.message ?? (tree.roots.length === 0 ? "No entity or module in this project." : undefined);
        this.last = tree;
      } catch (err) {
        message = `vfl: ${err instanceof Error ? err.message : err}`;
      }
    }
    this.message = message;
    this.fetched = message;
    this.onMessage?.(message);
    return tree;
  }

  getTreeItem(node: HierarchyNode): vscode.TreeItem {
    const found = this.found;
    const collapsible =
      this.shown(node.children).length === 0
        ? vscode.TreeItemCollapsibleState.None
        : found
          ? found.lead.has(node)
            ? vscode.TreeItemCollapsibleState.Expanded
            : vscode.TreeItemCollapsibleState.Collapsed
          : node.kind === "entity"
            ? vscode.TreeItemCollapsibleState.Expanded
            : vscode.TreeItemCollapsibleState.Collapsed;
    const at = found ? node.label.toLowerCase().indexOf(this.query.toLowerCase()) : -1;
    const label: string | vscode.TreeItemLabel =
      at >= 0 ? { label: node.label, highlights: [[at, at + this.query.length]] } : node.label;
    const item = new vscode.TreeItem(label, collapsible);
    // Another id while searching, so that VS Code does not keep the
    // expanded state of the whole tree over the search's.
    item.id = found ? `${node.id}?${this.query}` : node.id;
    item.description = description(node);
    item.iconPath = icon(node);
    item.contextValue = contextValue(node);
    const target = node.location ?? node.entityLocation;
    if (target) {
      item.command = {
        command: "vscode.open",
        title: "Go to Instance",
        arguments: [vscode.Uri.parse(target.uri), { selection: toRange(target) }],
      };
    }
    const lines = [node.kind === "instance" ? `${node.label}: ${unitText(node)}` : node.label];
    if (node.entityLocation) {
      lines.push(vscode.workspace.asRelativePath(vscode.Uri.parse(node.entityLocation.uri)));
    }
    if (node.unresolved) {
      lines.push(
        node.unitKind === "component"
          ? "No entity of this name in the project."
          : "Not found in the project.",
      );
    }
    item.tooltip = lines.join("\n");
    return item;
  }
}

/** `library.name` of a node's entity. */
function qualified(node: HierarchyNode): string | undefined {
  return node.name ? `${node.library ?? "work"}.${node.name}` : undefined;
}

async function openPlace(place: Place | undefined): Promise<void> {
  if (place) {
    await vscode.window.showTextDocument(vscode.Uri.parse(place.uri), {
      selection: toRange(place),
    });
  }
}

async function setTop(top: string | undefined): Promise<void> {
  await vscode.workspace
    .getConfiguration("vfl.hierarchy")
    .update("top", top ?? "", vscode.ConfigurationTarget.Workspace);
}

/** The top quick pick: automatic, then the tops, then every other entity. */
export function topItems(
  entities: Candidate[],
  current: string | undefined,
): (vscode.QuickPickItem & { top: string | undefined })[] {
  const items: (vscode.QuickPickItem & { top: string | undefined })[] = [
    {
      label: "Automatic",
      description: current ? undefined : "current",
      detail: "Every entity or module nothing else instantiates",
      top: undefined,
    },
  ];
  const sorted = [...entities].sort((a, b) => Number(b.top) - Number(a.top));
  for (const e of sorted) {
    const top = `${e.library}.${e.name}`;
    const tags = [e.library];
    if (e.top) {
      tags.push("top");
    }
    if (e.testbench) {
      tags.push("testbench");
    }
    if (current?.toLowerCase() === top.toLowerCase() || current?.toLowerCase() === e.name.toLowerCase()) {
      tags.push("current");
    }
    items.push({
      label: e.name,
      description: tags.join(" · "),
      detail: vscode.workspace.asRelativePath(e.path),
      top,
    });
  }
  return items;
}

/**
 * Registers the view and its commands. `client` gives the running language
 * client to ask, or `undefined`.
 */
export function registerHierarchy(client: () => HierarchyClient | undefined): vscode.Disposable {
  const provider = new HierarchyProvider(client);
  const view = vscode.window.createTreeView(VIEW_ID, {
    treeDataProvider: provider,
    showCollapseAll: true,
  });
  // The tree follows the caret: the node of the instance or unit it is
  // in is selected, the nodes above it expanded, and the view scrolled to
  // it. Only the last answer is searched, so the server is not asked.
  let followed: HierarchyNode | undefined;
  let followTimer: ReturnType<typeof setTimeout> | undefined;
  const follow = () => {
    const editor = vscode.window.activeTextEditor;
    const tree = provider.last;
    if (!view.visible || !editor || !tree) {
      return;
    }
    const node = nodeAt(tree.roots, editor.document.uri.toString(), editor.selection.active);
    if (node && node !== followed) {
      followed = node;
      void view.reveal(node, { select: true, focus: false }).then(undefined, () => undefined);
    }
  };
  const followSoon = () => {
    if (followTimer) {
      clearTimeout(followTimer);
    }
    followTimer = setTimeout(() => {
      followTimer = undefined;
      follow();
    }, 150);
  };
  provider.onMessage = (message) => {
    view.message = message;
    followed = undefined;
    followSoon();
  };
  void vscode.commands.executeCommand("setContext", "vfl.active", true);

  // Asked again only while the view is visible; otherwise once it is shown.
  let stale = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const refreshSoon = (delay: number) => {
    if (!view.visible) {
      stale = true;
      return;
    }
    if (timer) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      timer = undefined;
      stale = false;
      provider.refresh();
    }, delay);
  };
  const search = (query: string) => {
    provider.search(query);
    view.description = provider.query ? `"${provider.query}"` : undefined;
    void vscode.commands.executeCommand("setContext", "vfl.hierarchy.searching", provider.query !== "");
  };
  const hdl = (doc: vscode.TextDocument) =>
    ["vhdl", "verilog", "systemverilog"].includes(doc.languageId);

  return vscode.Disposable.from(
    view,
    provider,
    { dispose: () => timer && clearTimeout(timer) },
    { dispose: () => followTimer && clearTimeout(followTimer) },
    vscode.window.onDidChangeTextEditorSelection(followSoon),
    vscode.window.onDidChangeActiveTextEditor(followSoon),
    view.onDidChangeVisibility((e) => {
      if (e.visible && stale) {
        refreshSoon(0);
      } else if (e.visible) {
        followed = undefined;
        followSoon();
      }
    }),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (hdl(doc)) {
        refreshSoon(300);
      }
    }),
    // The server publishes diagnostics once it has analyzed an edit.
    vscode.languages.onDidChangeDiagnostics(() => refreshSoon(1500)),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("vfl.hierarchy")) {
        refreshSoon(0);
      }
    }),
    vscode.commands.registerCommand("vfl.hierarchy.refresh", () => provider.refresh()),
    vscode.commands.registerCommand("vfl.hierarchy.search", () => {
      // Filters as one types; Enter or Escape closes the box and keeps it.
      const box = vscode.window.createInputBox();
      box.placeholder = "Search instances, entities, architectures, generates";
      box.value = provider.query;
      box.onDidChangeValue(search);
      box.onDidAccept(() => box.hide());
      box.onDidHide(() => box.dispose());
      box.show();
    }),
    vscode.commands.registerCommand("vfl.hierarchy.clearSearch", () => search("")),
    vscode.commands.registerCommand("vfl.hierarchy.selectTop", async () => {
      const tree = provider.last ?? (await provider.fetch());
      if (!tree) {
        void vscode.window.showErrorMessage(provider.message ?? "vfl: no hierarchy.");
        return;
      }
      const picked = await vscode.window.showQuickPick(topItems(tree.entities, settings().top), {
        placeHolder: "Top of the design hierarchy",
        matchOnDetail: true,
      });
      if (picked) {
        await setTop(picked.top);
      }
    }),
    vscode.commands.registerCommand("vfl.hierarchy.setTop", (node?: HierarchyNode) =>
      node ? setTop(qualified(node)) : undefined,
    ),
    vscode.commands.registerCommand("vfl.hierarchy.openEntity", (node?: HierarchyNode) =>
      openPlace(node?.entityLocation),
    ),
    vscode.commands.registerCommand("vfl.hierarchy.openModule", (node?: HierarchyNode) =>
      openPlace(node?.entityLocation),
    ),
    vscode.commands.registerCommand("vfl.hierarchy.openArchitecture", (node?: HierarchyNode) =>
      openPlace(node?.architectureLocation ?? node?.entityLocation),
    ),
    vscode.commands.registerCommand("vfl.hierarchy.generateTestbench", (node?: HierarchyNode) => {
      const entity = node && qualified(node);
      return entity ? vscode.commands.executeCommand("vfl.generateTestbench", entity) : undefined;
    }),
  );
}
