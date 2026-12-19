# vfl for VS Code

VHDL, Verilog and SystemVerilog support for VS Code, powered by the [vfl](https://github.com/thewenneur/vhdl-fmt-lint)
language server:

- **Diagnostics** as you type: syntax errors, cross-file semantic checks and lint rules.
- **Quick fixes**, and **Fix All** (`vfl: Fix All Lint Findings in File`, or on save, below).
  Besides each rule's own fix: rename a declaration to follow a naming convention
  everywhere, add the `use` clause for a name declared in a package, associate the ports
  an instantiation leaves out, or silence the rule
  on the line or in the file with a `-- vfl-ignore` comment.
- **Formatting** with every rule from your `vfl.toml`.
- **FPGA vendor files**: Quartus settings (`.qsf`, `.qip`), SDC / XDC constraints
  (`.sdc`, `.xdc`), Libero and Radiant physical constraints (`.pdc`, `.ldc`), Lattice
  preferences (`.lpf`) and Gowin constraints (`.cst`) are highlighted, and linted as you type with the
  [`vendor/*` rules](https://github.com/thewenneur/vhdl-fmt-lint/blob/main/docs/lints.md#vendor):
  misspelled commands, options and names, missing arguments and files, duplicate
  assignments, pin conflicts and ports the design does not have. Tcl scripts are linted
  too when a Tcl extension gives them the `tcl` language.
- **Go to definition**, **find references**, **highlights**, **hover** (with types),
  **signature help**, **rename**, **completion** (including record elements and protected
  type methods), **document and workspace symbols**, across the whole project and into
  the bundled `std` and `ieee` libraries.
- **Inlay hints** with the port, generic or parameter name before each positional actual of
  a port map, generic map or call (and, if you want, the mode and type of each port); **go
  to implementation** (an entity's architectures, a component's entity, a package's or
  subprogram's body), **go to type definition** and **go to declaration** (from a body to
  what it completes); **linked editing** of a name and its `end` name; **expand selection**;
  **call hierarchy** for subprograms and for the instance tree (who instantiates an entity,
  what its architecture instantiates); and an **"N instances" code lens** on entities and
  components, which lists them when clicked.
- **Code generation**: insert an entity or component instantiation or a component
  declaration at the cursor, or generate a testbench (also offered as a code action on an
  entity declaration).
- **Documentation and diagrams**: generate the documentation of the project, or show the
  page of the current file's entity, with its symbol, block diagram, port maps, state
  machines and hierarchy, in a view beside the editor (the diagram button in the editor
  title bar).
- **Design Hierarchy** view in the Explorer: the instantiation tree of the project from a top
  you pick, or from every entity or Verilog module nothing else instantiates, across the two
  languages, with generate statements as groups
  and the instances that bind to nothing flagged. Click an instance to open it; its context
  menu opens the entity, architecture or module, makes it the top, or generates its testbench.
  The view follows the caret: the instance or unit it is in is selected and scrolled to.
- **Rename** and **find references** treat a package and its body, a subprogram and its
  body, and an entity and the components named after it (with their ports and generics) as
  one thing, work on record elements, and refuse a new name that would clash with another.
- **Syntax highlighting** for VHDL-93, 2008 and 2019, and **semantic highlighting** from
  the analysis: signals, ports (with their mode), variables, constants, generics, types,
  subprograms, entities, components, packages and enumeration literals each get their own
  token type. `signal`, `port`, `constant`, `generic`, `procedure`, `label`, `unit` and
  `attribute` fall back to standard types (`variable`, `parameter`, `function`, ...) in
  themes that do not know them; to pick your own colors, use
  `editor.semanticTokenColorCustomizations`, for example
  `"rules": { "signal": "#c586c0", "port.out": { "bold": true } }`.

**Verilog and SystemVerilog** files (`.v`, `.vh`, `.sv`, `.svh`) get syntax highlighting.
The rest is set by `mode` under `[verilog]` in `vfl.toml` (see
[configuration](https://github.com/thewenneur/vhdl-fmt-lint/blob/main/docs/configuration.md#verilog)):
by default (`mode = "names"`), VHDL that instantiates their modules resolves their ports and
parameters, with hover and go to definition; with `mode = "full"`, they also get syntax errors and lint findings as you type,
formatting (whole file, selection and on type), semantic highlighting, an outline of their
modules, parameters, ports, declarations, blocks and instances, folding, and hover, go to
definition, find references and rename, also across to VHDL, completion (the ports and
parameters of an instance after `.`, what a package declares after `::`, macros after a
backtick, system tasks after `$`, and what is visible elsewhere), signature help and inlay
hints for instances and function and task calls, the instance count above each module and
the call hierarchy of modules, functions and tasks. vfl is their default
formatter, as for VHDL; set another `editor.defaultFormatter` under `"[verilog]"` and
`"[systemverilog]"` to keep using another extension's.

The project root, sources and libraries are discovered from the code, so there is nothing to
set up. Configuration lives in `vfl.toml`, shared with the `vfl` command line; see the
[main README](https://github.com/thewenneur/vhdl-fmt-lint#configuration).

## Updates

Installed from the [Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=thewenneur.vfl),
the extension is updated by VS Code like any other. Installed from a `.vsix`, once a day the extension looks for a newer [release](https://github.com/thewenneur/vhdl-fmt-lint/releases),
installs its `.vsix` (checked against the release's `SHA256SUMS`) and offers to reload the
window. Either way, a `vfl` binary the extension downloaded is replaced by the new version's on the next
start; one you installed yourself is left alone. Set `vfl.update.automatic` to `false` to
update by hand.

## Requirements

The extension runs `vfl lsp`. It is looked up in `vfl.server.path`, then on `PATH`, then
in `~/.cargo/bin`. When none of them has it, the extension offers to download the binary of
the [release](https://github.com/thewenneur/vhdl-fmt-lint/releases) of its own version
(Linux, macOS and Windows on x86-64 and ARM): it checks the archive against the release's
`SHA256SUMS` and keeps the binary in the extension's global storage. To install `vfl`
yourself instead, download it from the release, or build it with Rust:

```sh
cargo install --git https://github.com/thewenneur/vhdl-fmt-lint vfl-cli
```

In a workspace you do not trust (**Workspaces: Manage Workspace Trust**), the workspace's
own `vfl.server.path` and `vfl.server.extraEnv` are ignored, so that opening a folder
cannot run a program of its choosing; user settings still apply.

## Status, snippets and vfl.toml

With a VHDL or Verilog file in front, the `{}` language status item in the status bar shows
the server's version and state, with **Restart**, and the `vfl.toml` that applies to the
file, with **Open** (or **Generate** when there is none).

Snippets: `entity` (an entity and its architecture), `architecture`, `process-sync` and
`process-async` (clocked processes with a synchronous or asynchronous reset),
`process-clocked` (without reset), `process-comb` (`process (all)`), `fsm` (an architecture
with a state machine), `fsm-process`, `testbench`, `for-generate`, `if-generate`, `package`
(with its body) and `record`. They are written in lower case; formatting applies the
`keyword_case` of `vfl.toml`. **vfl: Generate Testbench...** and the instantiation
commands write code for a given entity.

In Verilog and SystemVerilog files: `module` (with a parameter, a clock and a reset),
`always-ff-async` and `always-ff-sync` (a clocked block with an asynchronous or synchronous
reset; `ff-async`, `ff-sync`), `always-comb`, `case`, `fsm` (a state register and the case
that gives the next state), `for-generate` and `function`, and in SystemVerilog files
`package` and `interface` too. In a `.v` file they are written in Verilog-2001
(`always @(posedge clk or negedge rst_n)`, `always @*`, `localparam` states), in a `.sv`
file with `always_ff`, `always_comb` and a `typedef enum`.

With [Even Better TOML](https://marketplace.visualstudio.com/items?itemName=tamasfe.even-better-toml)
installed, `vfl.toml` gets completion, hover documentation and checking of its keys and
values, from the schema in [schemas/vfl.schema.json](schemas/vfl.schema.json) (fetched
from the release of the extension's version).

## Settings

| Setting | Default | |
|---------|---------|---|
| `vfl.server.path` | `""` | Path to `vfl`. `~` and `${workspaceFolder}` are expanded. |
| `vfl.server.extraEnv` | `{}` | Extra environment variables for the server. |
| `vfl.lint.preset` | `""` (not set) | Your own lint preset, over the project's `vfl.toml`: `none`, `recommended` or `strict`. |
| `vfl.format.style` | `""` (not set) | Your own format style, over the project's `vfl.toml`: `default`, `leading-comma`, `compact` or `classic`. |
| `vfl.format.<key>` | not set | Your own value of each `[format]` key of `vfl.toml`, over the project's: `vfl.format.keyword_case`, `vfl.format.align.assignment`, `vfl.format.declaration_case.signal`, `vfl.format.blank_lines.before_begin` (a number or `{ "min": 0, "max": 1 }`), ... Search `vfl.format` in the Settings editor for all of them. |
| `vfl.verilog.mode` | `""` (not set) | Your own `mode` of `[verilog]`, over the project's `vfl.toml`: `off`, `names` or `full`. With `full`, Verilog and SystemVerilog files get everything without a `vfl.toml` that says so. |
| `vfl.verilog.include_dirs`, `vfl.verilog.defines` | not set | Your own `` `include `` directories (relative to the project root) and macros (`"NAME"` or `"NAME=value"`), over the project's `[verilog]` keys. |
| `vfl.configFile` | `""` (not set) | A `vfl.toml` of your own, outside the project, with all your overrides: absolute, `~/...`, or relative to the workspace folder. Its keys go over the project's, read again when it changes; `vfl.config` and the settings above win over it. |
| `vfl.config` | `{}` | Any other `vfl.toml` key of your own, over the project's, as JSON: `{ "lint": { "rules": { "style/line-length": { "level": "warn", "max": 100 } } } }`. The settings above win over it. |
| `vfl.format.onType` | `false` | Format the line you just finished as you type (`;` or Enter). |
| `vfl.format.onSave` | `false` | Format VHDL and Verilog files when you save them. |
| `vfl.inlayHints.ports`, `.generics`, `.parameters` | `true` | Inlay hints with the formal name before positional port map, generic map and call actuals. |
| `vfl.inlayHints.portTypes` | `false` | Inlay hints with the mode and type of the port after each port map actual. |
| `vfl.hierarchy.top` | `""` | Top entity or Verilog module of the **Design Hierarchy** view (`name` or `library.name`); empty for every entity or module nothing else instantiates. |
| `vfl.hierarchy.testbenches` | `true` | Without a top, start the hierarchy from testbenches (entities without ports) too. |
| `vfl.trace.server` | `"off"` | Log LSP traffic (`messages` or `verbose`). |

The `vfl.inlayHints.*` settings you set win over `[lsp.inlay_hints]` in a project's
`vfl.toml`; those you leave alone follow it. `editor.inlayHints.enabled` turns all inlay
hints off, or shows them only while Ctrl+Alt is held.

`vfl.lint.preset`, `vfl.format.*`, `vfl.verilog.*` and `vfl.config` are not set by default, so the project's
`vfl.toml` decides. Set one and it wins over `vfl.toml` for that key, in your editor only:
the command line, CI and git hooks keep checking the team's `vfl.toml` (see
[Team work](../../docs/configuration.md#team-work)). To share the settings in effect with
the project, run `vfl: Generate Project Config (vfl.toml)`. A check box setting
(`vfl.format.use_tabs`, ...) goes back to not set with **Reset Setting** in its gear menu.

The extension makes itself the default formatter for VHDL. To format on save, set
`"vfl.format.onSave": true` or run `vfl: Toggle Format on Save` (VHDL, Verilog and
SystemVerilog; only the changed lines are rewritten, so the view does not move). VS Code's own
`editor.formatOnSave` works too. To format and fix on save:

```json
"[vhdl]": {
  "editor.formatOnSave": true,
  "editor.codeActionsOnSave": { "source.fixAll.vfl": "explicit" }
}
```

**Format Selection** formats the selected lines, and the whole statements and aligned lines
they touch. With `"vfl.format.onType": true`, typing `;` formats its line and Enter formats
the line above; `on_type = false` under `[format]` in `vfl.toml` turns it off for a project.

## Commands

- `vfl: Restart Language Server`, after rebuilding `vfl` for instance.
- `vfl: Fix All Lint Findings in File` applies every safe fix.
- `vfl: Toggle Format on Type` turns `vfl.format.onType` on or off, in the workspace if it
  is set there, else in the user settings.
- `vfl: Toggle Format on Save` does the same for `vfl.format.onSave`.
- `vfl: Show Language Server Output`.
- `vfl: Insert or Update File Header` writes the header of `[header]` in `vfl.toml` at the
  top of the file, with its git history, or brings the header there up to date (also
  under **Source Action...**). Git runs only then, or on each save with
  `update_on_save = true` under `[header]`.
- `vfl: Insert Entity Instantiation...`, `vfl: Insert Component Instantiation...` and
  `vfl: Insert Component Declaration...` ask for an entity or a Verilog module of the
  project and insert the code at the cursor. The instantiation is written in the language
  of the file: a Verilog one (`m u_m (.clk(clk), ...);`) in a Verilog or SystemVerilog file.
- `vfl: Generate Testbench...` writes `<entity>_tb.vhd` next to the entity (`<module>_tb.v`
  or `<module>_tb.sv` next to a module) and opens it.
- `vfl: Generate Project Config (vfl.toml)` writes the settings in effect to `vfl.toml` at
  the project root and opens it, with the keys at their default value as comments: the preset and style settings above when
  the project has no `vfl.toml`. It asks before replacing one.

- `vfl: Generate Documentation` (also in the explorer context menu of a folder) runs
  `vfl doc` on the project and offers to open the index: an HTML one in the browser, a
  Markdown or AsciiDoc one in the editor. Where and how it is written comes from `[doc]`
  in `vfl.toml`.
- `vfl: Generate Specification` (also in the explorer context menu) runs `vfl spec` on
  the project and offers to open the specification of the file's first entity or module, else the
  index: the interface with the clock of each port, clocks and resets, behavior, state
  machines, registers, sub-blocks and requirements, from the code and its `@spec`, `@req`
  and `@verifies` comments. Where and how it is written comes from `[doc.spec]` in `vfl.toml`.
- `vfl: Show Diagrams`, the diagram button in the title bar of a VHDL, Verilog or
  SystemVerilog editor, shows the
  documentation page of the first entity or module (else package) of the file, with its diagrams, in
  a view beside the editor. Diagrams zoom with the buttons over them, Ctrl or Cmd + wheel,
  or `+` `-` `0`, and pan by dragging. Links to other entities open their pages in the view. The page
  is drawn again when a VHDL or Verilog file is saved, and follows the light or dark color theme. Its
  HTML is written to the extension's storage, not to the project. A file with no page (it
  declares no entity, module or package, or it is a Verilog file of a project whose
  `[verilog]` `mode` is `"off"`) gets the index, with a message that says so.
  The diagrams, the documentation and the specification are written by the `vfl` command,
  which reads the project's `vfl.toml`: `vfl.verilog.*` and the other settings of the editor
  over `vfl.toml` do not apply to them.

- `vfl: Search Hierarchy...` (the search button of the **Design Hierarchy** view) filters the
  tree as you type: it keeps the nodes whose label, entity, architecture or generate scheme
  holds the text (case ignored), with the nodes above them expanded and the nodes below them.
  The search stays, shown beside the view's title, until `vfl: Clear Hierarchy Search` (the
  button next to it) or an empty search; it filters the last tree, so the server is not asked.

- `vfl: Select Hierarchy Top...` (the target button of the **Design Hierarchy** view) lists
  the entities and Verilog modules of the project, the tops first, and keeps the one picked in the workspace's
  `vfl.hierarchy.top`; **Automatic** clears it. `vfl: Refresh Hierarchy` asks the server
  again; the view also refreshes itself after a save and after the server analyzed an edit,
  while it is visible. Its items have **Open Entity**, **Open Architecture**, **Set as
  Top** and **Generate Testbench** in their context menu; a Verilog module has **Open
  Module** in place of the first two.

The generated code follows `[format]` and `[generate]` in `vfl.toml`. Documentation is
only generated by these commands, never while you type.

## Keyboard shortcuts

Every command can be bound to a key: open **Preferences: Open Keyboard Shortcuts**
(Ctrl+K Ctrl+S, Cmd+K Cmd+S on macOS), search for `vfl`, and double-click a command. The
extension ships no default shortcut, so none of yours or VS Code's is taken. In
`keybindings.json` (**Preferences: Open Keyboard Shortcuts (JSON)**):

```json
[
  { "key": "ctrl+alt+f", "command": "vfl.fixAll", "when": "editorTextFocus" },
  { "key": "ctrl+alt+d", "command": "vfl.showDiagrams", "when": "editorLangId == vhdl" },
  { "key": "ctrl+alt+i", "command": "vfl.insertInstance", "when": "editorLangId == vhdl" },
  { "key": "ctrl+alt+u", "command": "vfl.insertInstance", "args": "uart", "when": "editorLangId == vhdl" }
]
```

The insert commands and `vfl.generateTestbench` take an entity name as `args`; they skip
the entity list then.

The features that come from the language server are VS Code's own commands, which work
for vfl and can be rebound the same way:

| Action | Command | Default |
|---|---|---|
| Format document | `editor.action.formatDocument` | Shift+Alt+F |
| Format selection | `editor.action.formatSelection` | Ctrl+K Ctrl+F |
| Quick fix | `editor.action.quickFix` | Ctrl+. |
| Generate testbench (on an entity) | `editor.action.refactor` | Ctrl+Shift+R |
| Generate fixture values (on selected constants, signals, variables) | `vfl.generateFixtures`, or `editor.action.refactor` | Ctrl+Shift+R |
| Update instances or calls to an interface, remove a signal everywhere (in an entity's header, a component, a subprogram's parameters, a signal declaration) | `editor.action.refactor` | Ctrl+Shift+R |
| Add package body stubs (in a package), move the selected types, subtypes, constants and components of an architecture to the package of the entity (`[generate] package_name`, or one the library has) | `editor.action.refactor` | Ctrl+Shift+R |
| Next / previous problem | `editor.action.marker.nextInFiles`, `editor.action.marker.prevInFiles` | F8, Shift+F8 |
| Problems of the project | `workbench.actions.view.problems` | Ctrl+Shift+M |
| Go to definition | `editor.action.revealDefinition` | F12 |
| Go back | `workbench.action.navigateBack` | Alt+Left (Windows), Ctrl+Alt+- (Linux) |
| Go to implementation | `editor.action.goToImplementation` | Ctrl+F12 |
| Go to type definition | `editor.action.goToTypeDefinition` | |
| Find references | `editor.action.goToReferences` | Shift+F12 |
| Call hierarchy | `editor.showCallHierarchy` | Shift+Alt+H |
| Expand selection | `editor.action.smartSelect.expand` | Shift+Alt+Right |
| Linked editing of `end` names | `editor.action.linkedEditing` (or `"editor.linkedEditing": true`) | Ctrl+Shift+F2 |
| Rename | `editor.action.rename` | F2 |
| Go to symbol in file | `workbench.action.gotoSymbol` | Ctrl+Shift+O |
| Go to symbol in project | `workbench.action.showAllSymbols` | Ctrl+T |
| Show type | `editor.action.showHover` | Ctrl+K Ctrl+I |
| Show parameters | `editor.action.triggerParameterHints` | Ctrl+Shift+Space |
| Complete | `editor.action.triggerSuggest` | Ctrl+Space |

Defaults are those of Windows and Linux; macOS uses Cmd for Ctrl.

## Notes

The server analyzes the project around its workspace folder. In a multi-root workspace,
each folder (that is not inside another) gets a server of its own, started when the folder
has a `vfl.toml` at its top or a VHDL or Verilog file of it is opened; the commands use the
server of the file in front. A file outside every folder is checked while it is open in a
workspace of one folder, but the files around it are not loaded, so names it takes from
them are not resolved.

## Development

```sh
npm ci
npm run check        # type-check
npm test             # grammar, snippets, download and diagrams view tests
npm run test:e2e     # runs VS Code against target/debug/vfl (build it first)
npm run package      # builds vfl-<version>.vsix
```

Install the package with `code --install-extension vfl-0.22.11.vsix`.
