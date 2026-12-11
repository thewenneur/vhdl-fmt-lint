# vfl.toml for AI assistants

A guide for AI coding assistants (and the people who brief them) that create or change a
project's `vfl.toml`. It says how to find out what the project needs, what to write, and
how to check the result. Every key is in [configuration.md](configuration.md), every rule in
[lints.md](lints.md); this page does not repeat them. To give an assistant this guide, point
it at this file, or copy it into the project's `AGENTS.md`, `CLAUDE.md` or a skill.

## The short version

1. Look before writing: `vfl project`, `vfl config show`, `vfl rules`.
2. Write only the keys that differ from the defaults. An empty `vfl.toml` is valid and
   means "all defaults".
3. Put the file at the project root, with `root = true`.
4. Check: `vfl config show` must succeed, `vfl lint` must print no `unknown lint rule` or
   `has no option` warning, and `vfl fmt --check` / `vfl lint` must give the result the user asked for.

## Commands to inspect a project

| Command | Tells you |
|---------|-----------|
| `vfl config show [PATH]` | The effective configuration for a file or directory, every key with its value, and the config files it came from (`# from ...` lines). Fails with the bad key and the valid ones when a config is invalid. |
| `vfl project [PATH]` | The project root and why (`(Config)`, `(Vcs)`, ...), the VHDL standard, every source file, its library and the reason for it. |
| `vfl rules` | Every lint rule with its level in `recommended` and `strict`, whether it has a fix, whether Verilog files get it, and a summary. |
| `vfl rules --explain RULE` | One rule in full: what it reports, what it reports in Verilog files (or that it is VHDL only), its options and its fix. Read it before setting options. |
| `vfl lint [PATH]` | The findings with the current config. `--output-format json` for machine-readable output. |
| `vfl fmt --check [PATH]` | Which files the formatter would change, without writing them; `--diff` shows how. |

Run them from the project directory. They need no network and change no file.

## Rules for writing vfl.toml

- **Minimal.** Do not copy `vfl config show` output into the file: it pins every default and
  hides what the project actually chose. Write a key only when the user wants something other
  than its default. Keep a short comment on why for anything not obvious.
- **One file at the root.** The outermost `vfl.toml` (below the version-control root) is the
  project root. Add `root = true` so that a config in a parent directory cannot join in.
- **Nested files override, they do not repeat.** A `vfl.toml` in a subdirectory applies to
  the files under it and needs only the keys it changes. Tables merge key by key, but any
  array (`exclude`, `extensions`, `[[lint.waiver]]`) *replaces* the outer one.
- **`[project]` belongs at the root.** In a nested file only `standard` and `max-file-size`
  have an effect.
- **Do not list libraries by default.** vfl places files in libraries itself, from VUnit,
  FuseSoC, Vivado, Quartus, `.f` lists, `vhdl_ls.toml` and the code. Add
  `[project.libraries]` only for a file that `vfl project` shows in the wrong library.
- **Quote rule ids.** They contain `/`: `"sema/unused-signal" = "off"`.
- **Levels are** `"off"`, `"info"`, `"warn"`, `"error"`. Presets are `"none"`,
  `"recommended"` (default) and `"strict"`.
- **A table of options turns a rule on.** `"naming/signal" = { prefix = "s_" }` enables the
  rule at `warn`; add `level = ...` to choose another level. `naming/*`,
  `style/magic-number` and `style/file-header` are off in every preset and need this.
- **Prefer config to source comments** for whole files or directories: a `[[lint.waiver]]`
  with a `reason` instead of `-- vfl-ignore-file` in generated or vendor code. Use
  `-- vfl-ignore rule` in the source for a single line, and `-- vfl-ignore-start rule` /
  `-- vfl-ignore-end rule` around a region.
