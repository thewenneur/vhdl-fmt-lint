# Changelog

The extension is released with vfl and has its version. This file lists the changes to the
extension itself; the language server's, which the extension's features come from, are in
the [vfl changelog](https://github.com/thewenneur/vhdl-fmt-lint/blob/main/CHANGELOG.md).

## [Unreleased]

## [0.22.11] - 2026-12-19

### Changed

- Ships vfl 0.22.11: go to definition into `ieee`/`std` copies them to the user's cache folder on Linux and macOS instead of the shared `/tmp`; `vfl update` refuses a temporary folder made beforehand by another user; formatting replaces files atomically.

## [0.22.10] - 2026-12-17

### Changed

- Ships vfl 0.22.10: a "Wrap it in a `loop`" quick fix for processes that restart (`sema/process-restarts`); `use altera_mf.all` no longer reported as unused with a local component declaration.

## [0.22.9] - 2026-12-17

### Changed

- Ships vfl 0.22.9: the "Associate port" and "Associate every port" quick fixes insert each port where it is declared, so port maps keep the declaration order; more VHDL legality checks.

## [0.22.8] - 2026-12-16

### Changed

- Ships vfl 0.22.8: a quick fix turns state constants into an enumeration type (`sema/state-type`), and `if`/`case` generates are looked into by the multiple-drivers, combinational-loop and broken-sequence checks.

## [0.22.7] - 2026-12-15

### Changed

- Ships vfl 0.22.7: when several states a `case` leaves to `when others` are unused, the quick fixes on each state name also remove them all at once, and a fix shared by several problems on a line is listed once.

## [0.22.6] - 2026-12-15

### Changed

- Ships vfl 0.22.6: no trailing-whitespace warning on the lines inside a multi-line block comment, and `sema/association` reports a signal given to a `variable` parameter of a procedure or a variable to a `signal` parameter.

## [0.22.5] - 2026-12-15

### Changed

- Ships vfl 0.22.5: `sema/read-only-target` flags a constant, generic or literal connected to an output port of an instance, `project/library-conflict` shows on the `.qip`, `.qsf` or `.tcl` entry that sets a file aside, and the parser refuses `a and b or c` without parentheses.

## [0.22.4] - 2026-12-15

### Changed

- Ships vfl 0.22.4: `sema/fsm-missing-state` shows on each missing state's literal in the type declaration, where its quick fixes add the `when` or remove that unused state, and `project/library-conflict` no longer reports a file that several lists each put in a library vfl keeps.

## [0.22.3] - 2026-12-15

### Changed

- Ships vfl 0.22.3: a shorter `project/library-conflict` warning that names the file and reference on the other side instead of "the code", new error checks a compiler makes (`sema/alias`, `sema/static-name`, `sema/no-value`, `sema/end-name`, `sema/conformance`, `sema/fsm-missing-state` and more), and syntax errors shown alone while a file has one.

## [0.22.2] - 2026-12-14

### Changed

- Ships vfl 0.22.2: the quick fix that adds `when others` repeats the process's reset statements instead of `null`, `library altera_mf` and the other bundled vendor libraries are no longer unknown in the editor, an undefined name is no longer also reported as unused, and more names resolve (expanded names such as `proc.v`, conversions on call formals, disconnection specifications).

## [0.22.1] - 2026-12-14

### Changed

- Ships vfl 0.22.1: file headers get a `{project}` field, `{created}` is the file's creation (first commit, or creation date on disk), a new `date_format` applies everywhere, git runs faster and its errors are shown, and a full guide (docs/header.md); a conversion on the formal of a port map resolves the function or type it names.

## [0.22.0] - 2026-12-14

### Changed

- Ships vfl 0.22.0: configuration declarations resolved (go to definition, references and rename in binding maps), protected type bodies type checked, and `vfl order --top` follows components declared in another library's package.

## [0.21.3] - 2026-12-11

### Changed

- Ships vfl 0.21.3: bundled Intel `altera_mf`, `lpm`, `altera` and `altera_lnsim` declarations, `vfl-ignore-start`/`vfl-ignore-end` regions, and hover without the values of `std`/`ieee` enumerations.

## [0.21.2] - 2026-12-11

### Added

- `[generate] package_name` and `components_package_name` in the `vfl.toml` schema; **Move to package** finds the entity's existing package under other names.

## [0.21.1] - 2026-12-11

### Added

- **Search Hierarchy...** in the Design Hierarchy view's title bar filters the tree as you
  type, matches highlighted; **Clear Hierarchy Search** ends it.

## [0.21.0] - 2026-12-11

### Added

- The Refactor menu (Ctrl+Shift+R) offers to update every instance or call to an edited
  entity, component or subprogram interface, and to remove a signal everywhere.
- Format on save: `vfl.format.onSave` (off by default) and `vfl: Toggle Format on Save` format
  VHDL, Verilog and SystemVerilog files as you save them, rewriting only the changed lines.
- `vfl.configFile`: a `vfl.toml` of your own, outside the project, with all your overrides
  over the project's (absolute, `~/...`, or relative to the workspace folder).
- Published to the Visual Studio Marketplace, which updates it like any other extension. The
  Marketplace build skips the extension's own GitHub update check; the release's `.vsix`
  keeps it.
- `vfl: Insert or Update File Header` (also a source action): the `[header]` template of
  `vfl.toml`, with the file's git history one commit per line.

## [0.20.2] - 2026-12-10

### Fixed

- The update check no longer fails with HTTP 403 once GitHub's API limit (60 requests an hour
  per address) is spent: it reads the version from the redirect of the latest release page.

