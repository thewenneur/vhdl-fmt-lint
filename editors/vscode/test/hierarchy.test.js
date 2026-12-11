// Checks the tree provider of the Design Hierarchy view against a fake
// `vscode` module and a fake language client.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const Module = require("node:module");
const path = require("node:path");
const test = require("node:test");
const esbuild = require("esbuild");

/** The parts of the `vscode` API the provider uses. */
const vscode = {
  TreeItemCollapsibleState: { None: 0, Collapsed: 1, Expanded: 2 },
  TreeItem: class {
    constructor(label, collapsibleState) {
      this.label = label;
      this.collapsibleState = collapsibleState;
    }
  },
  ThemeIcon: class {
    constructor(id, color) {
      this.id = id;
      this.color = color;
    }
  },
  ThemeColor: class {
    constructor(id) {
      this.id = id;
    }
  },
  EventEmitter: class {
    constructor() {
      this.listeners = [];
      this.event = (listener) => this.listeners.push(listener);
    }
    fire(value) {
      this.listeners.forEach((l) => l(value));
    }
    dispose() {}
  },
  Range: class {
    constructor(startLine, startCharacter, endLine, endCharacter) {
      Object.assign(this, { startLine, startCharacter, endLine, endCharacter });
    }
  },
  Uri: { parse: (uri) => ({ uri }) },
  workspace: {
    asRelativePath: (p) => (typeof p === "string" ? p : p.uri).replace(/^(file:\/\/)?\/project\//, ""),
    getConfiguration: () => ({ get: (_key, value) => value }),
  },
};

/** src/hierarchy.ts, compiled on the fly, with the fake `vscode`. */
function load() {
  const file = path.join(__dirname, "..", "src", "hierarchy.ts");
  const { code } = esbuild.transformSync(fs.readFileSync(file, "utf8"), {
    loader: "ts",
    format: "cjs",
  });
  const m = new Module(file);
  m.require = (id) => (id === "vscode" ? vscode : require(id));
  m._compile(code, file);
  return m.exports;
}

const { HierarchyProvider, assignIds, topItems, nodeAt, iconId } = load();

const place = (file, line, character) => ({
  uri: `file:///project/${file}`,
  range: { start: { line, character }, end: { line, character: character + 3 } },
});

/** What the server answers for the UART example, cut down. */
function answer() {
  return {
    roots: [
      {
        kind: "entity",
        label: "tb_uart",
        name: "tb_uart",
        unitKind: "entity",
        library: "work",
        architecture: "sim",
        testbench: true,
        location: place("tb/tb_uart.vhd", 4, 7),
        entityLocation: place("tb/tb_uart.vhd", 4, 7),
        children: [
          {
            kind: "instance",
            label: "dut",
            name: "uart",
            unitKind: "entity",
            library: "work",
            architecture: "rtl",
            location: place("tb/tb_uart.vhd", 21, 2),
            entityLocation: place("rtl/uart.vhd", 9, 7),
            children: [
              {
                kind: "generate",
                label: "gen",
                detail: "for i in 0 to 3",
                location: place("rtl/uart.vhd", 40, 2),
                children: [
                  {
                    kind: "instance",
                    label: "u_fifo",
                    name: "fifo",
                    unitKind: "component",
                    library: "lib",
                    architecture: "rtl",
                    location: place("rtl/uart.vhd", 41, 4),
                    entityLocation: place("rtl/fifo.vhd", 7, 7),
                    children: [],
                  },
                  {
                    kind: "instance",
                    label: "u_fifo",
                    name: "fifo",
                    unitKind: "entity",
                    library: "work",
                    location: place("rtl/uart.vhd", 42, 4),
                    entityLocation: place("rtl/fifo.vhd", 7, 7),
                    children: [],
                  },
                ],
              },
              {
                kind: "instance",
                label: "u_gone",
                name: "gone",
                unitKind: "entity",
                library: "work",
                unresolved: true,
                location: place("rtl/uart.vhd", 50, 2),
                children: [],
              },
            ],
          },
        ],
      },
    ],
    entities: [
      { library: "work", name: "fifo", path: "/project/rtl/fifo.vhd", top: false, testbench: false },
      { library: "work", name: "tb_uart", path: "/project/tb/tb_uart.vhd", top: true, testbench: true },
    ],
  };
}

function fakeClient(reply) {
  const calls = [];
  return {
    calls,
    sendRequest: async (method, params) => {
      calls.push({ method, params });
      if (reply instanceof Error) {
        throw reply;
      }
      return reply;
    },
  };
}

test("asks the server for the hierarchy with the settings", async () => {
  const client = fakeClient(answer());
  const provider = new HierarchyProvider(
    () => client,
    () => ({ top: "work.uart", testbenches: false }),
  );
  const roots = await provider.getChildren();
  assert.deepEqual(client.calls, [
    { method: "vfl/hierarchy", params: { top: "work.uart", testbenches: false } },
  ]);
  assert.equal(roots.length, 1);
  assert.equal(provider.message, undefined);
  // Children come from the tree already fetched.
  const [dut] = await provider.getChildren(roots[0]);
  assert.equal(dut.label, "dut");
  assert.equal(client.calls.length, 1);
});

test("shows instances with their entity, architecture and flags", async () => {
  const provider = new HierarchyProvider(() => fakeClient(answer()));
  const [root] = await provider.getChildren();
  const top = provider.getTreeItem(root);
  assert.equal(top.label, "tb_uart");
  assert.equal(top.description, "(sim) testbench");
  assert.equal(top.iconPath.id, "beaker");
  assert.equal(top.collapsibleState, vscode.TreeItemCollapsibleState.Expanded);
  assert.equal(top.contextValue, "entity");

  const dut = root.children[0];
  const item = provider.getTreeItem(dut);
  assert.equal(item.description, "uart(rtl)");
  assert.equal(item.collapsibleState, vscode.TreeItemCollapsibleState.Collapsed);
  assert.equal(item.tooltip, "dut: uart(rtl)\nrtl/uart.vhd");
  // Clicking goes to the instance's label.
  assert.equal(item.command.command, "vscode.open");
  assert.deepEqual(item.command.arguments[0], { uri: "file:///project/tb/tb_uart.vhd" });
  assert.deepEqual({ ...item.command.arguments[1].selection }, {
    startLine: 21,
    startCharacter: 2,
    endLine: 21,
    endCharacter: 5,
  });

  const [gen, gone] = dut.children;
  const group = provider.getTreeItem(gen);
  assert.equal(group.description, "for i in 0 to 3");
  assert.equal(group.contextValue, "generate");
  assert.equal(group.iconPath.id, "symbol-array");
  const component = provider.getTreeItem(gen.children[0]);
  assert.equal(component.description, "lib.fifo(rtl) · component");
  assert.equal(component.iconPath.id, "symbol-interface");

  const missing = provider.getTreeItem(gone);
  assert.equal(missing.description, "gone · not found");
  assert.equal(missing.iconPath.id, "warning");
  assert.equal(missing.contextValue, "unit");
  assert.equal(missing.collapsibleState, vscode.TreeItemCollapsibleState.None);
});

test("a Verilog module has its own menu and says what it is", () => {
  const provider = new HierarchyProvider(() => undefined);
  const node = {
    kind: "entity",
    label: "top",
    name: "top",
    unitKind: "module",
    library: "work",
    location: place("rtl/top.sv", 0, 7),
    entityLocation: place("rtl/top.sv", 0, 7),
    children: [],
  };
  const top = provider.getTreeItem(node);
  assert.equal(top.description, "module");
  assert.equal(top.contextValue, "module");
  const instance = provider.getTreeItem({ ...node, kind: "instance", label: "u_top" });
  assert.equal(instance.description, "top · module");
  assert.equal(instance.contextValue, "module");
  // Open Module, Set as Top and Generate Testbench are offered on it, not Open Entity.
  const pkg = require("../package.json");
  const offered = pkg.contributes.menus["view/item/context"]
    .filter((m) => /viewItem == module|\(entity\|module\)/.test(m.when))
    .map((m) => m.command);
  assert.deepEqual(offered, [
    "vfl.hierarchy.openModule",
    "vfl.hierarchy.setTop",
    "vfl.hierarchy.generateTestbench",
  ]);
});

test("gives nodes ids that stay unique among siblings", () => {
  const tree = answer();
  assignIds(tree.roots);
  const gen = tree.roots[0].children[0].children[0];
  assert.equal(gen.id, "/entity:tb_uart/instance:dut/generate:gen");
  assert.deepEqual(
    gen.children.map((n) => n.id),
    [`${gen.id}/instance:u_fifo`, `${gen.id}/instance:u_fifo#2`],
  );
});

test("says why the tree is empty", async () => {
  const messages = [];
  let provider = new HierarchyProvider(() => undefined);
  provider.onMessage = (m) => messages.push(m);
  assert.deepEqual(await provider.getChildren(), []);
  assert.deepEqual(messages, ["The vfl language server is not running."]);

  provider = new HierarchyProvider(() => fakeClient({ roots: [], entities: [] }));
  await provider.getChildren();
  assert.equal(provider.message, "No entity or module in this project.");

  provider = new HierarchyProvider(() =>
    fakeClient({ roots: [], entities: [], message: "no entity `x` in the project" }),
  );
  await provider.getChildren();
  assert.equal(provider.message, "no entity `x` in the project");

  provider = new HierarchyProvider(() => fakeClient(new Error("internal error")));
  assert.deepEqual(await provider.getChildren(), []);
  assert.equal(provider.message, "vfl: internal error");
});

test("a search keeps the matches, the nodes above them and below them, without asking again", async () => {
  const client = fakeClient(answer());
  const provider = new HierarchyProvider(() => client);
  const messages = [];
  provider.onMessage = (m) => messages.push(m);
  await provider.getChildren();
  provider.search(" FIFO ");
  const [root] = await provider.getChildren();
  assert.equal(client.calls.length, 1);
  const [dut] = await provider.getChildren(root);
  // u_gone is not kept, nor its own generate's siblings that miss.
  const kept = await provider.getChildren(dut);
  assert.deepEqual(kept.map((n) => n.label), ["gen"]);
  const fifos = await provider.getChildren(kept[0]);
  assert.equal(fifos.length, 2);
  const dutItem = provider.getTreeItem(dut);
  assert.equal(dutItem.collapsibleState, vscode.TreeItemCollapsibleState.Expanded);
  assert.match(dutItem.id, /\?FIFO$/);
  // Matched in the description: no highlight in the label.
  provider.search("component");
  await provider.getChildren();
  assert.equal(provider.getTreeItem(fifos[0]).label, "u_fifo");
  assert.deepEqual(await provider.getChildren(kept[0]), [fifos[0]]);
  provider.search("u_f");
  await provider.getChildren();
  assert.deepEqual(provider.getTreeItem(fifos[0]).label, { label: "u_fifo", highlights: [[0, 3]] });
  // The whole of a match is kept, expandable.
  provider.search("dut");
  await provider.getChildren();
  assert.equal((await provider.getChildren(dut)).length, 2);
  assert.equal(provider.getTreeItem(dut).collapsibleState, vscode.TreeItemCollapsibleState.Collapsed);
  provider.search("nothing");
  assert.deepEqual(await provider.getChildren(), []);
  assert.equal(messages.at(-1), 'Nothing matches "nothing".');
  provider.search("");
  assert.equal((await provider.getChildren()).length, 1);
  assert.equal(messages.at(-1), undefined);
  assert.equal(provider.getTreeItem(dut).id, "/entity:tb_uart/instance:dut");
  assert.equal(client.calls.length, 1);
});

test("lists automatic, then the tops, then the other entities to pick a top from", () => {
  const items = topItems(answer().entities, "work.fifo");
  assert.deepEqual(
    items.map((i) => [i.label, i.description, i.top]),
    [
      ["Automatic", undefined, undefined],
      ["tb_uart", "work · top · testbench", "work.tb_uart"],
      ["fifo", "work · current", "work.fifo"],
    ],
  );
  assert.equal(items[2].detail, "rtl/fifo.vhd");
  assert.equal(topItems([], undefined)[0].description, "current");
});

test("refreshing asks the view for the whole tree again", () => {
  const provider = new HierarchyProvider(() => undefined);
  const fired = [];
  provider.onDidChangeTreeData((e) => fired.push(e));
  provider.refresh();
  assert.deepEqual(fired, [undefined]);
});

test("each kind of node has its own icon, as in Notepad++", () => {
  const node = (fields) => ({ kind: "instance", label: "u", children: [], ...fields });
  const ids = [
    node({ kind: "entity", unitKind: "entity" }),
    node({ kind: "entity", unitKind: "entity", testbench: true }),
    node({ kind: "entity", unitKind: "module" }),
    node({ unitKind: "entity" }),
    node({ unitKind: "component" }),
    node({ unitKind: "configuration" }),
    node({ unitKind: "module" }),
    node({ kind: "generate" }),
    node({ kind: "block" }),
    node({ unitKind: "entity", unresolved: true }),
    node({ unitKind: "entity", recursive: true }),
    node({ unitKind: "entity", truncated: true }),
  ].map(iconId);
  assert.equal(new Set(ids).size, ids.length, ids.join());
  assert.equal(ids[6], "circuit-board");
});

test("finds the node of the caret, with its parents for reveal", async () => {
  const tree = answer();
  const dut = tree.roots[0].children[0];
  const fifo = dut.children[0].children[0];
  dut.statementLocation = {
    uri: "file:///project/tb/tb_uart.vhd",
    range: { start: { line: 21, character: 2 }, end: { line: 30, character: 4 } },
  };
  dut.architectureLocation = place("rtl/uart.vhd", 20, 16);
  fifo.statementLocation = {
    uri: "file:///project/rtl/uart.vhd",
    range: { start: { line: 41, character: 4 }, end: { line: 44, character: 10 } },
  };
  const tb = "file:///project/tb/tb_uart.vhd";
  const uart = "file:///project/rtl/uart.vhd";
  // In an instance statement.
  assert.equal(nodeAt(tree.roots, tb, { line: 25, character: 0 }), dut);
  assert.equal(nodeAt(tree.roots, uart, { line: 43, character: 0 }), fifo);
  // Elsewhere in a file: the unit it declares, nearest above.
  assert.equal(nodeAt(tree.roots, tb, { line: 40, character: 0 }), tree.roots[0]);
  assert.equal(nodeAt(tree.roots, uart, { line: 30, character: 0 }), dut);
  assert.equal(nodeAt(tree.roots, uart, { line: 0, character: 0 }), undefined);
  assert.equal(nodeAt(tree.roots, "file:///project/other.vhd", { line: 3, character: 0 }), undefined);

  const provider = new HierarchyProvider(() => fakeClient(tree));
  const [root] = await provider.getChildren();
  const fetched = root.children[0];
  assert.equal(provider.getParent(fetched), root);
  assert.equal(provider.getParent(fetched.children[0].children[0]), fetched.children[0]);
  assert.equal(provider.getParent(root), undefined);
});
