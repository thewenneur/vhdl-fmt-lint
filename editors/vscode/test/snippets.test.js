// Checks the VHDL, Verilog and SystemVerilog snippets: their shape, that
// each one expands to code that `vfl lint` finds no error in and, for the
// Verilog ones, that `vfl fmt` only aligns (when target/debug/vfl is built),
// and that the copies for Zed are up to date.
// UPDATE_ZED_SNIPPETS=1 rewrites those copies.

const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");

const root = path.join(__dirname, "..");
const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
const read = (language) => JSON.parse(fs.readFileSync(path.join(root, "snippets", `${language}.json`), "utf8"));
const snippets = read("vhdl");
/** The Verilog and SystemVerilog snippets, by language. */
const VERILOG = { verilog: read("verilog"), systemverilog: read("systemverilog") };
const ALL = { vhdl: snippets, ...VERILOG };
const zedFile = (language) => path.join(root, "..", "zed", "snippets", `${language}.json`);
const vfl = path.join(root, "..", "..", "target", "debug", process.platform === "win32" ? "vfl.exe" : "vfl");

const prefixes = (s) => (Array.isArray(s.prefix) ? s.prefix : [s.prefix]);

/** The text a snippet inserts when every placeholder keeps its default. */
function expand(body, fileBase) {
  let text = body.join("\n").replace(/\$\{?TM_FILENAME_BASE\}?/g, fileBase);
  const values = new Map();
  // Innermost placeholders first, so that nested ones are resolved.
  for (;;) {
    const next = text
      .replace(/\$\{(\d+)\|([^,|]*)[^|]*\|\}/g, (_, n, first) => {
        values.set(n, first);
        return first;
      })
      .replace(/\$\{(\d+):([^${}]*)\}/g, (_, n, value) => {
        values.set(n, value);
        return value;
      });
    if (next === text) {
      break;
    }
    text = next;
  }
  return text.replace(/\$(\d+)/g, (_, n) => values.get(n) ?? "").replace(/\t/g, "    ");
}

/** Snippets that are design units of a file of their own. */
const UNITS = new Set(["Entity and architecture", "Testbench", "Package and body"]);
/** Snippets that are an architecture of entity `top`. */
const ARCHITECTURES = new Set(["Architecture", "State machine"]);
/** Snippets that are declarations. */
const DECLARATIONS = new Set(["Record type"]);

/** A VHDL file holding `name`'s expansion where it belongs. */
function vhdlFile(name, text) {
  const entity = [
    "library ieee;",
    "use ieee.std_logic_1164.all;",
    "",
    "entity top is",
    "    port (clk, rst : in std_logic);",
    "end entity top;",
    "",
  ].join("\n");
  if (UNITS.has(name)) {
    return text;
  }
  if (ARCHITECTURES.has(name)) {
    return `${entity}\n${text}\n`;
  }
  const declarations = DECLARATIONS.has(name) ? text : "";
  const statements = DECLARATIONS.has(name) ? "" : text;
  return [
    entity,
    "architecture rtl of top is",
    "    type state_t is (IDLE, RUN);",
    "    signal state : state_t;",
    declarations,
    "begin",
    statements,
    "end architecture rtl;",
    "",
  ].join("\n");
}

/** Verilog snippets that are a file of their own. */
const VERILOG_UNITS = new Set(["Module", "Package", "Interface"]);
/** Verilog snippets that are statements of a procedural block. */
const VERILOG_STATEMENTS = new Set(["Case statement"]);

/** A Verilog or SystemVerilog file holding `name`'s expansion where it belongs. */
function verilogFile(language, name, text) {
  if (VERILOG_UNITS.has(name)) {
    return `${text}\n`;
  }
  const sv = language === "systemverilog";
  const bit = sv ? "logic" : "wire";
  const indent = (code, by) => code.replace(/^(?=.)/gm, " ".repeat(by));
  const body = VERILOG_STATEMENTS.has(name)
    ? `    ${sv ? "always_comb" : "always @*"} begin\n${indent(text, 8)}\n    end`
    : indent(text, 4);
  return [
    "module top #(",
    `    parameter ${sv ? "int " : ""}WIDTH = 8`,
    ") (",
    `    input  ${bit} clk,`,
    `    input  ${bit} rst_n,`,
    `    input  ${bit} rst,`,
    `    input  ${bit} sel,`,
    `    input  ${bit} d,`,
    `    output ${sv ? "logic" : "reg "} q`,
    ");",
    body,
    "endmodule",
    "",
  ].join("\n");
}

test("snippets are contributed for VHDL, Verilog and SystemVerilog", () => {
  assert.deepEqual(
    pkg.contributes.snippets,
    Object.keys(ALL).map((language) => ({ language, path: `./snippets/${language}.json` })),
  );
});

