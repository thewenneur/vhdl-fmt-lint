# Changelog

## [Unreleased]

## [0.22.11] - 2026-12-19

### Security

- `vfl update` (and the Notepad++ plugin's update) no longer unpacks into a temporary folder that
  another user of the machine could have made beforehand: with links or a binary of their own
  in it, a `sudo vfl update` could overwrite any file or install their binary.
- Go to definition into `ieee`/`std` copies those sources to the user's cache folder
  (`$XDG_CACHE_HOME/vfl` or `~/.cache/vfl`) on Linux and macOS instead of the shared `/tmp`,
  where another user could plant links that turned the copy onto the user's own files.

### Fixed

- `vfl fmt`, `vfl header` and `vfl lint --fix` write a file next to the source and rename it
  over it, so that a full disk or a run killed mid-write never leaves a source half written.
  A linked source is written through its link, and a read-only one is still refused.

## [0.22.10] - 2026-12-17

### Added

- [`sema/process-restarts`](docs/lints.md#semaprocess-restarts): a second quick fix, Wrap it in
  a `loop`, puts the statements of the process in an endless `loop ... end loop;` to repeat
  them on purpose.

### Fixed

- [`sema/unused-use`](docs/lints.md#semaunused-use): `use altera_mf.all` (or any `use lib.all`)
  is no longer reported when the unit instantiates a component it declares itself and that
  binds by default to an entity of the library.

## [0.22.9] - 2026-12-17

### Added

- [`sema/static-name`](docs/lints.md#semastatic-name): a signal, a variable or a port given
  as the actual of a generic.
- [`sema/alias`](docs/lints.md#semaalias): before VHDL-2008, a subtype indication in the alias
  of a multidimensional array object.
- [`sema/constraint`](docs/lints.md#semaconstraint): an index constraint on an array type
  declared with its bounds, and before VHDL-2008 an element of an unconstrained array type
  in an array or a record (types declared in the same design unit).
- [`sema/type-use`](docs/lints.md#sematype-use): a file type of a multidimensional array.
- [`sema/constraint`](docs/lints.md#semaconstraint): a resolution function on an access or
  file type or in an allocator, and a secondary unit whose value is not an integer number of
  an earlier unit of the same type.
- [`sema/association`](docs/lints.md#semaassociation): an array aggregate that mixes
  positional and named associations.
- [`sema/missing-body`](docs/lints.md#semamissing-body): an incomplete type with no full
  declaration.
- Syntax error: a physical type with more than one primary unit, or a primary unit with a value.

### Changed

- The quick fixes of [`sema/unassociated-port`](docs/lints.md#semaunassociated-port)
  (Associate port / Associate every port) and the interface refactors put each new
  association where its port or generic is declared, so that the map keeps the
  declaration order, instead of after the last association.

## [0.22.8] - 2026-12-16

### Added

- `vfl header --replace [FILE]` removes old headers that do not follow `[header]`
  `template` instead of keeping them under the new one, and saves them in `FILE`
  (default `vfl-old-headers.txt`).
- [`sema/state-type`](docs/lints.md#semastate-type) quick fix (unsafe): the state register
  becomes an enumeration type `<register>_t` whose literals take the names of the state
  constants; the constants are removed and literals of their values renamed.

### Changed

- `if` and `case` generates, VHDL-2008 `elsif` and `else` alternatives included, are now
  looked into by [`sema/multiple-drivers`](docs/lints.md#semamultiple-drivers) and
  [`sema/combinational-loop`](docs/lints.md#semacombinational-loop): statements count
  against those outside the generate and in the same alternative, never against another
  alternative or another generate. [`sema/broken-sequence`](docs/lints.md#semabroken-sequence)
  now checks the assignments of every generate body (`for`, `if`, `elsif`, `else`, `case`).

## [0.22.7] - 2026-12-15

### Changed

- [`sema/fsm-missing-state`](docs/lints.md#semafsm-missing-state): when several missing
  states are unused, each one's quick fixes also remove them all at once. A problem can
  now carry any number of extra fixes, and editors offer a fix shared by several problems
  on a line once.

## [0.22.6] - 2026-12-15

### Added

- [`sema/association`](docs/lints.md#semaassociation): a signal given to a `variable`
  parameter of a procedure, or a variable to a `signal` parameter (procedures declared in
  the same design unit).

### Changed

- [`style/trailing-whitespace`](docs/lints.md#styletrailing-whitespace) no longer reports
  the lines inside a multi-line block comment (VHDL-2008 `/* */`, Verilog `/* */`): their
  blanks belong to the comment, which `vfl fmt` keeps as written. Blanks after the `*/`
  are still reported.

## [0.22.5] - 2026-12-15

### Changed

- [`sema/read-only-target`](docs/lints.md#semaread-only-target) also reports a constant,
  generic, loop or generate parameter or literal connected to an `out`, `inout` or
  `buffer` port of an instance: `o => '0'`.
- `project/library-conflict` is also shown where what vfl set aside is written: on the
  entry of the `.qip`, `.qsf` or `.tcl` file that puts the file in another library, and
  on a `lib.unit` reference that does. Its reason now counts the unresolved references
  also where the lists were otherwise settled, instead of saying the references do not
  tell the opinions apart.

### Fixed

- The parser refuses logical operators of different kinds combined without parentheses
  (`a and b or c`) and a sequence of `nand` or `nor` (`a nor b nor c`), as compilers do.
- [`sema/duplicate-declaration`](docs/lints.md#semaduplicate-declaration): a character
  literal written twice in an enumeration type (`('a', 'b', 'a')`).

## [0.22.4] - 2026-12-15

### Changed

- [`sema/fsm-missing-state`](docs/lints.md#semafsm-missing-state) is reported on each
  missing state's literal in the type declaration rather than on the `case`, and the
  removal quick fix removes that one state. A type declared in another file still gets it
  on the `case`.

### Fixed

- `project/library-conflict` no longer reports a file that several lists each put in
  their own library when vfl keeps all of those libraries (UVVM's shared
  `src_target_dependent` files, listed by every VIP's `.core`). It reports a file only
  when a library a list names is dropped.

## [0.22.3] - 2026-12-15

### Added

- [`sema/fsm-missing-state`](docs/lints.md#semafsm-missing-state) (warn): a `case` on a
  state machine's state whose `when others` takes states no choice names. Two quick fixes:
  add `when <missing states>` doing what `when others` does (safe, applied by `--fix`), or
  remove the states nothing uses from the type (editors only). Editors can now offer a
  second fix for a problem.
- [`sema/alias`](docs/lints.md#semaalias) (error): the subtype indication of an alias is not
  of the type of the object it names (`alias b : bit is count;` for an integer), or the
  alias names a type or another non-object. A compiler refuses such code.
- [`sema/static-name`](docs/lints.md#semastatic-name) (error): a name in a sensitivity
  list, a port actual (before VHDL-2008) or an aggregate target has an index that reads a
  variable, signal or port, as in `wait on a(k);`. A compiler refuses such code.
  `sema/association` also reports an aggregate target that names an element twice.
- [`sema/no-value`](docs/lints.md#semano-value) (error): a unit or the label of a statement
  is used where a value is expected, as in `x <= rtl;` for an architecture `rtl`. A
  compiler refuses such code. `sema/constraint` reports one as the bound of a type too.
- [`sema/end-name`](docs/lints.md#semaend-name) (error): the name after `end` is not the
  name of the unit, component, subprogram, type or labelled statement it closes, as in
  `end architecture rtl;` for an architecture named `behav`. A compiler refuses such code.
- `sema/type-use`: an access, file or protected type used where the language allows none
  is reported: a constant, generic, signal, port or attribute of such a type (or of a
  record or array holding one), a file type whose elements are, an access type that
  designates a file type, and before VHDL-2019 a record or array with an element of a
  file type.
- `sema/interface-object`: a port declared `constant` or `variable`, a generic declared
  `signal` or with a mode other than `in`, a function parameter of a mode other than `in`
  (before VHDL-2019), a parameter of mode `linkage`, and `'stable`, `'quiet`, `'delayed` or
  `'transaction` read on a signal parameter, on a `linkage` port or (before VHDL-2008) on an
  output port are reported.
- [`sema/conformance`](docs/lints.md#semaconformance) (error): a subprogram body that does
  not repeat the specification of its declaration (`x, y : integer` against `x : integer;
  y : integer`, a mode added or left out), and the full declaration of a deferred constant
  with another subtype. A compiler refuses such code.

### Changed

- `sema/assignment-kind` also reports a signal assignment to a variable parameter (an `out`
  or `inout` parameter declared without `signal`) and a variable assignment to a signal
  parameter. `sema/standard-feature` reports a condition that is a `bit` or `std_ulogic`
  object before VHDL-2008.
- `project/library-conflict` is shorter, and names who holds each opinion: a list by its
  path from the project root, the code by the reference that places the file
  (`` `good.pkg` in tb/tb.vhd `` rather than "the code").
- `sema/read-only-target` also reports a constant, generic, loop or generate parameter or `in`
  parameter given as the actual of an `out` or `inout` parameter of a procedure.
- Syntax errors take priority over every other rule: while a file has a
  [`syntax/error`](docs/lints.md#syntaxerror), it is the only kind of problem reported for
  that file (CLI and editors), instead of mixing it with problems the patched-up tree made
  up, such as signals reported unused because a typo swallowed the statements that use
  them. With `syntax/error` off, the other rules report as before.
- `sema/others-position` moved from the lint checks to the semantic checks of `vfl-sema`,
  so tools that use the analysis alone (a simulator) see it too. It now also reports
  `others` out of place in a selected variable assignment.
- [`sema/attribute-specification`](docs/lints.md#semaattribute-specification) also reports
  an attribute that is not declared, a numeric literal that is not of the attribute's type,
  the attribute of a design unit specified outside that unit, and a specification after
  one for `others` or `all` of the same attribute and class.
- [`sema/misplaced-statement`](docs/lints.md#semamisplaced-statement) also reports a
  declaration where the language allows none of its kind (a variable that is not `shared`
  in an architecture, a signal or a component in a process or a subprogram, a constant
  without value outside a package) and a statement an entity cannot hold.
- [`sema/interface-object`](docs/lints.md#semainterface-object) also reports a parameter of
  mode `buffer`, a variable parameter of a function, a procedure named by an operator
  symbol, and a function named by a string that is no operator or with a number of
  parameters the operator does not have.
- [`sema/duplicate-declaration`](docs/lints.md#semaduplicate-declaration) also reports a
  literal written twice in an enumeration type and an element named twice in a record.
- [`sema/read-only-target`](docs/lints.md#semaread-only-target) also reports an input port
  connected, in an instantiation, to a port that is written, and
  [`sema/standard-feature`](docs/lints.md#semastandard-feature) an output port connected
  to an `inout` or `buffer` port before VHDL-2008.
- [`sema/constraint`](docs/lints.md#semaconstraint) also checks type definitions: the
  bounds of `type t is range l to r` are two integers or two reals, the bounds of an array
  index range are of one discrete type, an index is not a single value, and an array type
  does not mix `range <>` with constrained indexes. A compiler refuses such code.
- The VHDL parser refuses six forms a compiler refuses and that it accepted: an underline
  that is not between two characters of an identifier, a number or a bit string literal
  (`a__b`, `567_`, `x"_F"`), an `elsif` or a second `else` after the `else` of an if
  statement, a case statement without alternative, a record without element, and a block
  or generate statement without label.
- [`sema/association`](docs/lints.md#semaassociation) also checks aggregates: a positional
  association after a named one, an association after `others`, `others` beside another
  choice, and a choice written twice. A compiler refuses such code.
- [`sema/missing-body`](docs/lints.md#semamissing-body) also reports a subprogram declared
  in an entity, an architecture, a package body, a process or another subprogram that has
  no body in the same declarative part.

### Fixed

- `sema/no-value` no longer reports the name of a record element in an aggregate
  (`(rtl => 1)`) when a unit or a label has the same name.
- `sema/standard-feature` no longer reports an output port as read where the direction of
  the actual is not known, as in the port map of a binding indication (`for u1 : c use
  entity work.e port map (q => dout)`).

## [0.22.2] - 2026-12-14

### Changed

- The quick fixes that add `when others` (`style/case-others`, `sema/incomplete-case`) copy
  the reset statements of the clocked process (`if rst = '1'`, `if nreset = '0'`, async or
  sync) instead of `null`, so an unexpected value goes back to the reset state. Without a
  reset the body stays `null`.

### Fixed

- An undefined name comes before an unused one: an object an undefined name may mean
  (a typo such as `data_rg` for `data_reg`, a name still being typed, or an object whose
  type is undefined) is no longer reported as unused, unread or undriven, and use clauses
  are not reported unused while a name of the unit is undefined.
- The editors (VS Code, Notepad++, Zed) load the bundled vendor declarations as
  `vfl lint` does: `library altera_mf` and the other vendor libraries no longer get a
  `sema/unknown-library` note there.
- The actual of a block's generic map (`generic map (size => size)`) resolves to the
  object outside the block, and no longer to the generic that the block declares under
  the same name.
- An expanded name whose prefix is a construct around it resolves: `proc.v` (a variable of
  the process `proc`), `arch.s` and `ent.p` (a signal of the architecture, a port of its
  entity), `label.i` (the parameter of the loop or generate statement `label`). The suffix
  had no reference.
- A conversion on the formal of a call (`get(to_real(p) => x)`) resolves the function or
  the type it names; the formal side of an association was not looked at.
- A disconnection specification (`disconnect s : t after 5 ns;`) resolves the signals, the
  type and the time it names; it was skipped, so they had no reference.

## [0.22.1] - 2026-12-14

### Added

- File headers: a `{project}` field, the project name of the new `[header] project` key, or
  the name of the project root folder when it is empty. The documented template now writes
  the original author (`{author}`) and the last editor (`{editor}`) on lines of their own.
- docs/header.md: a guide to file headers, with examples of every key and field.

### Fixed

- A conversion on the formal of a port map (`to_bool(q) => s`, `small(r) => t`) resolves the
  function or the type it names; the reference was recorded without a target.
- File headers: `{created}` of a file without commits is its creation date on disk, not the
  day the header is inserted.
- File headers: changing `date_format` rewrites the dates a file without commits kept.
- File headers: git runs without a console window on Windows, its processes start together,
  and `vfl header` reads several files at once, so Notepad++ no longer stalls on a header.
- File headers: in a git repository, a git error (git not on the `PATH`, a repository of
  dubious ownership) is reported with git's message instead of writing a header with an
  empty history.

## [0.22.0] - 2026-12-14

### Added

- `vfl_verilog_syntax::parse_compiled` parses a Verilog file as a compiler reads it: like
  `parse_expanded`, and each included file is in place of its `` `include `` in the expanded
  code, with its own macros expanded and the files it includes in place too.
  `Expanded::included` gives the file and the line a place of that code comes from, and an
  error in an included file is reported at its `` `include `` with the file and the line in
  the message. For tools that need the whole code, such as a simulator; `parse_expanded`
  and the linter read included files for their macros only, as before.

- `vfl_doc::block::block_diagram` and `dataflow_diagram` give the block diagram and the
  data flow of an architecture placed but not drawn (`Diagram`: blocks with their pins,
  wires, labelled stubs), for a tool that draws them itself, such as a simulator's window.
  `block` and `dataflow` draw the same diagrams as SVG, unchanged.

- `vfl_doc::verilog_units` reads the modules, interfaces and packages of Verilog files
  for `model::build`, for a tool that builds the documentation model from files of its own
  rather than from a loaded project.

- The block configurations of a configuration declaration are resolved: the architecture
  each one names, the components of its component configurations, and in the generic map
  and the port map of a binding the generics and ports of the component, which go-to
  definition, references and rename now follow. A configuration is analyzed after the
  architectures it configures. Nothing new is reported: a name that is not found there,
  such as a component declared in a generate statement, stays unchecked.

### Fixed

- The code inside the body of a protected type is type checked like any other: a method
  called on an object declared there (`l.add(x)` in a method of another protected type)
  resolves to the methods of the object's type, so go to definition, references and the
  type errors of those subprograms work. The type pass skipped these bodies.

- Inside the body of a protected type, a method whose body comes further down is a
  candidate of a call even when another method of the same name is already defined above
  it. The call was matched against the bodies seen so far only.

- A call to a subprogram that an unresolved `use` clause may overload is no longer reported
  as a mismatch against the overloads that are visible (`writeline(buf)` with a missing
  `osvvm.TranscriptPkg`).

- `vfl order --top` keeps the entity that a component binds to by default when the
  component is declared in a package of another library (`library ip; use ip.pkg.all;` then
  `u : core`): the entity `ip.core`, its architecture and what they use were left out.

## [0.21.3] - 2026-12-11

### Added

- `-- vfl-ignore-start rule-a, rule-b` turns off only those rules up to
  `-- vfl-ignore-end rule-a` (a bare `-- vfl-ignore-end` ends every region), or to the end
  of the file. It takes a justification after `:` like `vfl-ignore`, and works with `//`
  and `/* */` in Verilog and `#` in vendor files.
- The bundled `altera_mf` declarations cover 17 more Intel megafunctions: `altdpram`,
  `altshift_taps`, `dcfifo_mixed_widths`, `altddio_bidir`, `altiobuf_in/out/bidir`,
  `altlvds_rx/tx`, `altmult_add`, `altmult_accum`, `altaccumulate`, `altsqrt`,
  `altera_std_synchronizer`, `altera_std_synchronizer_bundle`, `altsource_probe` and
  `sld_virtual_jtag`. Hover, go to definition and completion now work on them, and an
  actual of the wrong type is reported.
- Bundled declarations for three more Intel libraries: `lpm` (`lpm_components`: counters,
  adders, comparators, multipliers, dividers, muxes, RAM/ROM...), `altera`
  (`altera_primitives_components`: `ALT_INBUF`/`ALT_OUTBUF`/`ALT_IOBUF` and their forms,
  `LCELL`, `GLOBAL`, `DFF`, `dffeas`...) and `altera_lnsim` (`altera_pll`,
  `altera_syncram`, `altera_mult_add`).

### Changed

- Notepad++: the **Design hierarchy** panel is per project. It shows the project of the
  file in front, names it in its title (`Design hierarchy - cpu_core`), and keeps each
  project's top (**Set as top**) and expanded nodes when you switch between files of
  different projects.
- Hover no longer lists the values of `std` and `ieee` enumerations (`std_ulogic`,
  `boolean`, `bit`, `character`...). Enumerations of the design still show theirs.

### Fixed

- A vendor library that is only named (`library altera_mf; use altera_mf.all;`, as in
  Quartus's generated IP files) loads its bundled declarations, instead of a
  `sema/unknown-library` note.

## [0.21.2] - 2026-12-11

### Added

- `[generate] package_name` (`"{entity}_pkg"`) names the package **Move to package**
  creates, and `[generate] components_package_name` (`"{library}_components"`) the one
  `vfl new package lib` writes. Like every key, both can be set from the editors.

### Changed

- **Move to package** finds the package of the entity under other names: a package before
  the architecture in its file, a package the architecture or its entity uses whose name
  holds the entity's (`top_types`, `pkg_top`), or one so named in the same directory. A
  shared package such as `common_pkg` is not filled because it is used. The action's title
  names the package it fills.
- **Ignore on this line** turns a comment that ends the line into the justification:
  `x <= y; -- legacy` becomes `x <= y; -- vfl-ignore rule : legacy` instead of a new comment
  on the line above. Suppression comments end their rule list at `:`, so the
  justification's words are never read as rules.

## [0.21.1] - 2026-12-11

### Added

- Search in the design hierarchy, in VS Code (**Search Hierarchy...** in the view's title
  bar, **Clear Hierarchy Search** to end it) and Notepad++ (a search box at the top of the
  panel): as you type, the tree keeps the nodes whose instance label, entity, architecture
  or generate scheme holds the text, case ignored, with the nodes above them expanded and
  the nodes below them. It filters the last tree, without asking the server again.
- `vfl new package lib` prints a package declaring a component for every entity with ports
  of a library (`lib.name` names the package), and `vfl new body pkg` a package body with a
  stub for every subprogram, deferred constant and protected type of a package.
- Package refactors (kind `refactor.rewrite.interface`, **Refactor at caret** in Notepad++):
  in a package, **Add package body stubs** writes into its body, in any file of the library,
  or into a new body after it, a stub for what the body lacks; it is also the quick fix of
  `sema/missing-body`. On a selection of types, subtypes, constants and components of an
  architecture, **Move to package** moves them to `<entity>_pkg` (at its end when the
  project has it, else a new package before the architecture) and adds the use clause.

## [0.21.0] - 2026-12-11

### Added

- Notepad++: **Show design hierarchy** opens a docked **Design hierarchy** panel, a tree like
  VS Code's view instead of a list. Double-click goes to the instance; the right-click menu
  goes to the entity (module) or architecture, sets the node as the top (**Show all tops**
  goes back), generates its testbench, or refreshes. It is only asked for while open: on
  opening, after a save and when another HDL file comes to the front, on the plugin's
  background thread. Each kind of node has its own icon.
- The design hierarchy follows the caret, in VS Code and Notepad++: while the view is open,
  the instance whose statement holds the caret (else the entity or architecture it is in)
  is selected, the nodes above it expanded and the view scrolled to it. `vfl/hierarchy`
  nodes carry a `statementLocation` for this.
- VS Code: the Design Hierarchy view has icons for top Verilog modules, configuration and
  module instances and nodes left unexpanded, as Notepad++ does.
- Refactors that carry a change across the project so that it stays valid (code actions of
  kind `refactor.rewrite.interface`, **Refactor at caret** in Notepad++). In an entity's
  header: its components take its generic and port clauses, every instance drops the
  associations of what is gone and associates what it must, positional maps are named when
  the formals before them changed, and signals wired to a port whose type changed take its
  new type. In a component: its instances follow it. In a subprogram's parameters: the other
  declaration or body and every call follow. On a signal: **Remove signal everywhere**
  removes it with its assignments and sensitivity list entries, leaving `open` in port maps.
- Editor settings can point to a `vfl.toml` of your own, outside the project, holding all
  your overrides: `vfl.configFile` in VS Code, `extends = "..."` in Notepad++'s
  `vfl_npp.toml`, `"extends"` under `config` in Zed and other LSP clients. Its keys go over
  the project's `vfl.toml`, the single-key editor settings over it, and an edit of it applies
  at once (the server asks the editor to watch it).
- The VS Code extension is published to the Visual Studio Marketplace by the Release workflow
  (Trusted Publishing, no stored token), so VS Code updates it itself. The Marketplace build
  turns off the extension's own GitHub update check; the `.vsix` on the release keeps it.
- `[generate] placeholder`: text inserted where a value must be chosen by hand, instead of a
  guess such as `open`, the formal's name or `'0'`: in generated instances and testbenches
  (VHDL and Verilog), the associations of the `sema/unassociated-port` quick fix and the
  default values of the `sema/missing-branch-assignment` fix. With a name declared nowhere,
  such as `TODO`, the code does not compile until each value is chosen. Empty by default
  (the guesses as before); settable from the editors through their config overrides.
- File headers: `[header]` `template` with fields (`{file}`, `{path}`, `{author}`,
  `{email}`, the last editor `{editor}` and `{editor_email}`, `{created}`, `{modified}`, `{date}`, `{year}`) and a `{history}` line that lists
  the file's git commits, one per line, in a format of your own (`history`, `date_format`,
  `history_order`, `history_limit`). `vfl header [--check]`, the code action **Insert or
  update file header** (VS Code command, Notepad++ menu entry, Zed task) insert it or bring
  it up to date in place, keeping the text written under its lines and `vfl-ignore-file`
  comments; with `[lint] ignore_file_zone` naming a line of the template, the header holds
  the waivers zone. `update_on_save = true` updates it as the file is saved (VS Code and LSP
  clients with `willSaveWaitUntil`, Notepad++; Zed through `code_actions_on_format`). Git
  runs only on request or save, never while typing.

### Changed

- Dependencies updated: all Cargo lockfiles, rustc-hash 2, similar 3, sha2 0.11,
  vscode-languageclient 12, TypeScript 7, esbuild 0.28, and the GitHub Actions used by CI.

## [0.20.2] - 2026-12-10

### Fixed

- VS Code extension: the update check no longer fails with HTTP 403 once GitHub's API limit
  (60 requests an hour per address) is spent; it reads the latest version from the release
  page's redirect instead (#136).

## [0.20.1] - 2026-12-10

### Added

- Quick fixes (and `vfl lint --fix` fixes) for 32 more rules: `style/multiple-declarations`,
  `style/operator-precedence`, `style/literal-form`, `style/range-direction`,
  `style/unknown-pragma`, `style/missing-label`, `style/process-label`,
  `style/association-order`, `style/deprecated-package`, `sema/impure-function`,
  `sema/swapped-association`, `sema/broken-sequence`, `sema/unreachable-branch`,
  `sema/unreachable-code`, `sema/process-restarts`, `sema/synthesis-delay`,
  `sema/synthesis-initial-value`, `sema/unused-subprogram`, `sema/inout-port`,
  `sema/unneeded-others`, `sema/superfluous-reset`, `sema/missing-wait`,
  `sema/duplicate-choice`, `sema/init-reset-mismatch`, `doc/stale-reference`,
  `verilog/casex`, `verilog/default-nettype`, `verilog/unused-type`,
  `vendor/misspelled-name`, `vendor/unknown-command`, `vendor/unknown-option` and
  `vendor/duplicate-assignment`. docs/lints.md says what each fix does and whether it is safe.
- Quick fix for `sema/unsafe-fsm`: adds the safe-state attribute of the project's FPGA
  vendor, told by its vendor files (`fsm_safe_state` for AMD, `syn_encoding = "safe"` for
  Intel, Lattice, Microchip and Gowin; both when unknown). The rule now also sees the
  attribute in the package that declares the state type, and no longer reports a state
  machine whose `case` has a `when others` branch that does more than `null`.

### Changed

- [`style/case-others`](docs/lints.md#stylecase-others) (a `case` without `when others`, or a
  Verilog `case` without `default`) is now `warn` in `recommended`, not only in `strict`.

## [0.20.0] - 2026-12-10

### Added

- Quick fix for `sema/unread-signal`: removes the signal and every assignment to it, and
  leaves `open` where it was the actual of an output port.
- **Verilog macros are expanded** (with `[verilog]` `mode = "full"`): `vfl check`, `vfl lint`
  and the language server check the code a macro makes, with arguments, default arguments,
  `` `` `` and `` `" ``, and report what they find at the macro use. Macros that stand for a
  keyword, a dimension, a type, a parameter list, a case item or the size or digits of a
  number (`` `W'd1 ``) now parse. `vfl fmt` still formats the text as written.
- **`define_files` under `[verilog]`**: files whose `` `define ``s are in effect in every
  file, for projects that compile a `defines.vh` first. The values of `defines`
  (`"NAME=value"`) are now used, and `` `include `MACRO `` is followed.
- **Three Verilog rules**: [`verilog/missing-include`](docs/lints.md#verilogmissing-include)
  (an `` `include `` that is not found), [`verilog/undefined-macro`](docs/lints.md#verilogundefined-macro)
  (a macro nothing defines) and [`verilog/unchecked-names`](docs/lints.md#verilogunchecked-names)
  (says when and why the names of a module are not checked; `vfl lint` ends with the number
  of such modules). An undefined macro used in the body of another macro is reported at the
  use of that macro, and the message names the file of the project that defines the macro
  when one does. A `define_files` entry that is not a file is reported.
- **More SystemVerilog parses**: `bind`, DPI `import`/`export`, `extern` modules and
  subroutines, `alias`, `let`, `timeunit`/`timeprecision`, `primitive` (UDP) declarations,
  `matches ... &&&` conditions, and `` `begin_keywords "1364-2001-noconfig" ``. A module
  bound into another one shows in the hierarchy, also when the `bind` is in another file.
- **`[format.verilog]`** places `begin` and `else` in Verilog and SystemVerilog files:
  `begin = "same-line"` writes `if (x) begin`, `"own-line"` puts `begin` on the next line,
  and `else` does the same for an `else` after `end`. Both keep what is written by default.
- **More `[format]` settings apply to Verilog and SystemVerilog files**: `end_label` adds or
  removes the name after `endmodule`, `endfunction`, `end` and the like (SystemVerilog
  only), `space_before_label_colon` spaces it, `case_alternative = "break"` puts the
  statement of each case item on its own line, and `[format.blank_lines]` sets the blank
  lines around `begin`, `end`, `always` blocks and groups of declarations.
- **`vfl order` orders SystemVerilog files**: a package comes before the files that import
  it or name what it declares (`pkg::name`), an interface before the modules with a port of
  it, and `--top` keeps the packages and interfaces a module needs. A file that another one
  includes and that declares no module, package or interface is no longer listed as a file to
  compile. A package or module is found in the other libraries too, and the Questa script
  has `-L` for them. The Questa and Vivado scripts pass the include directories and macros
  (`+incdir+`, `+define+`, `set_property include_dirs` and `verilog_define`), and the JSON
  output has them as `include_dirs` and `defines`, for the project and for each file.
- **Tool files place Verilog files and give them include directories and macros**: `.f`
  lists (`+incdir+`, `+define+`, `-incdir`, `-define`, `-I`, `-D`), FuseSoC `.core` and EDAM
  files (`is_include_file`, and the `vlogdefine` of an EDAM file), Vivado projects and Tcl scripts
  (`read_verilog -library`, `include_dirs`, `verilog_define`), Quartus settings
  (`VERILOG_FILE`, `SYSTEMVERILOG_FILE`, `SEARCH_PATH`, `VERILOG_MACRO`), VUnit `run.py`
  (`include_dirs`, `defines`), hdlmake `Manifest.py` and Questa projects (`vlog_options`).
  Those of a tool file are for the files it lists: they are added to `[verilog]`
  `include_dirs` and `defines`, whose macros win, and `vfl project` lists them
  (`vfl config show` too, with `mode = "full"`). A file without a type is Verilog by the
  `[verilog]` `extensions` and `sv_extensions`.
- **Verilog names after `.` and `::` are checked**: `sema/unresolved-name` reports a name a
  package does not declare (`pkg::WIDHT`, `import pkg::nope;`), a field a `struct` or
  `union` does not have, a name an interface or the modport of a port does not have, and a
  name a labelled generate block does not declare. `sema/no-matching-overload` reports a
  call of a function or task with too few or too many arguments. The type of a value is
  followed through `import pkg::type_t;`, the packages a package exports (`export *::*;`)
  and the files the unit includes.
- **Verilog instances are checked against the whole project**: `verilog/unknown-module`
  (`info`, `warn` in `strict`) reports an instance of a module no file declares,
  `sema/duplicate-unit` two modules or packages with one name, and `sema/unresolved-name`
  more ports or parameter values connected by position than the module has. A Verilog
  instance of a VHDL entity is checked against the entity's ports and generics; one that
  names none of them is taken to be of another module of the name, and reported as such.
  The usual Xilinx, Intel and Lattice primitives are known by name.
- **More Verilog driver checks**: `verilog/multiple-drivers` also reports a `wire` or
  output port with two continuous drivers, and drivers of overlapping bit ranges;
  `sema/read-only-target` reports an assignment to an input port, a parameter, or a net in
  a procedure; the new `verilog/mixed-assignments` (`warn`) reports a variable assigned
  with both `=` and `<=`.
- **Unused Verilog declarations of every kind**: `sema/unused-constant` (`localparam`, with
  a fix), `sema/unused-variable` (genvars), `sema/unused-subprogram` (functions and tasks,
  those of packages with its `public` option), `sema/unused-use` (imports) and the new
  `verilog/unused-type` (`typedef`s; off, `warn` in `strict`).
- **`vfl rules` says which rules apply to Verilog files**, in a `verilog` column, and
  `vfl rules --explain` prints what a shared rule reports there.
- **`/* vfl-ignore rule */`** silences findings in Verilog files like the `//` form. With
  the new `[verilog] verilator_pragmas = true`, `// verilator lint_off CODE` ...
  `lint_on CODE` silence the matching vfl rules between them, and `lint_save` and
  `lint_restore` are followed.
- **Naming conventions for more Verilog declarations**: `naming/interface`,
  `naming/enum-member`, `naming/genvar`, `naming/modport` and `naming/macro`.
- **More rules check Verilog and SystemVerilog files** with `[verilog]` `mode = "full"`, at
  the levels they have for VHDL (the table in [docs/lints.md](docs/lints.md#verilog-and-systemverilog)
  says what each reports there):
  - widths and values: `sema/comparison-width`, `sema/index-range` (a bit or part select
    outside the declared range), `sema/value-range` (`4'hFF`) and `sema/constant-condition`
    (`if (1'b0)`, an unsigned value compared with zero);
  - `case` statements: `sema/duplicate-choice` (an item written twice, a `casez`,
    `casex` or `case ... inside` pattern that the patterns before it leave nothing to, and
    two items of a `unique` case that match one value), `sema/dont-care-compare` (an `x`
    or `z` in an item of a plain `case` or compared with `==`) and `style/case-others`;
  - clocks and resets: `sema/clock-domain-crossing`, `sema/multi-bit-synchronizer`,
    `sema/gated-clock`, `sema/clock-as-data`, `sema/mixed-clock-edges`, `sema/reset-source`,
    `sema/init-reset-mismatch`, `sema/combinational-loop` (through `assign`s and
    combinational blocks, a bit selected with a constant being followed on its own) and
    `sema/internal-tristate`;
  - synthesis: `sema/synthesis-delay`, `sema/synthesis-initial-value`,
    `sema/synthesis-loop` and `sema/infinite-loop`;
  - structure and style: `sema/hidden-declaration`, `style/one-unit-per-file`,
    `style/file-header`, `style/magic-number`, `style/process-all` (`always_comb` instead
    of a list of signals), `style/nesting-depth`, `style/multiple-declarations`,
    `style/nested-comment`, `style/range-direction`, `style/prohibited` and
    `style/missing-label` (generate blocks).
- **`verilog/casex`**, **`verilog/defparam`** and **`verilog/empty-statement`** (a stray
  `;`, with a fix): off by default, `warn` in the strict preset.
- **`sema/width-mismatch` checks the ports sized by a parameter** in Verilog instances:
  the width of `input [W-1:0] d` is computed with the values the instance gives. An
  instance a `defparam` names is left alone.
- **More Verilator codes are read with `verilator_pragmas`**: `CASEX`, `CASEOVERLAP`,
  `CASEWITHX`, `CMPCONST`, `UNSIGNED`, `SELRANGE`, `UNOPTFLAT`, `DEFPARAM`, `STMTDLY`,
  `ASSIGNDLY`, `INFINITELOOP`, `GENUNNAMED`, `VARHIDDEN` and `ASCRANGE` silence the rules
  that report the same, and `WIDTH` also silences `sema/comparison-width`.
- **`vfl doc` documents the inside of Verilog and SystemVerilog modules**: their signals,
  constants, types, functions and tasks, their `always` blocks with the clock, the reset
  and what each drives, their continuous assignments and their state machines (a state
  of an `enum` type or compared with constants in a `case`), with the data flow,
  combinational logic, clock domain and reset diagrams VHDL architectures have.
  `vfl schema fsm`, `dataflow`, `combinational`, `clocks` and `resets` draw them for a
  module.
- **SystemVerilog packages and interfaces get a documentation page**: a package with its
  parameters, types and functions; an interface with its parameters, ports, signals and
  modports. The modules that import a package or have a port of an interface are in the
  dependencies diagram and the hierarchy, and the size of a port follows `typedef`,
  `enum` and packed `struct` and `union` types, also those of a package.
- **`vfl spec` reads Verilog and SystemVerilog**: `// @spec`, `// @req` and
  `// @verifies` comments apply to the module, parameter, port, declaration, `always`
  block or instance they are written at, and a module or interface gets a specification
  page with its interface, clocks and resets, behavior, state machines, registers and
  requirements. Spec comments are left out of the documentation of a module.
- **Spec comments are read on every line of a block comment**: a `@spec`, `@req` or
  `@verifies` tag in a `/* */` comment of several lines is found on any of its lines,
  also after the `*` that starts each line, in Verilog and in VHDL-2008. Before, only a
  tag right after the `/*` was read.
- **An instance in a Verilog `generate` block is shown with the labels of its blocks**
  (`g_stage.u_reg`) in the documentation.
- **`vfl new` and the editors' generate commands take a Verilog module as they take an
  entity.** `vfl new component fifo` and `component-instance` write what a VHDL architecture
  needs to instantiate the module `fifo`; `vfl new instance fifo` writes its Verilog
  instantiation, with every parameter and port connected by name; `vfl new tb fifo` writes
  a Verilog or SystemVerilog testbench next to it (`fifo_tb.v`, `fifo_tb.sv`), with the
  clock, the reset and the design under test. Bits become `std_logic`, packed vectors
  `std_logic_vector` and parameters `integer` generics; what VHDL cannot say (an interface
  port, a width it cannot compute, a default above the range of `integer`) is marked with
  a `TODO` or left open, and the second of two names that differ by their case only is an
  extended identifier. A Verilog testbench declares the `localparam`s of the module body
  that its parameters and port types use, and an escaped name stays escaped.
- **`vfl new --lang vhdl|verilog|sv`** chooses the language of an instantiation or a
  testbench: `vfl new instance alu --lang verilog` instantiates the VHDL entity `alu` in a
  Verilog module, `vfl new tb alu --lang sv` writes its SystemVerilog testbench, and
  `--lang vhdl` gives a module a VHDL instantiation or testbench. With `--lang verilog`,
  the testbench of a SystemVerilog module is Verilog: `int` becomes `integer`, and a type
  parameter, an import, a named type or a value such as `'0` is left out or replaced, with
  a `TODO`.
- **"Generate testbench" is offered on a Verilog module header** in the editors, as on an
  entity declaration (with `[verilog]` `mode = "full"`). The `vfl/generate` request of the
  language server takes a `language`, and `vfl/entities` lists the modules with theirs.
- **Hover, go to definition, find references, highlights and rename work in Verilog and
  SystemVerilog files** (with `[verilog]` `mode = "full"`): for the signals, parameters,
  types, functions and blocks of a module, interface or package, for what is imported
  from a package or named as `pkg::name`, for the module, ports and parameters of an
  instance, for the signals and modports of an interface port, for the members of a
  `struct` or `union` (`s.field`, and the keys of an assignment pattern whose type is
  known), for what is named through an instance or a block (`u_sub.sig`, `gen_a[0].t`),
  for the arguments a call names (`f(.n(1))`), for what a package exports and what
  another file declares outside its units, and for an included file. The code that an
  `` `ifdef `` leaves out is read too: its names are found, listed and renamed with the
  rest, except those it declares itself in a routine, a block or a module of its own,
  which are other things than what the file declares under the same name. Go to declaration, type definition and implementation, selection ranges and
  linked editing of the name after `end` work there too.
- **Macros are names too**: hover shows the `` `define ``, go to definition goes to it
  from a use or from an `` `ifdef ``, find references lists every use and test of the
  macro, and rename changes them all when every file that names it is one of the
  project. A place where a macro expands to a name is listed among the references of
  that name.
- **Navigation crosses between VHDL and Verilog in both directions**: from a Verilog
  instance to the VHDL entity and its ports, and find references on a module, entity,
  port or parameter lists the instances of both languages.
- **Rename works for what Verilog declares**, from a Verilog file or from the VHDL that
  instantiates a module: the new name must be an identifier of the file's standard and
  not a keyword, and the rename is refused, with the reason, when the name is taken,
  when a `.name` or `.*` connection names it, when a macro expands to that very name,
  or, for a member of a `struct`, when it is selected from something whose type vfl
  cannot tell.
- **Workspace symbols list the Verilog units** with the functions, tasks, types and
  parameters of packages.
- **The outline of a Verilog file lists more**: labelled and `always` blocks, the names
  of an `enum`, the fields of a `struct`, modports, genvars and imports.
- **VS Code and Zed have snippets for Verilog and SystemVerilog**: `module`,
  `always-ff-async`, `always-ff-sync`, `always-comb`, `case`, `fsm`, `for-generate` and
  `function`, written in Verilog-2001 in a `.v` file and with `always_ff`, `always_comb` and
  a `typedef enum` in a `.sv` file, where `package` and `interface` are offered too.
- **The editors have a setting for `[verilog]` `mode`**, over the project's `vfl.toml` and
  not set by default: `vfl.verilog.mode` in VS Code (with `vfl.verilog.include_dirs` and
  `vfl.verilog.defines`) and **My Verilog mode (over vfl.toml)...** in Notepad++. With
  `full`, a Verilog file opened on its own is checked, formatted and outlined without a
  `vfl.toml` that says so.
- **VS Code shows the diagrams, the documentation and the specification of a Verilog
  file**: **vfl: Show Diagrams**, **Generate Documentation** and **Generate Specification**
  are offered on Verilog and SystemVerilog files, and the diagrams are drawn again when one
  is saved.
- **Completion in Verilog and SystemVerilog files** (with `[verilog]` `mode = "full"`):
  after the `.` of a named connection, the ports or parameters of the module that are not
  connected yet, VHDL entities included; after the `.` of a struct, an interface port or an
  instance, its members; after `::`, what the package declares; after a backtick, the
  macros and the directives; after `$`, the system tasks; elsewhere, what is visible at
  the cursor, the keywords of the file's standard and, where an item of a module goes, the
  modules and entities of the project, which insert a whole instantiation.
- **Signature help and inlay hints in Verilog files**: the ports or parameters of the
  module being instantiated, and the arguments of the function or task being called, with
  the one being typed highlighted; the formal name before each positional connection or
  argument, as `[lsp.inlay_hints]` has it for VHDL.
- **The design hierarchy crosses the languages**: `vfl/hierarchy` starts from the Verilog
  modules nothing instantiates as well, shows the instances of a module (with its named
  generate blocks as groups) under it, whichever language instantiates which, and takes a
  module as `top`, by its name as written where two differ only in case. Its `entities`
  list has the modules too.
- **Instance counts and call hierarchy in Verilog files**: the "N instances" code lens is
  on each module and counts its instances in both languages, the call hierarchy of a
  module lists what instantiates it and what it instantiates, and that of a function or
  task its callers and callees.
- **A mixed-language example**, [examples/mixed](examples/mixed/README.md): a VHDL design
  that instantiates a SystemVerilog module, with `[verilog]` `mode = "full"`, `include_dirs`
  and `defines`, and the documentation and specification vfl generates from it. The
  configuration guide has a Verilog lint lesson,
  [examples/config/lint/07-verilog](examples/config/lint/07-verilog), and
  [docs/ai.md](docs/ai.md) a recipe and the `[verilog]` keys for assistants that write
  `vfl.toml`.
- Quick fix for `sema/unbounded-wait`: adds `for 5 us` to the `wait` and an `assert` of
  its condition on the next line. Options `timeout` and `message` (`{condition}` stands
  for what is awaited): `"sema/unbounded-wait" = { timeout = "1 ms", message = "..." }`.
- **Rename works for what Verilog declares** (with `[verilog]` `mode = "full"`), from a
  Verilog file or from the VHDL that instantiates a module: the new name must be an
  identifier of the file's standard and not a keyword, nor a VHDL extended identifier
  (`\x\`) when both languages name it, and the rename is refused, with the reason, when
  the name is taken,
  when a `.name` or `.*` connection names it, when a macro expands to that very name,
  or, for a member of a `struct`, when it is selected from something whose type vfl
  cannot tell.

### Changed

- **A Verilog file that is a piece of another is checked as that piece**: a list of ports,
  the items of a `case`, the statements of a block, the names of an `enum` or the items of a
  class kept in an include file no longer report syntax errors, and a real error in such a
  file is still reported. `vfl fmt` leaves these files as they are.
- **An included file is also looked for among the files of the project**: `` `include
  "common_cells/registers.svh" `` finds `include/common_cells/registers.svh` without an
  `include_dirs` entry.
- **An end label that does not match is an error** (`endmodule : other`,
  `end : other`), as the standard has it. The rest of the file is still linted, as the
  code means the same with it.
- **A SystemVerilog keyword in a `.v` file says so**: the syntax error names the keyword and
  how to have the file read as SystemVerilog.
- **Long Verilog lines are broken at their operators**, as VHDL ones are, when breaking
  their lists is not enough: `?:` first (the continuation lines start under the first
  value), then `||`, `&&` and so on, following `break_expressions` and `operator_position`.
  The operators of an index or a range (`mem[base + offset]`) break last, when nothing
  else on the line can.
- **Verilog code in an `` `ifdef `` branch that is not compiled is formatted** when it reads
  as whole items, statements, ports, connections, arguments or values in braces. Half a
  statement is moved to where the branch compiled instead of it is, its lines keeping
  their indentation relative to one another. It was kept as written, at whatever
  indentation it had. Formatting a selection or the line just typed formats such a branch
  only when a selected line is in it.
- **Verilog concatenations, assignment patterns, the sets of `inside` and connections by
  position are laid out as lists**: they keep the line breaks written in them, and are
  broken one element per line only when too long. When the first value is written after
  the `{`, the lines after it start under that value (`{a,` then `b}`), unless
  `[format.align] conditional_continuation` is off. An instance with connections by
  position, or a gate, is no longer spread one connection per line.
- **Verilog module headers are joined**: `(` after `#(...)`, and the name of an instance
  after its parameter values, go on the line of the `)` before them. With
  `close_paren = "attached"` the ports are indented one level, not two.
- **A Verilog line longer than `max_width` no longer pushes the `;` and `=` of the lines
  around it out to its width**, and a line that lining up with the others would make longer
  than `max_width` stays as it is: the others line up without it.
- **Verilog constructs kept as written, such as `specify` blocks, move as one piece** when
  their first line is indented.
- **The arguments of a Verilog function or task follow `naming/variable`**, not the
  conventions for the ports of a module (`naming/port`, `naming/input-port`).
- **`project/constant-port` counts the instances in Verilog modules**: a port of a VHDL
  entity that a Verilog instance connects to something else is no longer reported.
- **Linting a Verilog file walks its tree fewer times**: the `` `default_nettype ``
  directives are read once for a file, not for each of its modules, and the rules share one
  walk for assignments, calls and selected names.
- **Renaming a VHDL entity, port or generic renames it in the Verilog modules that
  instantiate it.** The rename is refused, with the place, where it cannot be written:
  a `.name` or `.*` connection, a name a macro makes, or a new name that is not a plain
  Verilog identifier.
- **A signal connected to a port of a VHDL entity in a Verilog instance is read or driven
  by it**, following the port's mode, instead of being taken as both.
- **The pages of `vfl doc` name Verilog units as they are**: `Module`, `Interface`,
  `Parameters` and `Always blocks` instead of the VHDL words, the index counts modules
  and interfaces apart from entities, and a port of a named type has a *Type* column.
- **Editing a Verilog header updates the files that include it**: they are read again
  with the header as it is in the editor, saved or not, once typing pauses and without
  holding up the editor: those the change leaves as they were are not checked again, and
  the others a few at a time, with the requests of the editor answered in between.
  Formatting a file reads the unsaved header too, and the headers
  of the include directories, those of `include_dirs` and those the tool files give, are
  watched for changes on disk.
- **Names from packages are colored in Verilog files**: a name that is imported, named
  as `pkg::name` or declared in an enclosing scope gets the color of its declaration,
  also on the `import` line itself. Asking for the colors of a part of a file that has
  not changed costs nothing more.
- **Notepad++: Insert component instantiation and Insert component declaration**, which
  write VHDL, say so in a Verilog file instead of inserting it.
- **VS Code: Show Diagrams says why it shows the index** for a file that has no page, such
  as a Verilog file of a project whose `[verilog]` `mode` is `"off"`.
- **Notepad++: every command works in a Verilog file** but the three that write or read
  VHDL (Insert component instantiation, Insert component declaration, Generate fixture
  values): go to definition, implementation and type definition, find references, rename,
  highlight uses, expand selection, the type on hover, parameter hints, completion (also
  after `::`, a backtick and `$`), the call hierarchy and the design hierarchy, with
  `[verilog]` `mode = "full"`.
- **VS Code: the VHDL Hierarchy view is the Design Hierarchy view**: it shows Verilog
  modules, which can be picked or set as the top, opened (**Open Module**) and given a
  testbench from their context menu.
- **Verilog and SystemVerilog support is no longer "in progress".** With `[verilog]`
  `mode = "full"`, `vfl` no longer warns on standard error that it is, and VS Code and
  Notepad++ no longer show the message. The default is still `mode = "names"`: without a
  `vfl.toml` that sets it, Verilog files are read only for the modules VHDL instantiates,
  and `vfl check`, `vfl fmt` and `vfl lint` say that they skip them. What only
  verification uses (classes, covergroups, properties, sequences and constraints) is read
  and not checked.
- **`vfl --help` and the packages describe vfl as a VHDL, Verilog and SystemVerilog tool.**

### Fixed

- **An expression of thousands of terms no longer crashes vfl**: a long chain of binary
  operators (a few nested macros can make one) overflowed the stack in `vfl lint` and the
  language server. One macro use now expands to 64 KiB of code at most and is left as written
  beyond that.
- **`extern` followed by anything but a module, interface, program, primitive, function or
  task is a syntax error.**
- **Formatting a selection with `[format.blank_lines]` rules** gives the lines the blank
  lines that formatting the file does: a process, or an `always` block, after a comment
  set apart by a blank line kept its single blank line.
- Notepad++: **My lint preset** and **My format style** open the settings window (on
  their row) instead of a list at the caret, which could show nowhere.
- **`vfl check`, `vfl fmt` and `vfl config show` with a relative path find the `vfl.toml`
  above the current directory**: run inside a repository nested in the project (a clone, an
  IP with its own `.git`), they used the defaults, and so skipped every Verilog file.
- **`vfl fmt -` given Verilog without `--stdin-filename` says to pass it**, instead of the
  syntax errors of reading it as VHDL.
- Notepad++ and `scripts/pre-commit` take a file for Verilog by the `[verilog]`
  `extensions` and `sv_extensions` of its project, not only by `.v`, `.vh`, `.sv` and `.svh`.
- **`sema/width-mismatch` on an array of Verilog instances**: `sub u [3:0] (.d(bus))`
  with a `bus` that has the bits of the four `d` ports is no longer reported.
- **`sema/undriven-signal` on a queue or an array filled by its methods**: a variable
  that `q.push_back(x)`, `q.delete` or another method changes is no longer reported as
  never assigned. The built-in methods that only read (`size`, `exists`, `find`, `xor`,
  `unique`, the `next` of an enumeration, ...) still leave it undriven.
- **`sema/unresolved-name` on the iterator of an array method**: the name a call gives
  its iterator, `x` in `q.find(x) with (x > 3)`, is no longer reported as not declared.
- **`vfl doc` on two instances of one label**: the port maps of instances that two
  branches of a generate give the same label were written to one file, the second over
  the first. Each has its own file now.
- **`sema/unused-constant` on a value given to a class**: a `localparam` used in
  `pkg::driver #(.TA(TA))` is no longer reported.
- **`verilog/nonblocking-in-combinational` on a delayed assignment**: `y <= #5 a;` in an
  `always @(a)` block, which models a wire with a delay, is no longer reported.
- **`doc/stale-reference` on a requirement a Verilog module defines**: a VHDL testbench
  whose `@verifies` comment names a requirement written in a `// @req` comment is no
  longer told that nothing defines it. The editor reads a file for its requirements once,
  not each time it lints a file with a `@verifies` comment.
- **`vfl doc` on a Verilog module and a VHDL entity of one name**: the architecture of the
  entity was written on the page of the module. It is on the page of the entity, and what
  it instantiates names it (`top(rtl)`).
- **`sema/inferred-latch` on a `default` that is never taken**: `default: ;` after items
  that list every value of the selector, which is what the fix of `style/case-others`
  writes, was reported as a path that assigns nothing.
- **A request sent right after a file was saved could wait for the next message**: when
  the editor reported a change of a file whose content was the same, the language server
  answered the request that followed only once something else arrived.
- **Code actions on a file with thousands of fixable findings** took seconds, on every
  move of the cursor: the fixes that "Fix all safe vfl problems" can make together are
  now found by comparing their ranges.
- **`sema/unresolved-name` on what a wildcard import gives**: a DPI import, a `let`, a
  class or a covergroup of a package is declared in the modules that `import pkg::*;`, as
  it was for `import pkg::name;` and `pkg::name`. `sema/unused-use` no longer reports such
  an import as giving nothing when only one of these is used.
- **`for (int i = 0, j = 7; ...)` declares both variables**: the second one was reported as
  not declared.
- **A range of enumeration names declares its names**: `S0`, `S1` and `S2` for `S[3]`, `T2`
  and `T3` for `T[2:3]`. They were reported as not declared, and a `case` that lists them
  all is complete.
- **A name that starts with an instance of the project is not reported as not declared**:
  `u_dut.q` in a checker bound into a module is looked up through the modules above it
  (IEEE 1800-2017 23.8).
- **Long `else if` chains and `? :` chains parse**: 125 branches or more (an address
  decoder, a priority mux) were the syntax error `nesting too deep`, in statements, in
  generate constructs and in expressions. The branches of a chain are no longer nesting,
  up to 250 of them around one place.
- **`vfl lint --fix` no longer leaves a latch behind**: the `default: ;` that the fix of
  `style/case-others` adds to a `case` that lists every value made `sema/inferred-latch`
  report an error. A `default` that assigns less than the items do is not a path of a `case`
  that lists every value or has a `full_case` directive.
- **`vfl fmt` leaves a piece of code another file includes as it is**, as documented: it
  failed with the syntax errors of reading the piece as a whole file, so that
  `vfl fmt --check` could not pass in a project with such a file. Formatting it in an editor
  changes nothing either.
- **Ports with escaped names** (`\d-in `, `\bus$out `): the VHDL instantiation and
  testbench that `vfl new --lang vhdl` writes for such a module (`\d-in\ => ...`) are
  accepted by `vfl lint`, which reported that the module has no such port and that the port
  is not associated; a Verilog instance that connects one (`.\d-in (d)`) is no longer told
  that the module has no port `d-in`; and the diagrams of `vfl doc` show each of these ports
  once, not once connected and once open.
- **A module whose port or parameter list holds a macro that is not expanded** may have
  more ports than those written: a VHDL port map or a Verilog instance that names another
  one is no longer reported, also in the default `mode = "names"`.
- **A UTF-8 byte order mark at the start of a file is not a syntax error**, in VHDL and in
  Verilog files: `vfl check`, `vfl lint` and the language server reported `unexpected
  character` on files that Windows editors and Vivado write, which `vfl fmt` formatted.
- **Linting a Verilog module with thousands of `always` blocks** took time that grew with
  the square of their number (8 s for 32768 blocks, now under 1 s), and so did formatting a
  Verilog line of thousands of operands and `vfl spec` on a design unit with thousands of
  registers, in both languages.
- The **Ignore in this file** quick fix no longer writes above the file header: it adds the
  rule to the header's `vfl-ignore-file` comment if there is one, else goes just after the
  header. `[lint] ignore_file_zone`, a pattern, names a zone of the header for these
  comments: they go on their own line below it.

## [0.19.0] - 2026-12-09

### Changed

- **`sema/branch-clone` is split in two.** A repeated `elsif` condition, whose branch never
  runs, is now `sema/unreachable-branch` (`error`). `sema/branch-clone` keeps the duplicated
  code (an `if` doing the same in every branch, `case` alternatives that can share
  `when a | b =>`) and is `info` in `recommended` (still `warn` in `strict`). A
  `sema/branch-clone` setting in `vfl.toml` no longer covers repeated conditions.

### Added

- **Every `vfl.toml` key can be overridden from every editor.** VS Code has a setting per
  `[format]` key (`vfl.format.keyword_case`, `vfl.format.align.assignment`,
  `vfl.format.blank_lines.before_begin`, ...) and `vfl.config` for any other key.
  Notepad++ has **My format settings (over vfl.toml)...**, a window listing each `[format]`
  key with its help, and **My settings file (over vfl.toml)**, a `vfl_npp.toml` for any
  key, applied on save. Zed and other LSP clients already took any key under `config`.

## [0.18.3] - 2026-12-08

### Fixed

- **`[project.libraries]` outside the root**: entries such as `"../shared/**/*.vhd"` or
  absolute paths outside the project root now load the files they match, as
  dependencies; before, they matched nothing. The same goes for `vhdl_ls.toml` entries
  (`$VAR` expanded) and tool file lists (`.f`, `.qsf`, `run.py`, ...). The language server watches those folders
  too, through the editor's watchers or its own.

## [0.18.2] - 2026-12-08

### Fixed

- **Notepad++ updates**: the plugin reads the latest version from the `releases/latest`
  redirect instead of the GitHub API, whose limit of 60 requests an hour per IP failed
  silently. New **Plugins > vfl > Check for updates now** reports every outcome, network
  errors included, which the automatic check at startup keeps quiet.

## [0.18.1] - 2026-12-08

### Fixed

- **`sema/unused-bits`**: an index or slice that uses a generic, such as
  `c_field(num_module)`, no longer counts as reading only the bit of the
  generic's default value; it may read any bit.

## [0.18.0] - 2026-12-08

### Added

- **`vfl lint --fail-on info|warn|error`**: the lowest level of finding that fails
  (default `error`; `--deny-warnings` is `--fail-on warn`).
- **`vfl update`** replaces `vfl` with the latest release for this platform, checked
  against its `SHA256SUMS`, like the editor plugins; `--check` only reports.
- **Git pre-commit hook** ([scripts/pre-commit](scripts/pre-commit)): formats the staged
  VHDL/Verilog files, then refuses the commit when `vfl lint` on the repository finds
  syntax errors or findings at the failing level (`git config vfl.failOn info|warn|error`,
  default `error`).

## [0.17.0] - 2026-12-07

### Added

- **vfl.toml guide for AI assistants** ([docs/ai.md](docs/ai.md)) and an [llms.txt](llms.txt)
  index: how an assistant inspects a project, writes a minimal `vfl.toml`, changes one and
  checks it. A test checks that its examples load and name existing rules.

### Changed

- **Editor settings override `vfl.toml` key by key** instead of applying only to projects
  without one. They are empty by default; each key an editor sets (VS Code
  `vfl.lint.preset` / `vfl.format.style`, Notepad++ **My lint preset** / **My format
  style**, the LSP `config` option) wins, and `vfl.toml` gives the others. The command
  line, and so CI and git hooks, still reads `vfl.toml` alone: a team shares one config and
  each member works their own way. See
  [Team work](docs/configuration.md#team-work).
- Notepad++ saves these settings under new keys (`my_lint_preset`, `my_format_style`), so
  they start unset.

### Fixed

- A misspelt rule option (`"naming/signal" = { prefx = "s_" }`) is reported as a
  configuration warning, as an unknown rule id already was, instead of being ignored silently.
- `vfl` no longer panics when the reader of its output goes away (`vfl rules | head`): it
  stops quietly with status 141.

## [0.16.0] - 2026-12-07

### Added

- **Editor plugins update themselves** from the latest GitHub release, each download checked
  against the release's `SHA256SUMS`:
  - VS Code looks once a day, installs the newer `.vsix` and offers to reload; a `vfl` binary
    it downloaded is replaced by the new version's on the next start. Off with
    `vfl.update.automatic`.
  - Notepad++ looks at each start and puts the newer `vfl_npp.dll` in place for the next one.
    In `C:\Program Files` it asks for administrator permission (once per release). Off with
    **Plugins > vfl > Update automatically**.
  - Zed downloads the server binary of the latest release instead of the extension's own
    version, so the server updates each time Zed starts it.

## [0.15.0] - 2026-11-19

### Added

- **Generate fixture values**: on the selected constant, signal and variable declarations (or
  the one at the caret), an editor action gives each an initial value of its type and size,
  for tests: a bit string as wide as the vector (widths through generics use their default
  values), an integer in its range, an enumeration literal, aggregates for records and arrays.
  The values look random but depend only on the name. A refactoring code action
  (`refactor.rewrite.fixture`), `vfl.generateFixtures` in VS Code, and
  **Plugins > vfl > Generate fixture values** in Notepad++.

### Changed

- **Port tables in `vfl doc` and `vfl spec` have a Size column instead of Type**, and no
  Timing column. A port's size is its bits (1 for `std_logic`, the vector width, the sum of a
  record's fields, 32 for `integer`); widths set by generics show their expression with the
  value the generic defaults give.

## [0.14.1] - 2026-11-19

### Changed

- **The generated testbench drives the resets from a `reset_gen` process** of its own; the
  stimulus process waits for them to be released.
- **The generated testbench ends with `std.env.stop`** instead of `std.env.finish`, so the
  simulator stops without quitting.

### Fixed

- **Resets named with an `n` prefix** (`nreset`, `n_rst`, `nrst`) are found and taken as
  active low, by the default `[generate] reset_pattern` and `active_low_pattern`.

## [0.14.0] - 2026-11-18

A generated testbench that is closer to what you would write by hand.

### Added

- **`[generate] testbench_dut`** (`"component"` by default, or `"entity"`) chooses how the
  generated testbench instantiates the DUT.

### Changed

- **The generated testbench (`vfl new tb`, editor "Generate testbench") declares the DUT
  as a component** next to its signals and instantiates it through it. A DUT from a library
  other than `work` gets a `for dut : e use entity lib.e;` configuration.
- **Each port map association is commented with the port's direction** (`-- in`,
  `-- out`, `-- inout`, ...).
- **The stimulus process assigns every data input** its initial value after the reset, so
  you start from the list of the DUT inputs.

## [0.13.2] - 2026-11-17

Fewer false alarms from `sema/integer-overflow`.

### Changed

- **`sema/integer-overflow` looks further than the statements around the count.** A test
  elsewhere that stops the count in time is now enough: it can reload the counter, change
  the state of the `case` around the count, or set the next state of a two-process state
  machine. A test that comes too late, or that stops nothing, is still reported. A
  variable counted in `for` loops of static length is not reported when the loops cannot
  take it past its bound.

## [0.13.1] - 2026-11-17

Security fixes in dependencies.

### Fixed

- The VS Code extension uses minimatch 11 (GHSA-g3hv-75wg-m249, denial of service through
  glob patterns), and `rustix` is 1.1.6 (RUSTSEC-2026-0486).

## [0.13.0] - 2026-11-17

77 new lint rules, and two Notepad++ fixes for double-click selection.

### Added

- **55 rules that other VHDL tools have** (compilers, Sigasi, GHDL, vhdl_ls, RTL linters),
  listed in [docs/lints.md](docs/lints.md): legality checks a compiler would make as you
  type (`sema/read-only-target`, `sema/assignment-kind`, `sema/component-mismatch`,
  `sema/missing-wait`, `sema/missing-body`, `sema/circular-dependency`, ...), clock and
  reset checks (`sema/clock-as-data`, `sema/gated-clock`, `sema/reset-source`,
  `sema/multi-bit-synchronizer`, ...) and style checks (`style/nesting-depth`,
  `style/unneeded-library`, `style/operator-precedence`, `style/prohibited`, ...).
- **22 new rules for bugs other linters miss.** 18 are on in `recommended`; `strict`
  turns on all but `sema/logic-depth` and `project/layering`, which need settings.
  - `vendor/inference`: a reset memory, an asynchronous read of a memory too large for
    LUTs, a multiplication wider than one DSP block, and a reset shift register on AMD
    parts. The family comes from the `family` option or from the project's vendor files
    (`.qsf`, Vivado `.tcl`/`.xpr`, Lattice `.ldf`, Gowin project).
  - `sema/integer-overflow`, `sema/power-of-two-wrap`: counters that pass their range,
    and `clog2`-wide pointers on a depth that may not be a power of two.
  - `sema/dont-care-compare` (fix), `sema/signed-logical-shift` (fix),
    `sema/signed-resize`, `sema/conversion-overflow`, `sema/redundant-conversion` (fix):
    `numeric_std` and `'-'` traps.
  - `sema/latency-mismatch`, `sema/handshake`: a valid and its data delayed by different
    numbers of registers; a valid that depends on ready through logic.
  - `sema/init-reset-mismatch`, `sema/unused-bits`, `sema/broken-sequence`,
    `sema/branch-clone`, `sema/swapped-association`: copy-paste slips and dead bits.
  - `sema/process-restarts`, `sema/unbounded-wait`: testbench processes that loop
    forever, and waits with no timeout.
  - `sema/expensive-operator`: `/`, `mod`, `rem` and `**` on non-constant operands in
    RTL.
  - `sema/logic-depth` (opt-in): an estimate of the levels of logic between registers
    against the clock period. The period comes from `create_clock -period` in the
    project's `.xdc`/`.sdc` files, or from the `clocks` option. A clock with no period is
    not checked. `set_multicycle_path` and `set_false_path` are taken into account.
  - `project/constant-port`, `project/layering` (opt-in, `deny` globs between libraries
    or folders), and `doc/stale-reference` (a header that names another file or unit;
    `@verifies` of a requirement nothing defines).

### Changed

- **Notepad++: Highlight uses is off by default.** Highlighting the uses of the name at the
  caret could still break double-click selection, so Ctrl+C copied nothing. Turn it back on
  with **Plugins > vfl > Highlight uses**. The setting is saved under a new name
  (`highlight_uses_at_caret`), so it is off for everyone after the update.

### Fixed

- **Notepad++: double-click under a hover tip.** Once the mouse was over the hover tip, Scintilla
  no longer saw it move, so the tip stayed on the text and took the clicks meant for it: a
  double-click there selected nothing and Ctrl+C copied the current line. The tip now closes
  as soon as the mouse moves.

## [0.12.0] - 2026-11-16

A configurable pause before lint problems show while typing.

### Added

- **`lint_delay_ms` under `[lsp]`.** How long typing must pause, in milliseconds, before
  the problems of an edit are shown. The language server holds the diagnostics of an edit
  until then (hover, completion and the other requests still answer at once); unset, it
  shows them as soon as the edit is analyzed, as before. Notepad++ uses it instead of its
  fixed 400 ms lint delay, which stays the default.

## [0.11.1] - 2026-11-16

A Notepad++ fix and tidier state machine diagrams.

### Changed

- **State machine diagrams.** Edges that share a condition always merge before its label,
  written once; chains of states linked by straight edges move sideways together, for more
  direct edges.

### Fixed

- **Notepad++: double-click and copy with inline messages.** When a lint refreshed the
  messages shown under the lines, the view jumped by a line, so a double-click in progress
  landed on another word and Ctrl+C copied the wrong text or nothing. The view now keeps
  the same text at the top.

## [0.11.0] - 2026-11-05

A combinational logic diagram per architecture.

### Added

- **Combinational logic diagrams.** `vfl doc` draws the logic in front of each signal of an
  architecture, in the style of the other diagrams: IEC gates (`&`, `≥1`, `=1`, a circle
  for `not`), boxes for operators and functions, and multiplexers for `if`, `case`,
  `when … else` and `with … select` with the choice of each input and the select from
  below, ending in the signal or the flip-flop of a register. Processes are evaluated
  statement by statement, variables replaced by their value; state machine states are left
  to their state diagram. Key `combinational` of `[doc.diagrams]`, and
  `vfl schema combinational`.

## [0.10.0] - 2026-11-05

Bus widths and index ranges worked out through generics, `cargo binstall` support, and
state machine diagrams that write `else`, wrap long conditions and cross less.

### Added

- **Bus widths and index ranges through generics.** `sema/width-mismatch`,
  `sema/comparison-width` and `sema/index-range` work out widths and bounds as expressions
  of generics and loop parameters, so `reg <= din & '0'` with `W`-bit vectors is reported
  (`W` elements against `W + 1`), as is the index `W` of a `W - 1 downto 0` vector,
  whatever `W` is. At an instantiation, each port gets the width of that instance, from the
  generic map or the generics' defaults (`din` has 16 elements with `W => 16`), including
  actuals that depend on the instantiating unit's generics (`W => DATA_W + 1`). Widths also
  come from constants of unconstrained types, memory words, `'length` and `'range`,
  `numeric_std` arithmetic and `resize` / `to_unsigned` / `to_signed`. A new `generics`
  option of `sema/width-mismatch` and `sema/comparison-width` (on by default) compares
  widths that differ by a generic-dependent amount at the generics' default values. See
  [docs/lints.md](docs/lints.md#semawidth-mismatch) and the
  [example](examples/config/lint/06-bus-widths).

- **`cargo binstall --git https://github.com/thewenneur/vhdl-fmt-lint vfl-cli`** installs
  the release binary instead of building it. See [README.md](README.md).

### Changed

- `sema/width-mismatch` is computed on demand with the other code checks rather than
  during analysis, so it costs nothing when it is off.
- **State machine diagrams** (`vfl doc`, `vfl schema fsm`, `vfl spec`): the default branch
  of an `if` reads `else` instead of `not (all the other conditions)`; long conditions wrap
  over several lines instead of being cut with `…` (also in Mermaid and DOT); every
  condition and full state name is written, the diagram growing to make room; edges into
  the same state under the same condition merge and write it once; and the layout keeps,
  of several placements, the one whose edges cross least.

## [0.9.0] - 2026-10-16

Library lists merged file by file with the code, so stale tool files and `vhdl_ls.toml`
no longer break a project; linting of FPGA vendor files; `vfl spec` design
specifications; themes for documentation and diagrams; clearer state machine diagrams;
and formatting that no longer scrolls the editor.

### Added

- **FPGA vendor files are linted and highlighted: Quartus `.qsf` and `.qip`, SDC, Vivado
  `.xdc` and Tcl scripts, Microchip Libero and Lattice Radiant `.pdc` / `.ldc`, Lattice
  Diamond `.lpf` and Gowin `.cst`.** Nine `vendor/*` rules report unbalanced braces, quotes and
  brackets, misspelled commands, options, assignment and property names (with what was
  meant), missing arguments (`create_clock` without `-period`, `set_false_path` without
  `-from`/`-to`), source, IP and script files that do not exist, duplicate assignments,
  one pin assigned to two ports, and ports the top-level entity does not have. `vfl lint`
  checks the vendor files under its paths, and the language server and the Notepad++
  plugin those open in the editor, without analyzing the project again. VS Code gets
  Quartus Settings, SDC / XDC / PDC Constraints, Lattice Preferences and Gowin Constraints
  languages with their grammars, Notepad++ highlights them as Tcl (`.lpf` and `.cst` as C),
  and Zed the Tcl ones with the Tcl grammar. See [docs/lints.md](docs/lints.md#vendor).

- **`[doc.theme]`**: the mode (`auto`, `light` or `dark`), the page and monospace fonts
  and per-theme color overrides of the HTML pages and every SVG diagram of `vfl doc`,
  `vfl schema` and `vfl spec`, which take `--theme` to fix the mode for one run. See
  [docs/configuration.md](docs/configuration.md#doctheme).
- **`project/library-conflict`** (info in `recommended`, warn in `strict`): a file whose
  library sources disagree, with what each one said and why vfl chose as it did.

### Changed

- **Library sources are merged file by file instead of one winning.** Tool files,
  `vhdl_ls.toml` and the code each give their opinion; a file gets the library they agree
  on, and where they disagree, the one leaving the fewest unresolved `library x; use x.`
  references around it. A list written for another directory is re-rooted, and entries
  matching no file are reported by `vfl project`. `[project.libraries]` in `vfl.toml` (and
  `vhdl-ls = "prefer"`) still always win. On UVVM with a renamed library in its
  `vhdl_ls.toml`, semantic errors drop from 3255 to 5. Re-inference after an edit is
  faster. See [docs/design.md](docs/design.md#merging-library-sources).
- **Formatting no longer scrolls the editor**: the language server and the Notepad++ plugin
  replace only the changed lines, so the view, caret and selection stay where they were.

- **The libraries listed in `.qsf`, `.qip` and Vivado `.tcl` files are read with a real Tcl
  reader**, the one the vendor rules use: commands separated by `;`, comments after `;#`,
  commands and file lists over several lines, and braced words taken literally are now
  understood, and `if` bodies are no longer read as if they always ran.

- **`vfl spec` writes a design specification from the code and spec comments.** Each
  entity gets a page in numbered sections: overview, interface (with the timing of each
  port: clock, reset, registered or sampled on which clock, or combinational, followed
  through the instances), clocks and resets with what uses them, behavior, state machines,
  registers with their clock and reset, sub-blocks and requirements. `-- @spec text`,
  `-- @req ID: text` and `-- @verifies ID, ID` comments add to the place they apply to,
  and the index lists every requirement with the tests that verify it. Duplicate IDs and
  unknown verified requirements are reported (`--check` fails on them). Pages are HTML,
  Markdown or AsciiDoc; tags, sections and output are set under `[doc.spec]`. Spec
  comments are left out of `vfl doc`. The editors have the action too: **vfl: Generate
  Specification** in VS Code, **Generate specification** at the end of the Notepad++
  menu, and a `vfl: generate specification` task (`ctrl-alt-v s`) for Zed.
  [docs/spec.md](docs/spec.md) is the guide, [examples/uart/spec](examples/uart/spec/index.md) the example.

- **State machine diagrams are drawn with orthogonal lines, and the transitions into the
  same state merge into one arrow.** All the returns to `IDLE` join one trunk with a single
  arrowhead, as do all the errors into `FAULT`; trunks that many states join run down the
  side of the diagram instead of weaving between the branches. The transitions leaving a
  state share one stem that branches out, each condition sits on its own branch, before
  it merges with others, and lines are lined up so that they run straight. The DOT export
  merges them too (`concentrate`).

### Fixed

- Bugs found by a 12-hour fuzzing campaign (`.github/workflows/fuzz-campaign.yml`):
  `style/process-all` no longer panics on a sensitivity list cut short by a syntax error
  (`process(==x)`); the Verilog formatter keeps `1'1b` as written instead of turning
  `'1` into a literal; a `-- vfl: off` just before an `end` kept as written no longer
  moves at each format; and a Verilog parameter used in a VHDL expression
  (`2 ** WIDTH - 1` in an architecture of a Verilog module) no longer crashes the linter
  and the language server.

## [0.8.0] - 2026-10-16

New design checks (multiple drivers, combinational loops, incomplete and duplicate
case choices, range and width checks, dead code), waivers and baselines, `vfl order` for
compile scripts, more project imports and bundled vendor primitives, inlay hints, call
hierarchy and a design hierarchy view in the editor, VSG-style format defaults, and a
language server that keeps typing responsive on large projects.

### Added

- **Language server: invalid `vfl.toml` diagnostics.** A syntax error, unknown key or
  invalid value in a config file is shown on the file itself, with its range, besides the
  message. The message comes again if the file is fixed and then broken again. An invalid
  nested config no longer silently gives the files under it the default settings: it is
  reported, and they get the config of the valid files above it (or the editor's
  settings).
- **Language server: loading progress.** Editors that support `$/progress` show how many
  files are parsed while the project loads.
- **Language server: file watching without the editor's watcher.** In editors that cannot
  watch files for the server (no dynamic registration of
  `workspace/didChangeWatchedFiles`), the server now looks for new, changed and deleted
  sources and config files itself, every few seconds (more seldom in large projects).
- **`[project]` `max-file-size`** (2 MB by default): the language server analyzes only the
  entities and packages of larger VHDL files, generated netlists say, and does not lint
  them, with an information diagnostic saying so. A 3 MB netlist (16,000 instances) made
  opening its project take 6.4 s and each edit of it about 7 s; now 0.34 s and under
  0.3 s.

- **`vfl order`** prints the files of the project in compile order with their libraries:
  as a list, as JSON, or as a script for GHDL (`ghdl -a --work=lib`), Questa/ModelSim
  (`vlib`, `vmap`, `vcom`, `vlog`) or Vivado (`read_vhdl -library`). `--top unit` keeps only
  what an entity or configuration needs. Files that use each other's units are reported
  and make the command fail.
- **More project imports**: library lists are also read from `.f` file lists (`-makelib`
  and `-work` libraries, nested `-f`/`-F` lists, environment variables; `+incdir+`, `-v`,
  `-y` and other options are skipped), Edalize EDAM files (`*.eda.yml`, `edam.json`),
  hdlmake `Manifest.py` (`library` and `files`, read without running it) and
  Questa/ModelSim `.mpf` projects (`compile_to`).
- **Vendor primitive libraries**: declarations of the commonly used Xilinx `unisim` and
  `xpm`, Intel `altera_mf` and Lattice (`ecp5u`, `machxo2`, `sb_ice40_components_syn`)
  primitives are bundled and analyzed when the design uses one of these libraries and the
  project has no copy of it. Their components and entities resolve (hover, go to
  definition, type checks of the actuals) instead of the library being left unchecked;
  primitives, ports and generics they do not declare are not reported. `[project]`
  `vendor-stubs = false` turns them off.
- **Range checks**: `sema/index-range` (warn in `recommended`, error in `strict`) reports an
  index or slice outside an array's static range, a slice that goes `to` on a `downto`
  vector (or the reverse), a null slice, and a loop parameter that runs past the array;
  bounds may come from constants and, with the `generics` option (on by default), from
  generics' default values. `sema/value-range` (same levels) reports a static integer
  value outside the range of the subtype it is given to (`natural := -1`).
- **Dead code**: `sema/unreachable-code` (warn) reports statements after `return`, an
  unconditional `exit` or `next`, or `wait;`. `sema/constant-condition` (info) reports
  `if`, `elsif` and `when` conditions that are the literal `true` or `false` (boolean
  constants too with the `constants` option; `if` generates are left alone).
  `sema/unused-subprogram` (warn) reports functions and procedures nothing calls; those of
  packages only with the `public` option, against the whole project.
- **`sema/comparison-width`** (warn in `recommended`, error in `strict`): a predefined `=`,
  `/=`, `<`, `<=`, `>` or `>=` between arrays of different static widths, which is always
  false for `=` and compares from the left for the others. `numeric_std` comparisons are
  not reported.
- **Synthesis checks** for the architectures of entities with ports (off in `recommended`):
  `sema/synthesis-delay` (`after`, `wait for`), `sema/synthesis-file-io` (files and
  `std.textio` in processes), `sema/synthesis-loop` (loops bounded by a signal or
  variable), `sema/synthesis-initial-value` (signal initial values, `info` in `strict`)
  and `sema/synthesis-real-port` (ports of type `real`). Code between `synthesis
  translate_off` and `translate_on` comments is skipped.
- **Style rules** (off in `recommended`): `style/identifier-case` (a name written with
  another case than its declaration, with a safe fix), `style/boolean-comparison`
  (`x = true`, with a safe fix), `style/magic-number` (integer literals in statements,
  with an `allow` list), `style/file-header` (the leading comments must match `pattern`),
  `style/one-unit-per-file`, `style/generic-default`, `style/port-order` (clock and reset
  ports first, by name), `style/process-all` (VHDL-2008 combinational processes, with an
  unsafe fix) and `style/shared-variable` (of protected types too with `protected`).
- **`sema/incomplete-case`** (error): a `case` statement or selected assignment whose
  choices leave out values of the selector's subtype (enumerations, integer subtypes with
  static bounds, `std_logic_vector` and other character arrays) and has no `when others`.
  The fix (unsafe, also an editor quick fix) adds the missing `when` alternatives with a
  `null` body, or `when others => null;` when more than 8 are missing.
- **`sema/duplicate-choice`** (error): a choice that names a value an earlier choice
  covers, such as a literal listed twice or overlapping integer ranges.
- **`sema/multiple-drivers`** (warn in `recommended`, error in `strict`): a signal, or an
  overlapping static part of it, driven by more than one process, concurrent assignment
  or instance output. The `resolved` option (`"rtl"` by default, `"always"`, `"never"`)
  says when signals of resolved types such as `std_logic` are reported; tri-state drivers
  (`'Z'`) never are.
- **`sema/combinational-loop`** (warn in `recommended`, error in `strict`): a signal that
  depends on itself through concurrent assignments and combinational processes without a
  register, reported once per loop with its path (`a -> b -> a`).
- **Waivers**: `[[lint.waiver]]` entries in `vfl.toml` silence findings by file glob, rule
  or category, line or line range, and message pattern, without touching the sources, on
  the command line and in editors.
- **Baselines**: `vfl lint --write-baseline FILE` records the current findings;
  `--baseline FILE` (or `lint.baseline` in `vfl.toml`) then reports only new ones, and
  the summary counts the baselined ones. Findings are matched by file, rule, message and
  line text, not line number, so edits elsewhere in a file keep them baselined.
- **`vfl fmt --diff`** prints a unified diff of what formatting would change, and fails
  like `--check` if there is any.
- **JUnit XML and GitLab Code Quality output**: `vfl lint --output-format junit` and
  `--output-format gitlab`.
- **`vfl lint --changed-since REF`** reports only the files changed since a git revision
  (the whole project is still analyzed), and with `--changed-lines` only the findings on
  changed lines.
- **`vfl lint --fix-only RULES`** applies the fixes of some rules or categories only.
- **`vfl rules --explain RULE`** prints a rule's levels and full description.
- **Inlay hints** in the language server: the port, generic or parameter name before each
  positional actual of a port map, generic map or subprogram call, and optionally the
  mode and type of each port map actual. Only the range on screen is worked out, from the
  existing analysis. Each kind can be turned on or off under `[lsp.inlay_hints]` in
  `vfl.toml`, and per user from the editor (`inlayHints` in the initialization options;
  `vfl.inlayHints.*` in VS Code).
- **Go to implementation** (entity to architectures, component to entity, package and
  subprogram to body), **go to type definition** and **go to declaration** (body to what it
  completes) in the language server; **Go to implementation** and **Go to type
  definition** in Notepad++.
- **Linked editing** of a name and its `end` name, and **selection ranges** (VS Code's
  expand selection; **Expand selection** in Notepad++).
- **Call hierarchy** for subprograms (callers and callees) and for the instance tree
  (which architectures instantiate an entity, what an architecture instantiates), and an
  **"N instances" code lens** on entities and components, counted only when shown and
  listing the instances when clicked in VS Code; **Show call hierarchy** in Notepad++.
- **32-bit and ARM64 Notepad++**: releases have `vfl_npp-vX.Y.Z-x86.zip` and `-arm64.zip`
  next to the 64-bit plugin, and a `vfl` binary for Windows on ARM.
- **VHDL snippets** in VS Code (and a copy for Zed's snippets directory): entity and
  architecture, clocked processes with a synchronous, asynchronous or no reset, a
  combinational process, a state machine, a testbench, generate statements, a package with
  its body and a record type.
- **VS Code language status**: the server's version and state with a restart action, and
  the `vfl.toml` in effect for the file in front with an action to open it (or to generate
  one).
- **A JSON schema of `vfl.toml`** ([editors/vscode/schemas/vfl.schema.json](editors/vscode/schemas/vfl.schema.json)),
  which VS Code hands to Even Better TOML for completion, hover and checking. Tests keep it
  in sync with the config keys, their accepted values and defaults, and the lint rules.
- **VS Code downloads the server** of its own version when no `vfl` is found, after asking,
  and checks it against the release's `SHA256SUMS`. `vfl.server.path`, the `PATH` and
  `~/.cargo/bin` still come first.
- **VS Code multi-root workspaces**: one server per workspace folder.
- **Long expressions are broken**: a line still longer than `max_width` once its lists are
  broken up is broken at the operators of its expressions that bind loosest (`else` of
  conditional assignments, then `and`/`or`, relational, shift, `+`/`-`/`&`, `*`/`/`), in
  conditions, assignments and port map actuals. `operator_position` (`"trailing"`,
  `"leading"`, `"preserve"`) places the operator; `break_expressions = false` turns it off.
  Lines that fit are not changed.
- **`[format.declaration_case]`**: the case of identifiers by the kind of their declaration
  (constants and generics in upper case, ports in lower case...), applied to every use of
  the name in the file.
- **`[format.blank_lines]`**: blank lines before and after `begin`, before `end`, before
  processes and between declaration groups, as an exact number or a `{ min, max }` range.

- **Design hierarchy view**: the language server answers a `vfl/hierarchy` request with
  the instantiation tree of the project, from a chosen top or from every entity no other
  entity instantiates (testbenches optionally left out): each instance with its label,
  entity (or component, configuration or Verilog module), library and architecture, where
  the instance and the entity are, generate statements and blocks as groups, and the
  instances that bind to nothing flagged. It is built from the analysis only when asked,
  never while typing, and bounded against recursion. VS Code shows it as a **VHDL
  Hierarchy** view in the Explorer (top picked with a quick pick and kept in
  `vfl.hierarchy.top`; open the entity, set as top or generate a testbench from an
  instance), refreshed after saves and analyses; Notepad++ lists it with **Show design
  hierarchy**. Zed has no tree view for extensions.

### Changed

- **Language server: analysis on its own thread.** The server reads edits, formats
  documents and takes cancellations while it analyzes: formatting another file during the
  re-analysis that follows an edit of UVVM's `types_pkg` takes 14 ms instead of 330 ms, and
  a cancelled request waiting for that analysis is answered at once instead of after it
  (6 ms instead of 330 ms). Requests that need the analysis still wait for the analysis of
  the latest edits.
- The language server converts and sends only the diagnostics of files whose findings
  changed (3 times faster: 0.08 ms instead of 0.25 ms after an edit in UVVM), applies the
  changes of an edit without copying the document twice or indexing its lines once per
  change, and finds a file by its path in a map rather than by a search of the project.
- The language server reads files created or deleted outside the editor together: a
  burst of watched-file events (a `git checkout`, a generator) costs one walk of the
  project at most, and none when the new files are in directories the project already
  has files in (300 new files: 13 ms instead of 300 walks, 370 ms on a 300-file project),
  then one analysis.
- Reading which units a file declares and uses no longer takes time quadratic in the
  number of statements of an architecture: 28 ms instead of 3.7 s for a 3 MB netlist,
  on every load and every edit of it.
- **Format defaults follow VHDL Style Guide (VSG)**, which TerosHDL also uses: `max_width`
  is 120 (was 100, now the same as the `style/line-length` rule), `max_blank_lines` is 1
  (was 2) and `association_list` is `"expand"` (was `"auto"`), so port and generic maps get
  one association per line like port and generic clauses. Code formatted with the old
  defaults only loses its extra blank lines and gets its one-line maps expanded: no line
  is joined. `max_width = 100`, `max_blank_lines = 2` and `association_list = "auto"` bring
  the old layout back.
- **Zed downloads the server of its own version**, not the latest release, and checks the
  archive against the release's `SHA256SUMS` before keeping the binary; Windows on ARM
  gets a binary too. The example tasks run from the worktree root (`$ZED_WORKTREE_ROOT`)
  instead of the current file's directory, and the README says they need `vfl` on the
  `PATH`.
- **Notepad++ format on save skips files larger than 512 KB**, with a note in the status
  bar, since it formats before the file is written and holds up the save;
  `format_on_save_max_kb` in `vfl_npp.ini` sets the limit.
- VS Code: vfl is the default formatter of Verilog and SystemVerilog files too, a workspace
  you do not trust cannot set `vfl.server.path` or `vfl.server.extraEnv`, and the extension
  has an icon and a changelog.
- The formatter's `max_width` and the `style/line-length` rule count display columns:
  Chinese, Japanese and Korean characters take two.
- A line continuing an element of a list (a port map actual broken over lines) is indented
  `continuation_indent` further than the elements.
- LSP position conversion finds the line of an offset without scanning the line's text
  twice.
- The fuzzing dictionary and seeds include non-ASCII text (no-break and ideographic spaces,
  accents, CJK, an emoji outside the BMP) and CRLF line breaks.

### Fixed

- **Language server crash on hover** over a declaration continued on lines indented with
  no-break spaces (or other multi-byte spaces): the re-indentation sliced a line by a
  character count. Adding port associations next to such indentation, or after an edit
  that changes a multi-byte character, no longer panics either.
- **The language server survives a bug in a handler**: a request that panics fails with
  `InternalError` (and the panic is logged to stderr) instead of killing the server; a
  notification or an analysis that panics is skipped the same way.
- **Edits past the end of a CRLF line** are inserted before the `\r\n`, not between `\r`
  and `\n`.
- Name resolution no longer panics on an unbalanced scope (a bug); it degrades instead.
- Verilog: an empty position in an instance's connections (`sub u (a, , c)`) leaves its
  input unconnected, which `verilog/unconnected-input` now reports, and the fix of
  `style/positional-association` names it (`.b()`) instead of leaving an empty position
  among named connections, which did not parse.
- `style/file-name` suggests a name with the file's own extension (`top.vhdl` for a
  `.vhdl` file) instead of always `.vhd`.
- `vfl lint` run in `examples/` no longer mixes the configuration lessons with the UART
  design (15 errors from duplicate entities): each lesson of `examples/config` is a
  project of its own (`root = true`), and `examples/uart` is formatted with the default
  style.

## [0.7.0] - 2026-10-15

Library inference ranks above `vhdl_ls.toml`, every editor action can take a keyboard
shortcut, and projects without a `vfl.toml` pick their lint preset and format style in the
editor.

### Added

- **Keyboard shortcuts for every editor action**: every VS Code command (in **Preferences:
  Open Keyboard Shortcuts**, search `vfl`) and every Notepad++ menu command, settings
  included (**Settings > Shortcut Mapper > Plugin commands**). New Notepad++ commands are
  only added at the end of the menu, so shortcuts survive upgrades. Zed gets example
  `tasks.json` and `keymap.json` for the actions it has no command for.

- **Lint preset and format style from the editor** for projects without a `vfl.toml`:
  `vfl.lint.preset` and `vfl.format.style` in VS Code, **Lint preset without vfl.toml...**
  and **Format style without vfl.toml...** in Notepad++, `lsp.vfl.initialization_options`
  in Zed, and any `vfl.toml` key under `config` in the initialization options of other
  LSP clients. A `vfl.toml` replaces them.
- **Generate project config (vfl.toml)** in VS Code and Notepad++, and as a code action in
  other editors, writes the settings in effect to the project's `vfl.toml`;
  keys at their default value are written as comments.
- **Configuration guide by example** in `examples/config`: one folder per formatter or lint
  topic, each with a `vfl.toml`, a file before and after `vfl fmt` or `vfl lint --fix`, and
  a README. A test keeps the `after` files in sync with vfl.
- **`sema/missing-branch-assignment`**: every signal a process assigns in a branch of an
  `if` or `case` must be assigned in all its branches (and the `if` must have an `else`),
  unless it has a default before the statement. Reported at the branch that leaves it out.
  Combinational processes by default; `{ clocked = true }` checks clocked processes too,
  leaving the reset branch out. Warn in `recommended`, error in `strict`; a latch it explains is reported by it only, not also as `sema/inferred-latch`. Fixes: `q <= q;` in
  clocked processes (safe), a default before the statement in combinational ones (unsafe).
- **`style/case-others`** (strict): a `case` statement without `when others`; the fix adds
  `when others => null;`.

### Changed

- **Library inference ranks above `vhdl_ls.toml`**: a rust_hdl `vhdl_ls.toml` now only
  places the files inference leaves in no library, so a stale one no longer overrides what
  the code says. When inference leaves library conflicts (references to units missing from
  the library meant, units declared twice in a library) and ranking `vhdl_ls.toml` first
  leaves fewer, vfl keeps that instead and `vfl project` says so. The new `[project]`
  `vhdl-ls` key sets this: `"fallback"` (default), `"prefer"` (always the old ranking) or
  `"off"`.

### Fixed

- **`-- vfl: skip` keeps the comment at the end of the skipped statement** as written; the
  formatter used to change the spaces before it.
- **A unit's references are kept in source order**, which the checks that look names up by
  position (`sema/multiple-drivers`, `sema/combinational-loop`) assume. Operators were
  recorded before their operands, so a binary search could miss a name next to one.

## [0.6.0] - 2026-10-15

State machine diagrams follow their branches instead of a circle and stay readable at 50+
states; every diagram of the HTML documentation zooms and pans.

### Added

- **Zoom and pan on every diagram** of the HTML documentation and of the VS Code diagrams
  view: buttons over the diagram (−, Fit, +, 1:1), Ctrl or Cmd + wheel at the pointer, `+`
  `-` `0` while hovering, and drag to pan.
- **The Zed extension is a release download**: `vfl-zed-vX.Y.Z.zip`, its sources, to install
  with **zed: install dev extension** without cloning the repository.

### Changed

- **State machine diagrams are laid out in layers** from the initial state down: a state with
  several successors opens branches that run side by side, loops go back up and merge into
  one line, edges route between states, and labels never overlap. A 58-state machine draws
  at 1152×757 instead of 3195×3207.
- **Notepad++ colors input and output ports differently**: inputs blue, outputs red,
  inout, buffer and linkage stay pink.
- The Zed setup tells users to remove the VHDL and Verilog extensions, which would otherwise
  start a second language server.

## [0.5.0] - 2026-10-15

The formatter aligns every token across its whole block by default, the `;` ending the lines
too, with 4-column indentation; editors beyond VS Code and Notepad++ get a Zed extension and
ready-made setups.

### Added

- **Zed extension** (`editors/zed`): VHDL, Verilog and SystemVerilog highlighting, outline,
  brackets and indentation from Tree-sitter grammars, and the language server, from the
  `PATH` or downloaded from the latest release. Installed as a dev extension for now.
- **Setup for more editors** ([docs/editors.md](docs/editors.md)), with ready-made files in
  `editors/`: Neovim, Vim (vim-lsp, yegappan/lsp, coc.nvim), Emacs (Eglot and lsp-mode),
  Helix, Sublime Text, Kate and JetBrains IDEs (LSP4IJ). The Neovim, Emacs, Vim and Helix
  setups are tested against those editors in CI.

### Changed

- **The formatter aligns every token across its whole block by default**: every `<=` of a
  process at any `if` depth, every `=>` of the port maps of an architecture and of the
  alternatives of a `case`, every `:` of a declarative part, line up even with other lines,
  blank lines or comments in between. A block is a process, an architecture, a block or
  generate body, a subprogram, an entity, a package, a component, a record or protected
  type, or a generic, port or parameter list (in Verilog: a module, an `always` or
  `initial` procedure, a function or task, a generate block, a struct, a port or parameter
  list). The new `[format.align]` key `scope` sets this: `"block"` (the default) or
  `"contiguous"`, the earlier behavior, where only consecutive lines align, up to
  `block_boundary`.
- **The `;` ending aligned lines is aligned too by default**, with the new
  `[format.align]` key `semicolon`. Interface elements, declarations and statements each
  line up their `;` among themselves.
- **`indent` is 4 by default** (was 2). The `compact` style keeps 2, and the `compact` and
  `classic` styles keep aligning consecutive lines only, without the `;`.
- Range and on-type formatting follow the wider alignment: when the edited line has an
  aligned token, its whole block is laid out, and only the lines that change are in the
  edits. To stay fast while typing, format on type does this only for blocks up to 16 KB;
  in a larger one the line aligns with the lines near it, and formatting the file or a
  selection aligns the rest.

To format as 0.4 did:

```toml
[format]
indent = 2

[format.align]
scope = "contiguous"
semicolon = false
```

### Fixed

- A broken-up Verilog call with an empty argument (`f(a,, b)`) no longer puts the empty
  argument on a line of its own, which the next formatting undid.

## [0.4.0] - 2026-10-15

Full Verilog and SystemVerilog support becomes opt-in (`[verilog] mode`), the formatter gains
leading separators and named styles, and editors can fill in the ports an instantiation
leaves out.

### Added

- **Quick fix for `sema/unassociated-port`**: editors offer to associate the ports or
  generics an instantiation leaves out, adding a port map or generic map when there is
  none. A port gets the signal or constant of the same name when one is declared
  (`b => b`), else `open` (or, with the rule's option `undeclared = "name"`, its own
  name for a required port, to be filled in); a second fix associates every port left
  out, not only the required ones. The new associations follow the
  map's layout: on its line, or one per line with the commas before or after and the
  arrows aligned, and a formatted instantiation stays formatted.
- **Leading separators**: `interface_separator = "leading"` and
  `association_separator = "leading"` in `[format]` put the `;` of port and generic
  clauses and the `,` of port maps, generic maps, calls and aggregates at the start of the
  next line (`, data_in => cnt`), hanging left of the elements so that they and their
  alignment still line up. Verilog port lists and connections follow the same keys.
- **Format styles**: `style = "leading-comma"`, `"compact"` or `"classic"` in `[format]`
  picks a set of defaults; keys set explicitly still win.

### Changed

- **Verilog and SystemVerilog files are only read for VHDL name resolution by default**,
  set by the new `[verilog]` `mode`: `"names"` (the default) reads them only so that VHDL
  resolves the modules it instantiates, with nothing reported, formatted or colored in
  the Verilog files; `"off"` ignores them; `"full"` turns on everything 0.3 did, and says once that this
  support is in progress (on standard error, and in a message in VS Code and Notepad++).
  To keep 0.3's behavior, add `mode = "full"` under `[verilog]` in `vfl.toml`.
- The VS Code extension no longer makes itself the default formatter of Verilog and
  SystemVerilog.

### Fixed

- A list written with leading commas no longer formats to a lone `,` on its own line:
  with the default trailing separators, the commas move back to the ends of the lines.
- The formatter no longer glues together tokens that were written apart and would read
  as one token once joined (`s foo` in a malformed external path, `- -a`).
- A file with lone CR line ends no longer fails to format when a Verilog `` `define `` is
  continued by a `\` onto an empty line: lone CRs are read as line ends throughout.

## [0.3.1] - 2026-10-15

Faster and leaner analysis, with no change in what it reports.

### Changed

- **Faster re-analysis after an edit**: 25 to 30% fewer instructions per edit (UVVM and
  neorv32, measured with Callgrind), and a faster project open. Syntax tree walks no longer
  allocate a node for every step, and internal maps hash with FxHash instead of SipHash.
  Lint results are byte-identical to 0.3.0.
- **Less memory in the language server**: 10 to 12% less resident memory once a project
  is open, and a long session no longer grows past what it needs: on UVVM, 40 edits of a
  package most of the project uses now peak at 168 MiB instead of 235 MiB. A
  re-analysis frees the previous results of the units it analyzes again before building
  their new ones, a name's targets are stored inline when there is one, and the tables
  kept per unit no longer keep their growth slack. Edits, hover and completion are as
  fast or faster (see `docs/benchmarks.md`, and `scripts/bench_memory.py` to measure).

## [0.3.0] - 2026-10-14

### Added

- **Verilog and SystemVerilog parsing** (`vfl-verilog-syntax`): a lossless, error-tolerant
  parser for Verilog (IEEE 1364-1995/2001/2005) and synthesizable SystemVerilog (IEEE
  1800-2005 to 2023), with `` `begin_keywords ``. Directives stay in the tree; the
  `` `ifdef `` branch compiled is chosen from the configured `defines` and the macros
  defined in the file and its includes. Classes, covergroups, properties and constraints
  are kept opaque so testbenches still parse. `vfl check` reads `.v`, `.vh`, `.sv` and
  `.svh` files, configured by the new `[verilog]` section. VHDL-only projects run no
  Verilog code.
- **Mixed VHDL and Verilog projects**: the project's Verilog and SystemVerilog modules are
  entities for the VHDL analysis. An instance like `entity work.fifo` has its generic and
  port maps checked against the module's parameters and ports (unknown formals, inputs
  left unassociated, literal vector widths), and a module goes in the
  libraries of the units that instantiate it, like an entity. In the editor, hover shows
  a module's or a port's Verilog declaration, go to definition opens the Verilog file,
  and an edit to a Verilog file updates the VHDL diagnostics; VHDL units are analyzed
  again only when what they see of a module (its ports and parameters) changed. `vfl
  doc` documents each module (parameters, ports, comments, instances) and draws it in
  the hierarchy, block and symbol diagrams. `vfl project` lists the Verilog files with
  their libraries.
- **Verilog and SystemVerilog formatting**: `vfl fmt` formats `.v` and `.sv` files with the
  `[format]` settings that apply to them (indentation, list layouts, line width) and the
  same alignment as VHDL: port and parameter types, names and defaults, declarations,
  assignment operators, named connections and case items. `begin` stays where it is
  written, directives keep their indentation, code in `` `ifdef `` branches that are not
  compiled is kept as written, and `// vfl: off` regions are left alone. Like VHDL, the
  output must parse to the same tokens and comments, and formatting it again changes
  nothing. `vfl fmt - --stdin-filename top.sv` formats standard input as the named file.
- **Verilog in the editor**: the language server reports the syntax errors of Verilog and
  SystemVerilog files, formats them (document, range, on type), lists their modules,
  parameters, ports, declarations, functions, tasks and instances as document symbols,
  folds their blocks, lists and comments, and colors their names by declaration. The VS
  Code extension registers the `verilog` and `systemverilog` languages with a grammar;
  the Notepad++ plugin formats, checks, outlines and colors Verilog buffers.
- **Verilog and SystemVerilog linting**: `vfl lint`, the language server and the
  Notepad++ plugin lint Verilog files, with names resolved across the project's modules,
  packages and included files. New `verilog/*` rules: blocking assignments in clocked
  blocks and non-blocking ones in combinational blocks (with fixes), multiple drivers,
  implicit nets, unconnected inputs, missing `` `default_nettype none `` and `case`
  without `default`. The shared rules apply too: undeclared and duplicate names, unknown
  ports and parameters of instances, unused, unread and undriven signals, ports and
  parameters, sensitivity lists (with fixes), inferred latches, width mismatches in
  assignments and port connections, resets, unreachable and stuck states, positional
  connections (with a fix), process labels, file names, line style and naming
  conventions (new `naming/module`, `naming/parameter` and `naming/task`). Suppression
  comments are written `// vfl-ignore rule`. Tuned on picorv32, verilog-ethernet, ibex,
  cva6, common_cells and sv-tests.
- **Fuzz testing** (`fuzz/`): cargo-fuzz targets for the VHDL and Verilog parsers
  (lossless round trip; Verilog with macros and include cycles), the formatter
  (idempotence, range formatting agreeing with whole-file formatting), the linter and its
  fixes (Verilog's included), incremental re-analysis of mixed VHDL and Verilog projects (equal to a full
  analysis) and the language server under `didChange` edits, and the Verilog formatter.
  CI runs each target briefly.

### Fixed

- **Completion after a non-ASCII character**: the language server panicked when the word
  before the cursor followed a multi-byte character.
- **Range formatting and `-- vfl: on`**: formatting a range indented the `-- vfl: on` line,
  which `vfl fmt` keeps as written, so the two disagreed.
- **Editor requests in a Verilog file**: hover, completion and the other requests made in
  an open Verilog file panicked the language server, which analyzes Verilog files only
  for their modules. They no longer reach the VHDL handlers.
- **Unterminated string at the end of a file**: the type checker panicked when the string
  ended in a multi-byte character.
- **Unterminated Verilog include name**: `` `include "name `` with no closing quote,
  ending in a multi-byte character, panicked the parser.
- **Verilog include cycles**: a file including itself more than once on each level of a
  cycle took exponential time to parse (50 s for 175 bytes). At most 1024 included files
  are now read per file.
- **Range formatting and lone carriage returns**: in a file that breaks lines with a lone
  `\r` (old Mac line endings), formatting a range dropped the blank lines before it. Such
  a file is now formatted whole.
- **Verilog lexer**: a block comment left open in a `` `define `` body and protected text
  with no end are now syntax errors, as an open block comment elsewhere is.

## [0.2.1] - 2026-10-14

### Fixed

- **Git submodules belong to their superproject**: a submodule's `.git` file was taken for a
  repository root, so running `vfl` inside a submodule, or opening it as an editor
  workspace, lost the superproject's other sources and its `vfl.toml`. A submodule is now
  part of the project around it; `root = true` in a `vfl.toml` still makes it a project of
  its own, and linked worktrees stay roots.

## [0.2.0] - 2026-10-13

Documentation and diagrams of the design, code generation, design-level checks, semantic
highlighting, project-wide refactoring, range formatting, and a Notepad++ plugin that never
freezes and matches the language server feature for feature.

### Added

- **Documentation and diagrams** (`vfl doc`, `vfl schema`): HTML, Markdown or AsciiDoc pages
  from the design and its doc comments, with entity symbols, the instantiation tree, the top
  level and every architecture as block diagrams wired by signal, port maps, data flow,
  clock domains and their crossings, reset trees, package dependencies, record and register
  bit fields, state machines and WaveDrom timing diagrams. `vfl schema` draws one diagram as
  SVG, Mermaid or DOT. Settings under `[doc]`; an example in `examples/uart/doc`. In VS Code,
  **vfl: Generate Documentation** and **vfl: Show Diagrams** (a view beside the editor); in
  Notepad++, **Generate documentation** and **Show diagrams**.
- **Code generation** (`vfl new`): entity and component instantiations, component
  declarations and testbench skeletons (clock, reset and stimulus process) from an entity,
  also as editor commands and as a code action on an entity. Settings under `[generate]`.
- **Design checks**: `sema/missing-reset`, `sema/mixed-reset`, `sema/reset-polarity`,
  `sema/open-input`, `sema/inout-port`, `sema/fsm-unreachable-state` and
  `sema/fsm-stuck-state`.
- **Semantic highlighting**: signals, ports (with their mode), variables, constants,
  generics, types, subprograms, entities, components, packages and enumeration literals are
  colored by what the analysis resolved them to, in VS Code and Notepad++.
- **Range formatting and format on type**: `vfl fmt --lines`, Format Selection, and
  formatting of the line just typed (`;` and Enter; `format.on_type`, opt-in in the
  editors).
- **More quick fixes**: removing unused signals, variables and constants and unneeded
  sensitivity entries, indenting with spaces, `numeric_std` for the Synopsys packages, `out`
  for `buffer` ports (VHDL-2008), naming the formals of positional maps, renaming to follow
  a naming convention, adding the `use` clause for an undeclared name, and silencing any
  rule with a `vfl-ignore` comment.
- **Notepad++**: **List problems in project**, quick fixes for a selection, and a test that
  fails when the language server gains a feature the plugin does not have.
- **Documentation**: a [command-line reference](docs/cli.md), and the README, editor READMEs
  and design document brought up to date.

### Changed

- **Rename and find references** treat a package and its body, a subprogram and its body,
  and an entity and the components named after it (with their ports and generics) as one
  thing, work on record elements, and refuse a new name that would clash with another.
- **Notepad++ never freezes**: loading a project, linting, hover, completion, navigation,
  fixes, rename, code generation and documentation run on a background thread, and name
  colors are painted only for the lines on screen.
- Editor requests (highlights, hover, definition, completion, code actions) no longer scan
  the whole project, and formatting no longer waits for an analysis.

## Unreleased

### Added

- **Semantic highlighting**: the language server colors names by what they resolve to
  (signal, port, variable, constant, generic, type, function, procedure, entity, component,
  package, library, enumeration literal, label), with modifiers for a port's or
  parameter's mode, declarations, assignment targets and names from `std` / `ieee`. Whole
  file, range and delta requests are supported; the largest UVVM file (20,000 names) takes
  7 ms. The VS Code extension declares the VHDL-specific token types with standard
  fallbacks, so any theme colors them. The Notepad++ plugin colors signals, ports,
  constants, variables, types and subprograms (**Color names by meaning**, on by default).
- **Range formatting**: format only a selection (`textDocument/rangeFormatting`,
  `vfl fmt --lines FIRST:LAST`, **Format selection** in Notepad++). The selection widens to
  the whole statements it touches and to every line aligned with them, so alignment stays
  consistent, and formatting the same lines again changes nothing.
- **Format on type**: the line of a `;` just typed, or the line above a new line, is
  formatted (`textDocument/onTypeFormatting`). Off by default in the editors
  (`vfl.format.onType` in VS Code, **Format on type** in Notepad++); `on_type = false` under
  `[format]` in `vfl.toml` turns it off for a project. Only the block around the line, between
  blank lines, is laid out, and lines are left alone while the file has syntax errors.
- Formatting requests no longer wait for the project to be analyzed again.

## [0.1.1] - 2026-10-13

A faster language server: editing, opening and hovering in large projects no longer wait for
a full re-analysis. The downloads are the same as in 0.1.0, with `0.1.1` in their names.

### Changed

- **Analysis once per burst of keystrokes**: the language server applies every edit already
  waiting before it analyzes, and skips requests the editor cancelled meanwhile. Before, it
  analyzed after every keystroke, and on large projects requests queued behind those
  analyses (hover took 860 ms after typing a comment in UVVM).
- **Only what an edit can change is refreshed**: library inference runs again only when the
  files, what they declare or reference, or a library list changed; linting gathers
  declarations only for the files it re-lints; only the diagnostics that changed are sent.
  New files and libraries are still detected.
- **Opening or closing an unchanged file does no work**: the first hover in a newly opened
  file no longer waits for a full refresh (70 to 190 ms on UVVM), and closing a file no
  longer walks the project tree. The Notepad++ plugin gets the same fix.

### Added

- `scripts/bench_vhdl_ls.py` benchmarks the language server against rust_hdl's `vhdl_ls`
  (open time, edit-to-diagnostics latency, hover, completion, definition, memory); results
  are in [docs/benchmarks.md](docs/benchmarks.md).
- The release workflow can also be started from the Actions tab (**Release > Run
  workflow** on `main`): it tags the current version and publishes it.

## [0.1.0] - 2026-10-13

First release: a VHDL formatter, linter and language server in pure Rust, with editor
plugins for VS Code and Notepad++.

### Downloads

- `vfl-v0.1.0-<target>.tar.gz` / `.zip`: the `vfl` command-line tool for Linux (x86_64 and
  aarch64, static), macOS (Apple silicon and Intel) and Windows (x86_64).
- `vfl_npp-v0.1.0-x64.zip`: the Notepad++ plugin (64-bit). Unzip it into
  `Notepad++\plugins\`, so the DLL ends up in `plugins\vfl_npp\vfl_npp.dll`.
- `vfl-0.1.0.vsix`: the VS Code extension. Install it with
  `code --install-extension vfl-0.1.0.vsix`; it runs `vfl lsp`, so put `vfl` on the `PATH`
  or set `vfl.server.path`.
- `SHA256SUMS`: checksums of every file above.

### What is in it

- **Parser**: lossless, error-tolerant lexer and parser for VHDL-93, 2008 and 2019.
- **Formatter** (`vfl fmt`): idempotent and token-preserving, every rule configurable,
  including column alignment of ports, generics, assignments, associations, declarations
  and comments; `-- vfl: off` / `on` / `skip` regions.
- **Linter** (`vfl lint`): syntactic and cross-file semantic rules with autofixes, including
  name resolution, overload resolution and type checking, unused objects, width mismatches,
  inferred latches and clock domain crossings, naming and style rules; `recommended` and
  `strict` presets and per-line or per-file suppressions.
- **Zero-config projects**: the root, the sources and their libraries are discovered from
  the code. Library lists are imported from `vhdl_ls.toml`, VUnit `run.py`, FuseSoC
  `.core`, Vivado `.xpr` / Tcl and Quartus `.qsf` / `.qip` files when present, including
  Tcl variables in them.
- **Configuration**: layered `vfl.toml` files with `extends` and `root = true`; every key is
  in [docs/configuration.md](docs/configuration.md) and every rule in
  [docs/lints.md](docs/lints.md).
- **Language server** (`vfl lsp`): incremental re-analysis, diagnostics, formatting, quick
  fixes, hover with types, signature help, completion, go to definition, references,
  rename and symbols.
- **VS Code extension**: syntax highlighting and the language server.
- **Notepad++ plugin**: formatter, linter and the language server's editor features built
  in, no separate `vfl` install needed.
- **Performance**: 1.5 to 2.3 times faster than rust_hdl with 2.8 to 4.1 times less memory
  on neorv32, OSVVM, UVVM and VUnit ([docs/benchmarks.md](docs/benchmarks.md)).
