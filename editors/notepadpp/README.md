# vfl for Notepad++

A Notepad++ plugin that formats and lints VHDL with vfl, as you type, and brings the
features of the vfl language server to Notepad++: types, parameter hints, completion,
quick fixes, go to definition, find references, rename and symbol search, and the
documentation and diagrams of `vfl doc`.

![Problems shown under each line in Notepad++](screenshot.png)

The formatter and linter are built into the plugin, so there is nothing else to install: no
`vfl` executable on the `PATH` and no LSP client plugin. The plugin finds the project around
each file like `vfl lint` does, so names resolve across files, and it reads the same
`vfl.toml` settings.

## Features

Everything that needs the project runs in the background: opening the first file of a large
project, linting, hovering or completing never freezes Notepad++. Results appear when they
are ready, and are dropped if the file changed in the meantime.

- **Lint as you type**: problems are underlined and their messages shown under the line,
  400 ms after you stop typing (`lint_delay_ms` under `[lsp]` in `vfl.toml` changes it),
  and when a VHDL file is opened, switched to or saved.
  Unsaved edits in the file count; other files are read from disk, and files changed
  outside Notepad++ are picked up when you come back to it. Unused names are greyed out.
- **Names colored by meaning**: signals, ports, constants (and generics and enumeration
  literals), variables (and parameters), types and subprograms each get a color, from what
  the analysis resolved them to, refreshed along with the problems. The colors follow a
  light or dark theme.
- **Hover** over a name to see what it is, its type and its declaration, and over an
  underline to see the problem.
- **Parameter hints**: typing `(` or `,` in a subprogram call, port map or generic map
  shows the signature, with the parameter being typed highlighted. Overloads are listed
  one per line. The hint follows the caret and closes when it leaves the call. In a
  Verilog file, it shows the ports or parameters of the module being instantiated and the
  arguments of a function or task call.
- **Completion** after a dot: the elements of a record, the methods of a protected type,
  the units of a library, the declarations of a package. Elsewhere, **Complete word** lists
  what is visible at the caret and the VHDL keywords. An icon shows what each item is, and
  the status bar says more about the selected one. In a Verilog file, the list opens
  after the dot of a named connection (the ports or parameters not connected yet) or of a
  struct or instance, after `::` (what a package declares), after a backtick (macros and
  directives) and after `$` (system tasks).

![Parameter hints for a call in Notepad++](assist.png)
- **Format document**, as one undo step that keeps the caret and scroll position.
  Optionally on every save, or as you type. **Format selection** formats only the selected lines.
- **Next problem** / **Previous problem** jump between problems. **List problems in project**
  lists those of every file, like the language server's problems view.
- **Quick fixes**: **Fix problem at caret** lists the fixes for the problem at the caret:
  the rule's own fix, renaming a name everywhere to follow a naming convention, adding the
  `use` clause for a name declared in a package, associating the ports an instantiation
  leaves out, or silencing the rule on the line or in
  the file with a `-- vfl-ignore` comment. **Fix all problems** applies every safe fix in
  the file.