test("every snippet has a unique prefix, a body and a description", () => {
  for (const [language, list] of Object.entries(ALL)) {
    const seen = new Set();
    for (const [name, s] of Object.entries(list)) {
      assert.ok(Array.isArray(s.body) && s.body.length > 0, `${language}: ${name}`);
      assert.ok(s.description, `${language}: ${name}`);
      for (const prefix of prefixes(s)) {
        assert.ok(!seen.has(prefix), `${language}: ${name}: prefix ${prefix} is taken`);
        seen.add(prefix);
      }
    }
  }
  for (const name of [...UNITS, ...ARCHITECTURES, ...DECLARATIONS]) {
    assert.ok(snippets[name], `no snippet ${name}`);
  }
  for (const name of [...VERILOG_UNITS, ...VERILOG_STATEMENTS]) {
    assert.ok(VERILOG.systemverilog[name], `no snippet ${name}`);
  }
});

test("a Verilog snippet has a SystemVerilog one of the same name and prefix", () => {
  // The same word gives the same construct in a .v and in a .sv file; a
  // package and an interface are SystemVerilog only.
  for (const [name, s] of Object.entries(VERILOG.verilog)) {
    assert.deepEqual(VERILOG.systemverilog[name]?.prefix, s.prefix, name);
  }
  const only = Object.keys(VERILOG.systemverilog).filter((name) => !VERILOG.verilog[name]);
  assert.deepEqual(only, ["Package", "Interface"]);
});

test("expanded snippets are valid VHDL", { skip: !fs.existsSync(vfl) && `${vfl} is not built` }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vfl-snippets-"));
  try {
    for (const [name, s] of Object.entries(snippets)) {
      // One project per snippet, since several declare `top`.
      const project = path.join(dir, name.replace(/\W+/g, "_"));
      fs.mkdirSync(project);
      fs.writeFileSync(path.join(project, "vfl.toml"), "root = true\n");
      const text = vhdlFile(name, expand(s.body, "top"));
      fs.writeFileSync(path.join(project, "top.vhd"), text);
      try {
        execFileSync(vfl, ["lint", "--output-format", "json", "."], { cwd: project, encoding: "utf8" });
      } catch (err) {
        assert.fail(`${name}:\n${text}\n${err.stdout}${err.stderr}`);
      }
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test(
  "expanded Verilog snippets are valid and formatted",
  { skip: !fs.existsSync(vfl) && `${vfl} is not built` },
  () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vfl-snippets-"));
    // The columns `vfl fmt` aligns follow the names typed in the placeholders.
    const unaligned = (code) => code.replace(/(\S) +/g, "$1 ").replace(/ ;/g, ";");
    try {
      for (const [language, list] of Object.entries(VERILOG)) {
        const file = `top.${language === "verilog" ? "v" : "sv"}`;
        for (const [name, s] of Object.entries(list)) {
          const project = path.join(dir, `${language}_${name.replace(/\W+/g, "_")}`);
          fs.mkdirSync(project);
          fs.writeFileSync(path.join(project, "vfl.toml"), 'root = true\n\n[verilog]\nmode = "full"\n');
          // Without the line that only holds the final cursor, which is typed on.
          const text = verilogFile(language, name, expand(s.body, "top")).replace(/^[ \t]+\n/gm, "");
          fs.writeFileSync(path.join(project, file), text);
          for (const command of ["lint", "fmt"]) {
            try {
              execFileSync(vfl, [command, "."], { cwd: project, encoding: "utf8", stdio: "pipe" });
            } catch (err) {
              assert.fail(`${language}: ${name}: vfl ${command}\n${text}\n${err.stdout}${err.stderr}`);
            }
          }
          const formatted = fs.readFileSync(path.join(project, file), "utf8");
          assert.equal(unaligned(formatted), unaligned(text), `${language}: ${name}: vfl fmt changes more than alignment`);
        }
      }
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  },
);

/**
 * The snippets for Zed: the same, without what Zed's snippets lack (choices
 * and variables), which fall back to their first choice or a placeholder.
 */
function zedSnippets(list) {
  const out = {};
  for (const [name, s] of Object.entries(list)) {
    const body = s.body.map((line) =>
      line
        .replace(/\$\{(\d+)\|([^,|]*)[^|]*\|\}/g, "${$1:$2}")
        .replace(/\$\{(\d+):\$\{TM_FILENAME_BASE\}\}/g, "${$1:name}"),
    );
    out[name] = { ...s, body };
  }
  return `${JSON.stringify(out, null, 2)}\n`;
}

test("the Zed snippets are a copy of these", () => {
  for (const [language, list] of Object.entries(ALL)) {
    const expected = zedSnippets(list);
    if (process.env.UPDATE_ZED_SNIPPETS) {
      fs.mkdirSync(path.dirname(zedFile(language)), { recursive: true });
      fs.writeFileSync(zedFile(language), expected);
    }
    assert.equal(
      fs.readFileSync(zedFile(language), "utf8"),
      expected,
      `editors/zed/snippets/${language}.json is out of date: run \`UPDATE_ZED_SNIPPETS=1 npm test\``,
    );
    assert.ok(!expected.includes("TM_FILENAME_BASE") && !/\$\{\d+\|/.test(expected), language);
  }
});