## [0.20.1] - 2026-12-10

## [0.20.0] - 2026-12-10

### Added

- **Snippets for Verilog and SystemVerilog**: `module`, `always-ff-async`, `always-ff-sync`,
  `always-comb`, `case`, `fsm`, `for-generate` and `function`, written in Verilog-2001 in a
  `.v` file and with `always_ff`, `always_comb` and a `typedef enum` in a `.sv` file, where
  `package` and `interface` are offered too.
- **`vfl.verilog.mode`, `vfl.verilog.include_dirs` and `vfl.verilog.defines`**: your own
  `[verilog]` keys, over the project's `vfl.toml` and not set by default. With
  `"vfl.verilog.mode": "full"`, a Verilog or SystemVerilog file gets its diagnostics,
  formatting and outline without a `vfl.toml` that says so.

### Changed

- **The VHDL Hierarchy view is the Design Hierarchy view**: it shows the Verilog modules of
  the project with its entities, whichever language instantiates which. A module can be
  picked or set as the top, opened with **Open Module** and given a testbench from its
  context menu.
- **Completion, signature help, inlay hints, instance counts and call hierarchy** work in
  Verilog and SystemVerilog files, with `[verilog]` `mode = "full"`.
- **vfl: Show Diagrams**, **Generate Documentation** and **Generate Specification** are
  offered on Verilog and SystemVerilog files (the editor's title bar and context menu, the
  explorer), and show the page of the file's module; the diagrams are drawn again when a
  Verilog file is saved. They are written by the `vfl` command from the project's
  `vfl.toml`, not from the `vfl.verilog.*` settings: a file without a page (a Verilog file
  with `[verilog]` `mode = "off"`) gets the index, and **Show Diagrams** says why.

- **vfl: Insert Entity Instantiation...** writes the instantiation in the language of the
  file it is inserted in, and the generate commands list the Verilog modules of the project
  with its entities.
- **vfl: Insert Entity Instantiation...** and **Generate Testbench...** are offered in
  Verilog and SystemVerilog files too.

## [0.19.0] - 2026-12-09

### Added

- A setting per `[format]` key of `vfl.toml` (`vfl.format.<key>`, not set by default), and
  `vfl.config` for any other key, each winning over the project's `vfl.toml` in your editor
  only.

## [0.18.3] - 2026-12-08

No changes to the extension itself; it follows vfl 0.18.3.

## [0.18.2] - 2026-12-08

No changes to the extension itself; it follows vfl 0.18.2.

## [0.18.1] - 2026-12-08

