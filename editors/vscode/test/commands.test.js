// Checks that every command can be bound to a key: each command the
// extension registers is declared in package.json (so it is listed in
// Keyboard Shortcuts), and each declared one is registered.

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");

const root = path.join(__dirname, "..");
const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
const declared = pkg.contributes.commands.map((c) => c.command);

/**
 * The ids passed as string literals to `registerCommand` in src/. The one
 * internal command, the target of the links of the diagrams view, is
 * registered through a constant and stays out of the list on purpose.
 */
function registered() {
  const ids = new Set();
  for (const file of fs.readdirSync(path.join(root, "src"))) {
    const text = fs.readFileSync(path.join(root, "src", file), "utf8");
    for (const m of text.matchAll(/registerCommand\(\s*"([^"]+)"/g)) {
      ids.add(m[1]);
    }
  }
  return ids;
}

test("every registered command is declared", () => {
  const ids = registered();
  assert.ok(ids.size >= declared.length);
  for (const id of ids) {
    assert.ok(declared.includes(id), `${id} is not in contributes.commands`);
  }
});

test("every declared command is registered", () => {
  const ids = registered();
  for (const id of declared) {
    assert.ok(ids.has(id), `${id} is declared but never registered`);
  }
});

test("every command is in the vfl category", () => {
  for (const c of pkg.contributes.commands) {
    assert.equal(c.category, "vfl", c.command);
    assert.ok(c.command.startsWith("vfl."), c.command);
  }
});

test("menu entries name declared commands", () => {
  for (const [menu, items] of Object.entries(pkg.contributes.menus)) {
    for (const item of items) {
      assert.ok(declared.includes(item.command), `${menu}: ${item.command}`);
    }
  }
});

test("an instantiation and a testbench are offered in Verilog files, VHDL code is not", () => {
  const when = (clause, id) => {
    // `editorLangId == vhdl`, or `editorLangId =~ /^(vhdl|verilog)$/`.
    const m = /^editorLangId (==|=~) (.+)$/.exec(clause);
    assert.ok(m, clause);
    return m[1] === "==" ? m[2] === id : new RegExp(m[2].slice(1, -1)).test(id);
  };
  const clauses = (command) => [
    ...pkg.contributes.commands.filter((c) => c.command === command).map((c) => c.enablement),
    ...Object.values(pkg.contributes.menus)
      .flat()
      .filter((item) => item.command === command)
      .map((item) => item.when),
  ];
  for (const id of ["vhdl", "verilog", "systemverilog"]) {
    for (const command of ["vfl.insertInstance", "vfl.generateTestbench"]) {
      for (const clause of clauses(command).filter(Boolean)) {
        assert.ok(when(clause, id), `${command} in ${id}: ${clause}`);
      }
    }
    for (const command of ["vfl.insertComponent", "vfl.insertComponentInstance"]) {
      for (const clause of clauses(command)) {
        assert.equal(when(clause, id), id === "vhdl", `${command} in ${id}: ${clause}`);
      }
    }
  }
});

test("diagrams, documentation and the specification are offered on Verilog files", () => {
  /** A `when` clause of `||` and `&&` over the keys below, for a file of language `id`. */
  const holds = (clause, id) =>
    clause.split(" || ").some((any) =>
      any.split(" && ").every((term) => {
        if (term === "explorerResourceIsFolder") {
          return false;
        }
        if (term === "resourceScheme == file") {
          return true;
        }
        const m = /^(?:editor|resource)LangId (==|=~) (.+)$/.exec(term);
        assert.ok(m, clause);
        return m[1] === "==" ? m[2] === id : new RegExp(m[2].slice(1, -1)).test(id);
      }),
    );
  const items = Object.entries(pkg.contributes.menus).flatMap(([menu, list]) =>
    list.map((item) => ({ menu, ...item })),
  );
  for (const command of ["vfl.showDiagrams", "vfl.generateDocs", "vfl.generateSpec"]) {
    const clauses = items.filter((item) => item.command === command);
    assert.ok(clauses.length > 0, command);
    for (const { menu, when } of clauses) {
      for (const id of ["vhdl", "verilog", "systemverilog"]) {
        assert.ok(holds(when, id), `${command} in ${menu} on ${id}: ${when}`);
      }
      assert.ok(!holds(when, "plaintext"), `${command} in ${menu}: ${when}`);
    }
  }
  // The diagrams follow a save of a file in any of the three languages.
  const source = fs.readFileSync(path.join(root, "src", "extension.ts"), "utf8");
  assert.match(source, /diagrams && LANGUAGES\.includes\(doc\.languageId\)/);
});