- **Editor settings override vfl.toml key by key, in the editor only.** Any key set in VS Code,
  Notepad++ or Zed (a format setting, a lint preset, a rule) wins over `vfl.toml` for that key; the command
  line, CI and git hooks read `vfl.toml` alone. Write the team's rules in `vfl.toml`, not in
  editor settings (see [Team work](configuration.md#team-work)).
- Optional, for completion in editors with Taplo or Even Better TOML: start the file with
  `#:schema https://raw.githubusercontent.com/thewenneur/vhdl-fmt-lint/main/editors/vscode/schemas/vfl.schema.json`.

## From the user's words to keys

| The user wants | Write |
|----------------|-------|
| VHDL-93 or VHDL-2019 | `[project]` `standard = "93"` or `"2019"` |
| Skip generated or third-party files entirely | `[project]` `exclude = ["build/**", "ip/generated/**"]` (`.gitignore` is honoured already) |
| Other file extensions | `[project]` `extensions = ["vhd", "vhdl", "vho"]` (the full list: it replaces the default) |
| 2-space indent, tabs | `[format]` `indent = 2`, `use_tabs = true` |
| Upper-case keywords | `[format]` `keyword_case = "upper"` |
| Shorter lines | `[format]` `max_width = 100`, and `"style/line-length" = { max = 100 }` to report them |
| Leading commas | `[format]` `style = "leading-comma"` |
| Compact or old-school layout | `[format]` `style = "compact"` or `"classic"`, then override single keys |
| `end entity foo;` everywhere | `[format]` `end_label = "add"`, `end_keyword = "add"` |
| No column alignment | `[format.align]` every key `= false`; or `style = "compact"` |
| Align only consecutive lines | `[format.align]` `scope = "contiguous"` |
| More (or fewer) checks | `[lint]` `preset = "strict"` (or `"none"`) |
| A rule off, or stricter | `[lint.rules]` `"sema/unused-signal" = "off"`, `"sema/inferred-latch" = "error"` |
| A naming convention | `[lint.rules]` `"naming/signal" = { prefix = "s_", case = "snake" }`; see `vfl rules --explain naming/signal` |
| Silence a rule in some files | `[[lint.waiver]]` with `files`, `rules` and a `reason` |
| Adopt vfl on a codebase with many findings | `vfl lint --write-baseline vfl-baseline.json`, then `[lint]` `baseline = "vfl-baseline.json"` |
| Check, format and lint Verilog/SystemVerilog too | `[verilog]` `mode = "full"` (the default, `"names"`, reads them only for the modules VHDL instantiates) |
| Ignore Verilog entirely | `[verilog]` `mode = "off"` |
| `` `include `` files in other directories | `[verilog]` `include_dirs = ["include", "../shared/include"]`, relative to the project root |
| Macros the simulator or synthesis defines | `[verilog]` `defines = ["SYNTHESIS", "WIDTH=8"]` |
| Macros from a file compiled first | `[verilog]` `define_files = ["rtl/defines.vh"]` |
| `.v` files written in SystemVerilog | `[verilog]` `standard = "1800-2017"` |
| Other Verilog file extensions | `[verilog]` `extensions = ["v", "vh", "vp"]`, `sv_extensions = ["sv", "svh", "svp"]` (the full lists) |
| Verilog-2001, SystemVerilog-2012 | `[verilog]` `standard = "1364-2001"`, `sv_standard = "1800-2012"` |
| Verilog naming conventions | `[lint.rules]` `"naming/module" = { case = "snake" }`, `"naming/parameter" = { case = "upper" }`, `"naming/task" = { prefix = "do_" }` |
| `begin` on its own line, `else` after `end` | `[format.verilog]` `begin`, `else` |
| Honour `// verilator lint_off` comments | `[verilog]` `verilator_pragmas = true` |
| Testbench names, clock period, placeholder for values to fill in | `[generate]` `testbench_name`, `clock_period`, `placeholder`, `package_name`, `components_package_name`, ... |
| Documentation output | `[doc]` `out_dir`, `format`, `title`; `[doc.diagrams]` to pick diagrams |
| Share one config across repositories | `extends = "../shared/vfl.toml"` at the top |

When a request matches no row, search [configuration.md](configuration.md) for the setting,
and `vfl rules` for the rule. If vfl has no such setting, say so rather than inventing a key:
an unknown key makes every command fail.

## Recipes

### A new project

```toml
#:schema https://raw.githubusercontent.com/thewenneur/vhdl-fmt-lint/main/editors/vscode/schemas/vfl.schema.json
root = true

[project]
exclude = ["build/**"]
```

That is often all. Then run `vfl project` and check that every source is listed and in the
right library.

### Match the style the code already has

Read a few files, pick the keys that describe them (indent, `keyword_case`, separators,
`end_label`), write them, and run `vfl fmt --check`. Few changed files means the config
matches; if most files change, look at what changes in one (`vfl fmt --diff file.vhd`) and adjust.

```toml
root = true

[format]
indent = 2
keyword_case = "upper"
interface_separator = "leading"
association_separator = "leading"
```

### Stricter rules for the design, looser for testbenches

```toml
# vfl.toml
root = true

[lint]
preset = "strict"

[lint.rules]
"style/line-length" = { level = "error", max = 100 }
"naming/signal" = { prefix = "s_" }
```

```toml
# tb/vfl.toml: only what changes for testbenches
[lint.rules]
"sema/unused-signal" = "off"
"naming/signal" = "off"
```

### Vendor and generated code

```toml
[[lint.waiver]]
files = ["ip/vendor/**"]
reason = "vendor code, not ours to change"

[[lint.waiver]]
files = ["src/top.vhd"]
rules = ["sema/unused-signal"]
message = "`spare_"
reason = "spare signals kept for the next board revision"
```

To keep vendor files out of the formatter as well, use `[project]` `exclude` instead: excluded
files are skipped by every command, so nothing in them is checked or formatted.

### A project with Verilog or SystemVerilog

Look first: `vfl project` lists the Verilog sources, and the include directories and macros
the tool files of the project already give (`.f` lists, FuseSoC, Vivado, Quartus, VUnit,
hdlmake, Questa), which need no key. Write `include_dirs` and `defines` only for what
`vfl lint` still reports as `verilog/missing-include` or `verilog/undefined-macro`.

```toml
root = true

[verilog]
mode = "full"                    # check, format and lint .v and .sv files
include_dirs = ["include"]       # for `include "defs.svh"
defines = ["SYNTHESIS", "WIDTH=8"]

[lint.rules]
"verilog/default-nettype" = "warn"            # off in "recommended"
"naming/module" = { case = "snake" }          # modules, interfaces and programs
"naming/parameter" = { case = "upper" }
"naming/task" = { prefix = "do_" }
```

- Without `mode = "full"`, nothing in the Verilog files is reported or formatted, whatever
  the rules say. `vfl check`, `vfl lint` and `vfl fmt` say that they skip a Verilog file
  only when one is named on the command line (`vfl lint rtl/fifo.v`): run on a directory,
  they pass over the Verilog files without a word.
- A macro defined in one file and used in another (a `defines.vh` compiled first) needs
  `define_files = ["rtl/defines.vh"]`: each file is read on its own.
- `vfl rules` has a `verilog` column, and `vfl rules --explain RULE` says what a rule
  reports in Verilog files. A `localparam` follows `naming/constant`, a net or a variable
  of a module `naming/signal`, a port `naming/port`.
- In the source, the suppression comments are `// vfl-ignore rule` and
  `// vfl-ignore-file rule`, and `// vfl: off` / `// vfl: on` for the formatter.
- Classes, covergroups, properties, sequences and constraints are read and not checked.

[examples/mixed](../examples/mixed/README.md) is such a project, with a VHDL top.

### Two projects in one repository

Give each its own `vfl.toml` with `root = true`, in its own directory. Without `root = true`
the outer one would absorb the inner one.

## Changing an existing vfl.toml

1. Read the file and run `vfl config show` on the directory concerned, to see which files
   already apply (`# from ...`) and what the current values are.
2. Edit the file that owns the setting: the root file for project-wide settings, a nested file
   for a subtree. Do not add a second root.
3. Change the key in place; do not append a duplicate table header (`[format]` twice is a
   TOML error).
4. Validate as below, and tell the user what changed in the formatted or linted output.

## Validating

```sh
vfl config show            # must succeed; an invalid key or type names itself and stops here
vfl lint                   # "unknown lint rule" / "has no option" warnings: a misspelt id or option
vfl fmt --check            # files the new [format] would change
vfl project                # root, standard and libraries
```

- An unknown key, or a value of the wrong type, is an error and every command stops: fix it
  before anything else.
- An unknown rule id or rule option is only a warning (`unknown lint rule`, `has no option`),
  and it is ignored: the command still runs, so read the warnings. `vfl rules --explain RULE`
  lists a rule's options.
- `vfl config show` prints the merged result. Check there that the value you wrote is the one
  in effect for the files concerned, since a nested file or `extends` can override it.

## Mistakes to avoid

- Inventing keys or rule ids. Every key is in [configuration.md](configuration.md), every
  rule in `vfl rules`.
- Writing `rust_hdl`-style library lists out of habit: vfl finds libraries itself.
- Expecting an inner array to add to the outer one: it replaces it.
- Setting `[project]` keys in a nested file and expecting them to apply.
- Using other tools' option names (VSG, vhdl_ls): vfl reads `vhdl_ls.toml` for libraries
  only, and its own settings are only in `vfl.toml`.