No changes to the extension itself; it follows vfl 0.18.1.

## [0.18.0] - 2026-12-08

No changes to the extension itself; it follows vfl 0.18.0.

## [0.17.0] - 2026-12-07

### Changed

- `vfl.lint.preset` and `vfl.format.style` are not set by default. Set one and it wins over
  the project's `vfl.toml` for that key, in your editor only; `vfl.toml` gives the others.
  The language status shows the settings of yours in effect.

## [0.16.0] - 2026-12-07

### Added

- The extension updates itself: once a day it installs the `.vsix` of a newer GitHub release
  (checked against its `SHA256SUMS`) and offers to reload. A server binary it downloaded
  follows on the next start, without asking again. Off with `vfl.update.automatic`.

## [0.15.0] - 2026-11-19

### Added

- **vfl: Generate fixture values** command (palette, editor context menu and Refactor menu):
  initial values of the right type and size for the selected constants, signals and
  variables.

## [0.14.1] - 2026-11-19

### Changed

- The schema for `vfl.toml` has the new defaults of `[generate] reset_pattern` and
  `active_low_pattern`.

## [0.14.0] - 2026-11-18

### Added

- The schema for `vfl.toml` has `[generate] testbench_dut`.

## [0.13.1] - 2026-11-17

### Fixed

- minimatch 11 instead of 10 (GHSA-g3hv-75wg-m249).

## [0.13.0] - 2026-11-17

### Added

- The schema for `vfl.toml` lists the 77 new lint rules and their options (see the vfl
  changelog).

## [0.12.0] - 2026-11-16

### Added

- `lint_delay_ms` under `[lsp]` in `vfl.toml` (in the schema too): problems wait for
  typing to pause that long (see the vfl changelog).

## [0.11.1] - 2026-11-16

### Changed

- **vfl: Show Diagrams** and **Generate Documentation**: more direct state machine
  diagrams (see the vfl changelog).

## [0.11.0] - 2026-11-05

### Changed

- **vfl: Show Diagrams** and **Generate Documentation**: a combinational logic diagram per
  architecture (see the vfl changelog).

## [0.10.0] - 2026-11-05

### Changed

- **vfl: Show Diagrams**: state machines write `else`, wrap long conditions and cross
  less (see the vfl changelog).

## [0.9.0] - 2026-10-16

### Added

- **vfl: Generate Specification** writes the design specification of the workspace
  (`vfl spec`), themed like the documentation.

### Changed

- **Formatting no longer scrolls the editor**: only the changed lines are replaced.

## [0.8.0] - 2026-10-16

### Added

- **Snippets** for VHDL: `entity` (with its architecture), `architecture`, clocked
  processes with a synchronous (`process-sync`) or asynchronous (`process-async`) reset or
  none (`process-clocked`), `process-comb`, `fsm` (an architecture with a state machine),
  `fsm-process`, `testbench`, `for-generate`, `if-generate`, `package` (with its body) and
  `record`.
- **Language status**: with a VHDL or Verilog file in front, the `{}` item of the status bar
  shows the server's version and state, with **Restart**, and the `vfl.toml` in effect, with
  **Open** (or "no vfl.toml", with **Generate**).
- **`vfl.toml` completion and checking** with the
  [Even Better TOML](https://marketplace.visualstudio.com/items?itemName=tamasfe.even-better-toml)
  extension: the extension gives it a JSON schema of every key.
- **Server download**: without `vfl` on the `PATH`, in `~/.cargo/bin` or in
  `vfl.server.path`, the extension offers to download the release binary of its own version,
  checks it against the release's `SHA256SUMS` and keeps it in its global storage.
- **Multi-root workspaces**: one server per workspace folder, each with its own project.
- An icon.

### Changed

- vfl is the default formatter of Verilog and SystemVerilog files too.
- In a workspace you do not trust, the workspace's `vfl.server.path` and
  `vfl.server.extraEnv` are ignored.

## Earlier versions

See the [vfl changelog](https://github.com/thewenneur/vhdl-fmt-lint/blob/main/CHANGELOG.md).