- **Go to definition**, also into the bundled `ieee` and `std` sources, and **Go back**.
  **Go to implementation** (an entity's architectures, a component's entity, a package's or
  subprogram's body) and **Go to type definition**.
- **Show call hierarchy** lists the callers and callees of a subprogram, or the
  architectures that instantiate an entity and what it instantiates; of a Verilog
  function, task or module the same way. **Expand selection**
  grows the selection to the enclosing name, expression, statement or declaration.
- **Find references** lists every use of a name across the project; choosing one opens it.
  **Highlight uses** (off by default, in the settings) marks the uses of the name at the
  caret in the file, reads and writes in two colors.
- **Rename symbol** renames a name everywhere it is used, in every file of the project, as
  one undo step per file. Renaming in files other than the current one asks first. A
  package and its body, a subprogram and its body, and an entity and the components named
  after it (with their ports and generics) are renamed together; record elements can be
  renamed too; a name that would clash with another is refused.
- **Go to symbol in file** lists the file's declarations, nested; **Go to symbol in project**
  searches the declarations of the whole project.
- **Show design hierarchy** opens the **Design hierarchy** panel, docked like the Function
  List: the instantiation tree of the project, from each entity or Verilog module nothing
  else instantiates (or from the top you set), across the two languages, with generate
  statements and blocks as groups and the instances that bind to nothing marked.
  Double-click a node to go to the instance; right-click it to go to the entity or
  architecture, set it as the top, or generate its testbench. The tree follows the caret
  (the instance or unit it is in is shown in bold), and each kind of node has its own icon.
- **Code generation**: insert an entity or component instantiation or a component
  declaration at the caret, or generate a testbench next to the entity.
- **Documentation and diagrams**: write the documentation of the project, or open the page
  of the current file's entity, with its symbol, block diagram, port maps, state machines
  and hierarchy, in the browser.

- **FPGA vendor files**: Quartus settings (`.qsf`, `.qip`), SDC and XDC constraints
  (`.sdc`, `.xdc`), Libero and Radiant physical constraints (`.pdc`, `.ldc`), Lattice
  preferences (`.lpf`), Gowin constraints (`.cst`) and Tcl scripts are linted as you type
  with the `vendor/*` rules (misspelled commands, options and names, missing arguments and
  files, duplicate assignments, pin conflicts, ports the design does not have). They are
  highlighted as Tcl (`.lpf` and `.cst` as C, for their `//` comments) unless another
  language was chosen for them.

- **Verilog and SystemVerilog**: set by `mode` under `[verilog]` in `vfl.toml` (see
  [configuration](../../docs/configuration.md#verilog)). By default (`mode = "names"`),
  VHDL that instantiates their modules resolves their ports and
  parameters. With `mode = "full"`,
  `.v`, `.sv` and their header files are also formatted (as a whole, a selection, on save
  or as you type), their syntax errors and lint findings are shown as you type, their
  names are colored by meaning, **Go to symbol in file** lists their modules, ports,
  parameters, declarations, blocks and instances, and hover, go to definition, find
  references, highlights, rename, parameter hints, completion and the hierarchies work
  in them.

## Commands

All under **Plugins > vfl**. Every one of them, the settings included, can be given a
keyboard shortcut: open **Settings > Shortcut Mapper**, choose the **Plugin commands** tab,
type `vfl` in the filter, then double-click a command (or select it and click **Modify**) and
pick its keys. The shortcut is shown next to the command in the menu. The plugin ships none,
so none of Notepad++'s own is taken; the mapper says when a key is already in use.

Notepad++ saves these shortcuts in `shortcuts.xml` by the position of each command in the
menu, so new commands are only ever added at the end of the menu: shortcuts keep their
commands when the plugin is upgraded.

| Command | |
|---|---|
| Format document | Formats the current file with its `vfl.toml` settings. Files with syntax errors are not formatted; the caret goes to the first error. |
| Format selection | Formats the selected lines, or the caret's line, with the whole statements and aligned lines they are part of. |
| Lint document | Lints the current file, whatever its language, and goes to the first problem. |
| Next problem, Previous problem | Moves to the next or previous problem and shows its message. |
| List problems in project | Lists the problems of every file of the project, as the language server's problems view shows them, with unsaved edits counted; choosing one opens it. |
| Fix problem at caret | Lists the fixes for the problems at the caret (or in the selection), and comments that silence their rules; a single safe fix is applied directly. |
| Fix all problems | Applies every fix that can be applied safely to the current file, as one undo step. |
| Clear problems | Removes the underlines and messages from the current file. |
| Go to definition | Opens the declaration of the name at the caret; on the name of a body (a subprogram's, a package's), what it completes. Library units such as `ieee.std_logic_1164` open as read-only copies of the bundled sources. |
| Go back | Returns to where Go to definition, Find references or a symbol list jumped from. |
| Find references | Lists every use of the name at the caret, in the whole project. |
| Rename symbol | Asks for a new name and renames the name at the caret everywhere, the `end` names that repeat it included. Files that change on disk since they were analyzed are skipped. |
| Go to symbol in file | Lists the declarations of the current file. |
| Fold code | Notepad++ folds VHDL and Verilog itself, from the fold margin or the **View** menu; the language server's folding is for editors that have none. |
| Go to symbol in project | Searches the declarations of the project by name, starting from the word at the caret. |
| Show design hierarchy | Shows or hides the **Design hierarchy** panel, docked on the right at first (drag it anywhere; Notepad++ reopens it at startup if it was open). It holds the instantiation tree of the project, with unsaved edits counted: each entity or Verilog module nothing else instantiates (testbenches included), then its instances as `label : entity (architecture)` or `label : module`, whichever language instantiates which. Generate statements and blocks group the instances inside them; instances of nothing in the project are marked `[not found]`. Double-click a node, or press Enter, to go to the instance. The search box at the top of the panel keeps, as you type, the nodes whose text holds what is typed (case ignored), with the nodes above them expanded and the nodes below them; empty it to get the whole tree back, with the nodes you had expanded. The right-click menu has **Go to instance**, **Go to entity** (**Go to module**), **Go to architecture**, **Set as top** (the tree then starts from that node; **Show all tops** goes back), **Generate testbench** and **Refresh**. The tree is the project of the file in front, named in the panel's title (`Design hierarchy - name of the project folder`); each project keeps its own top and expanded nodes when you switch between files of different projects. The tree is asked for only while the panel is open: when it opens, after a save, and when another VHDL or Verilog file comes to the front; nodes you expanded stay expanded. While the panel is open, the tree follows the caret: the instance whose statement holds it, else the entity or architecture it is in, is selected and shown in bold, with the nodes above it expanded and the tree scrolled to it. Each kind of node has its own icon: a square badge for tops (**E** entity, **T** testbench, **M** Verilog module), **G** generate statements and **B** blocks; a round one for instances (**E** entity, **C** component, **F** configuration, **M** module), **!** not found, **R** recursive and **…** not expanded. |
| Insert entity instantiation, Insert component instantiation, Insert component declaration | Lists the entities and the Verilog modules of the project, those of the current file first, and inserts the code for the one picked at the caret. The instantiation is written in the language of the file: a Verilog one (`m u_m (.clk(clk), ...);`) in a Verilog or SystemVerilog file. |
| Generate testbench | Lists the entities and the Verilog modules of the project and writes a testbench for the one picked next to it (`<entity>_tb.vhd`, or `<module>_tb.v` or `<module>_tb.sv` for a module, see `[generate]` in `vfl.toml`), then opens it. |
| Refactor at caret | Carries a change across the project so that it stays valid. In an entity's header: its components take its generic and port clauses, and every instance drops the associations of what is gone and associates what it must (an object of the same name, else `open`); positional associations are named first when the formals before them changed; signals wired to a port whose type changed take its new type. In a component: its instances follow it. In a subprogram's parameters: its other declaration or body takes the same specification and every call follows. On a signal declaration: removes the signal, its assignments and its name in sensitivity lists, with `open` where it was a port's actual (refused when it is read anywhere else). Other files are opened and left unsaved for review. Rename a port with **Rename symbol** first, which keeps its connections. In a package: adds to its body (or a new body after it) a stub for every subprogram, deferred constant and protected type the body lacks. On types, subtypes, constants and components of an architecture that the selection touches: moves them to the package of the entity (`[generate] package_name`, `<entity>_pkg` by default, or a package of the entity the library already has), at its end when the project has it, else in a new package before the architecture, and uses it there. |
| Generate fixture values | Gives the constant, signal and variable declarations the selection touches (or the one at the caret) an initial value of their type and size, for tests: a bit string as wide as the vector, an integer in its range, an enumeration literal, an aggregate for records and arrays. Widths that depend on generics use their default values. The values look random but depend only on the name, so asking again gives the same ones. Replaces an initial value already there. |
| Insert or update file header | Writes the header of `[header]` in `vfl.toml` at the top of the file, with the file's git history one commit per line, or brings the header there up to date: the history and the fields are rewritten, text written under a field and `vfl-ignore-file` comments are kept. Git runs only then, in the background. With `update_on_save = true` under `[header]`, the header is also brought up to date as the file is saved, before formatting on save. |
| Generate specification | Writes the specification of the current file's project as `vfl spec` does, where and how `[doc.spec]` in `vfl.toml` says, then opens the page of the file's first entity (else the index): an HTML one in the default browser, a Markdown or AsciiDoc one in Notepad++. In the background, like the documentation. |
| Generate documentation | Writes the documentation of the current file's project as `vfl doc` does, where and how `[doc]` in `vfl.toml` says, then opens the index: an HTML one in the default browser, a Markdown or AsciiDoc one in Notepad++. It is written in the background, so Notepad++ stays responsive on large projects. |
| Generate project config (vfl.toml) | Writes the settings in effect at the root of the current file's project to its `vfl.toml`, and opens it. Keys at their default value are written as comments, to uncomment and change: the lint preset and format style below when the project has no `vfl.toml`. It asks before replacing one. |
| Show diagrams | Writes the HTML documentation of the current file's project to a temporary folder (`%TEMP%\vfl_npp\diagrams`) and opens the page of the first entity (else package) of the file in the default browser. |
| Show type | Shows what the name at the caret is, as hovering it does. |
| Show parameters | Shows the parameter hints of the call around the caret, or of the module instance or function call in a Verilog file. Notepad++ cannot show the formal names inline as other editors do (inlay hints); this shows them for one call or map. |
| Complete word | Lists the completions at the caret, in VHDL and Verilog files. Notepad++ keeps **Ctrl+Space** for its own completion, so map this to another key if you use it often. |
| Format on type | Formats the line of a `;` just typed, or the line above a new line (off by default). `on_type = false` under `[format]` in `vfl.toml` turns it off for a project. |
| Format on save | Formats VHDL and Verilog files when they are saved (off by default). With **Save All**, only the file in front is formatted. Files larger than 512 KB are saved unformatted, with a note in the status bar, so that saving stays quick; `format_on_save_max_kb` in the settings file changes the limit. |
| Lint automatically | Lints VHDL and Verilog files as described above (on by default). |
| Show messages under lines | Shows each message under its line (on by default); with it off, hover or use Next problem. |
| Code assistance | Types on hover, parameter hints and completion after a dot (in a Verilog file also after `::`, a backtick and `$`), on by default. The three commands above work either way. |
| Highlight uses | Highlights the uses of the name at the caret (off by default: filling the highlights could break double-click selection, so copying a word failed). |
| Color names by meaning | Colors signals, ports, constants, variables, types and subprograms (on by default). Input ports are blue, output ports red, and `inout`/`buffer` ports pink. |
| Update automatically | At startup, installs a newer [release](https://github.com/thewenneur/vhdl-fmt-lint/releases/latest) of the plugin, checked against its `SHA256SUMS` (on by default). The new DLL is used from the next start. See [Updates](#updates). |
| Check for updates now | Installs a newer release now, or says why it could not (offline, proxy, ...) or that this one is the latest. |
| My lint preset (over vfl.toml)... | Opens the **My settings** window on your own lint preset (`none`, `recommended`, `strict`), over the `vfl.toml` of the project; **not set** by default, so `vfl.toml` decides. Only this editor uses it: the command line, CI and git hooks keep checking `vfl.toml`. |
| My format style (over vfl.toml)... | Opens the same window on your own format style (`default`, `leading-comma`, `compact`, `classic`); **not set** by default. |
| My format settings (over vfl.toml)... | Opens the same window on the `[format]` keys: it lists the lint preset, the format style and every `[format]` key of `vfl.toml` (alignment, `declaration_case`, `blank_lines` ranges included), each **not set** by default. Pick a value from the list, or type one (`3`, `{ min = 0, max = 1 }`); the key's help shows next to it, and OK checks the values. The preset and style are saved in `vfl_npp.ini`, the format keys in `vfl_npp.toml`, over the `vfl.toml` of every project. |
| My Verilog mode (over vfl.toml)... | Opens the same window on your own `mode` of `[verilog]` (`off`, `names`, `full`), over the `vfl.toml` of the project; **not set** by default. With `full`, Verilog and SystemVerilog files are checked, formatted and outlined without a `vfl.toml` that says so. `include_dirs`, `defines` and the other `[verilog]` keys go in the settings file below. |
| My settings file (over vfl.toml) | Opens `plugins\Config\vfl_npp.toml`, your own settings over each project's `vfl.toml`: any `vfl.toml` key works there (lint rules and their options, naming, ...), and saving it applies it. `extends = "C:/Users/me/vfl.toml"` (or a path relative to `plugins\Config`) puts a `vfl.toml` of yours under its keys, read again when it changes. The format settings window writes the same file, without its comments. The two menu entries above win over the file for the lint preset and format style. |
| Reload project | Re-reads the whole project from disk. Changed files are normally picked up by themselves, so this is rarely needed. |
| Go to implementation | Opens the architectures of the entity at the caret, the entity a component binds to, the body of a package, or the body of a subprogram; lists them when there are several. |
| Go to type definition | Opens the declaration of the type of the object, port, record element or function at the caret. |
| Show call hierarchy | For a subprogram at the caret, lists what calls it (subprograms and processes) and what it calls. For an entity, component, architecture or Verilog module, lists the architectures and modules that instantiate it, with how many times, and what it instantiates. Choosing one opens the call or instance. |
| Expand selection | Grows the selection to the name, expression, statement, declaration or unit around it; repeat to grow it further. |

The settings are kept in `plugins\Config\vfl_npp.ini`, and your settings over `vfl.toml`
in `plugins\Config\vfl_npp.toml`. Problems in `vfl.toml` are
shown in a message box, once per problem.

The documentation is made from the files on disk, so save the file first; it is only
written by the two commands above, never as you type.

A file is VHDL when Notepad++ shows it as VHDL, or its extension is `.vhd`, `.vhdl`, `.vho`
or `.vht`. It is Verilog when Notepad++ shows it as Verilog, or its extension is one of the
`[verilog]` `extensions` and `sv_extensions` of its project (`.v`, `.vh`, `.sv` and `.svh`
unless `vfl.toml` or the plugin's settings say otherwise). With `[verilog]` `mode = "full"`
(in `vfl.toml`, or yours with **My Verilog mode (over vfl.toml)...**), a Verilog file is
formatted, linted and fixed as a VHDL one, with its symbols, the colors of its names, the
documentation, the diagrams, the testbench and the entity instantiation command, which
writes a Verilog instantiation there. Its names are resolved as those of a VHDL file, so
the commands that go to a declaration, list or rename its uses, show a type, parameters,
completions or a hierarchy work there as well. Without `mode = "full"` they find nothing
in a Verilog file. These write or read VHDL and are for VHDL only:
**Insert component instantiation** and **Insert component declaration** (in a Verilog
file, the entity instantiation command writes the instance),
**Generate fixture values** and **Refactor at caret**.

## Install

Tested with Notepad++ 8.8.6, 64-bit.

1. Download the zip for your Notepad++ from the
   [latest release](https://github.com/thewenneur/vhdl-fmt-lint/releases/latest):
   `vfl_npp-v<version>-x64.zip` for 64-bit, `-x86.zip` for 32-bit, `-arm64.zip` for ARM64
   (**? > About Notepad++** says which one you have). Or build `vfl_npp.dll` yourself
   (below).
2. Close Notepad++ and unzip it into the `plugins` folder of its install directory (usually
   `C:\Program Files\Notepad++\plugins`), so the DLL ends up in `plugins\vfl_npp\vfl_npp.dll`.
   A DLL you built goes in a new `plugins\vfl_npp` folder.
3. Start Notepad++. **Plugins > vfl** appears.

### Updates

At each start the plugin asks GitHub for the latest release, in the background (from the
`releases/latest` redirect, not the rate-limited API). When it is
newer, it downloads the zip for its architecture with Windows' `curl.exe`, checks it against
the release's `SHA256SUMS`, and puts the new `vfl_npp.dll` in place of its own (the loaded one
becomes `vfl_npp.dll.old`, removed at the next start). Restart Notepad++ to use it. Windows 10
or later is needed for this; offline, nothing is said. **Plugins > vfl > Check for updates now**
does the same at once and tells every outcome, network errors included. When Notepad++ is in a folder only an
administrator can change, such as `C:\Program Files`, the plugin asks once per release whether
to install it, and Windows then asks for permission. Turn off
**Plugins > vfl > Update automatically** to update by hand.

## Build

On Windows, with Rust installed:

```sh
cargo build --release -p vfl-npp
```

The plugin is `target\release\vfl_npp.dll`. For 32-bit or ARM64 Notepad++, add
`--target i686-pc-windows-msvc` or `--target aarch64-pc-windows-msvc`.

From Linux, with `mingw-w64` installed:

```sh
rustup target add x86_64-pc-windows-gnu
cargo build --release -p vfl-npp --target x86_64-pc-windows-gnu
```

## Parity with the language server

Every request the vfl language server answers has a command here; `src/parity.rs` lists
which, and its tests fail when the server gains a request or a kind of code action that the
plugin does not offer yet.

## How it works

Notepad++ has no built-in language-server support, so rather than going through a
third-party LSP client this is a native plugin. It is written in Rust and links the vfl
crates directly:

- `src/engine.rs` formats, lints and answers the editor queries for a buffer: hover,
  parameters, completion, definitions, references, rename, symbols and fixes. It keeps
  each project it has seen loaded, as the language server does, with the
  buffer's unsaved text in place of the file on disk, and re-analyzes only the design units
  an edit can affect. The answers come from the language server's own code, through
  `vfl_lsp::editor`, so they match what VS Code shows. It is portable and unit-tested on
  every platform.
- `src/worker.rs` runs the engine on a thread of its own, so Notepad++ never waits for a
  project to load or a file to be analyzed. Each request carries a copy of the buffer;
  a newer lint, hover or completion request replaces one still waiting, and an answer
  computed for text that changed since is dropped. Only formatting runs on Notepad++'s
  thread, because saving waits for it.
- `src/plugin.rs` is the Notepad++ side: the exported plugin functions, the menu, showing
  problems with Scintilla indicators, annotations and call tips, and showing types,
  parameter hints and completion lists.
- `src/tools.rs` is the navigation and refactoring side: lists of locations, symbols and
  fixes, jumps and the way back, rename across open files, and highlighting uses.
- `src/docs.rs` writes the documentation with `vfl_doc`, from the project loaded like
  `vfl doc` loads it, and finds the page of a file. It is portable and unit-tested too.
- `src/win.rs` declares the few Win32, Scintilla and Notepad++ definitions it uses.

To find what slows Notepad++ down, set the environment variable `VFL_NPP_TRACE` to a file
path before starting it: each call into the plugin that keeps Notepad++ busy for more than
0.2 ms is appended to that file with its duration in microseconds.

Messages under lines use Scintilla annotations, which other plugins may also use; the plugin
replaces the annotations of a VHDL file each time it lints it. Turn **Show messages under
lines** off if that conflicts with another plugin.
