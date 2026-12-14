# Configuration reference

vfl reads its settings from `vfl.toml` (or `.vfl.toml`). Every key has a default, so the file
is optional, and an empty file is the same as no file. This page lists every key. The lint
rules that `[lint.rules]` configures are described in [lints.md](lints.md).

`vfl config show [path]` prints the effective configuration for a file or directory, with
the config files it was built from.

[editors/vscode/schemas/vfl.schema.json](../editors/vscode/schemas/vfl.schema.json) is a JSON
schema of the file, for completion and checking in editors: the VS Code extension hands it
to Even Better TOML, and any editor with [Taplo](https://taplo.tamasfe.dev) uses it with a
`#:schema` line at the top of `vfl.toml`. Tests check that it lists every key on this page
and every rule. A key added here must be added there too.

To have an AI assistant write or change `vfl.toml`, point it at [ai.md](ai.md).

For a guided tour, [examples/config](../examples/config/README.md) has one folder per
topic, each with a `vfl.toml` and a file before and after `vfl fmt` or `vfl lint --fix`.

- [Config files](#config-files): where they are looked up and how they combine
- [`[project]`](#project): sources, standard and libraries
- [`[format]`](#format): the formatter
- [`[format.verilog]`](#formatverilog): `begin` and `else` in Verilog and SystemVerilog
- [`[format.align]`](#formatalign): column alignment
- [`[lint]`](#lint): presets and per-rule settings
- [`[doc]`](#doc): documentation generation (`vfl doc`)
- [`[doc.diagrams]`](#docdiagrams): the diagrams in the documentation (`vfl schema`)
- [`[doc.theme]`](#doctheme): the colors and fonts of the pages and diagrams
- [`[lsp]`](#lsp): language server features, such as inlay hints
- [In-source comments](#in-source-comments): suppressing findings, switching the formatter off
- [Default configuration](#default-configuration): every key with its default value

## Config files

### Lookup

For a file, vfl walks up from the file's directory and applies every `vfl.toml` (or
`.vfl.toml`) it finds on the way to the filesystem root. If a directory holds both,
`vfl.toml` is used.

The files are merged from the outermost to the nearest, so a nested config only needs the
keys it changes:

```text
repo/
  vfl.toml           # [lint] preset = "strict"
  tb/
    vfl.toml         # [lint.rules] "sema/unused-signal" = "off"
```

Files under `tb/` are linted with the strict preset, without `sema/unused-signal`.

Tables merge key by key. Any other value, arrays included, replaces the value from the
outer file: an inner `exclude = ["a/**"]` replaces an outer `exclude`, it does not add to it.

### Editor settings

An editor can set any `vfl.toml` key of its own: in VS Code, a setting per `[format]` key
(`vfl.format.<key>`), `vfl.lint.preset`, `vfl.verilog.mode`, and `vfl.config` for any other key; in Notepad++,
the **My format settings** window, **My Verilog mode** and the **My settings file** (`vfl_npp.toml`); in Zed and
other LSP clients, `config` in the initialization options (see
[editors.md](editors.md#editor-settings)). They are empty by default. Each key the editor
sets wins over the config files, which give every other key: an editor that sets only
`[lint] preset = "strict"` keeps the project's `[format]` and `[lint.rules]`. A format
style from the editor sets the keys of that style, and the keys the config files set
themselves stay.

The editor settings can also point to a `vfl.toml` of your own, outside any project, that
holds all your overrides: `vfl.configFile` in VS Code, `extends = "..."` in `vfl_npp.toml`
in Notepad++, `"extends"` under `config` in Zed and other LSP clients. Its keys go over the
project's, and the keys the editor sets one by one go over it. It is a full `vfl.toml`,
`extends` of its own included, and it is read again when it changes (an error in it shows
on the file, and the editor goes on without it). The path is absolute or starts with `~/`
for your home folder; VS Code also takes it relative to the workspace folder, Notepad++
relative to its `plugins\Config` folder.

Only the editors read these settings. `vfl fmt`, `vfl lint` and `vfl check` on the command
line, and so CI and git hooks, use the config files alone. The editors' **Generate project
config** command writes the settings in effect to `vfl.toml`, with every key at its default
value as a comment.

### Team work

A team shares one `vfl.toml`, committed at the root of the repository, and makes it the
rule with CI and a git hook. Each member can still lint and format in their own way while
they work, from their editor's settings, without touching the shared file:

1. Commit `vfl.toml` with the team's preset, rules and format keys (**Generate project
   config** writes one to start from).
2. Check it in CI, which reads only `vfl.toml`:

   ```sh
   vfl fmt --check .
   vfl lint .
   ```

3. Check it before each commit too, with
   [`scripts/pre-commit`](../scripts/pre-commit): copy it to `.githooks/pre-commit` in the
   repository, make it executable, and have everyone turn it on once with
   `git config core.hooksPath .githooks` (or copy it to `.git/hooks/pre-commit` for one
   clone). It formats the staged VHDL and Verilog files (those with the usual extensions and
   with the ones `vfl.toml` sets) and stages the result, then runs
   `vfl lint` on the whole repository and refuses the commit on syntax errors or on lint
   findings at the failing level: errors by default, `git config vfl.failOn warn` for
   warnings too, `info` for any finding. A partly staged file is not rewritten;
   its staged content must already be formatted. `git commit --no-verify` skips the hook.

4. While working, each member picks their own settings in the editor: any `vfl.toml` key
   (`vfl.lint.preset`, `vfl.format.<key>` and `vfl.config` in VS Code, **My lint preset**,
   **My format style**, **My format settings** and **My settings file** in Notepad++,
   `config` in the initialization options elsewhere). They change only
   what that member sees, never the shared file. **Format Document** formats in the
   member's style; formatting in the team's style before a commit is `vfl fmt` on the
   command line, or clearing the editor's format style.

### Special top-level keys

| Key | Type | Meaning |
|-----|------|---------|
| `root` | boolean | `root = true` stops the upward search: config files above this one are ignored. |
| `extends` | string | A path to another config file, relative to this file's directory. That file is loaded first and this file is merged on top of it. It may itself use `extends`; a cycle is an error. A `root` key in the extended file is ignored. |

```toml
# hw/vfl.toml
root = true
extends = "../shared/team-vfl.toml"

[format]
indent = 4   # overrides the team file
```

### Which settings apply where

- `[format]` and `[lint]` are resolved per directory: each file gets the settings of the
  configs above it, so a subtree can use its own style or rules.
- `[project]` is read from the configs that apply to the project root (see
  [`[project]`](#project)).

### Errors

A key that does not exist, or a value of the wrong type, is an error that names the key and
lists the valid ones, and the command stops. An unknown rule id in `[lint.rules]`, or an
invalid rule option, is reported as a warning and ignored, so that a config written for a
newer vfl still works.

## `[project]`

What the project is made of: the files analyzed together, so that names resolve across
them.

The project root is found by walking up from the file or directory vfl was started on:

- The outermost directory holding a `vfl.toml` or `.vfl.toml` is the root, so nested configs
  that only override a few settings do not split the project. The walk stops at a config
  with `root = true`, and does not go above the nearest version-control root (`.git`, `.hg`,
  `.jj`): a config in your home directory is still layered underneath, but does not make
  the home directory a project.
- Without a config, the nearest version-control root is the root; failing that, the starting
  directory itself. The language server starts from its first workspace folder.
- A git submodule is not a version-control root of its own: its files belong to the
  superproject, so opening the submodule (or a file in it) finds the superproject's root
  and `vfl.toml`. Put a `vfl.toml` with `root = true` in the submodule to make it a
  separate project. Linked worktrees stay roots of their own.

To keep two VHDL projects in one repository apart, give each its own `vfl.toml` with
`root = true`.

`[project]` is read from the configs that apply to the root. In a nested config, only
`standard` and `max-file-size` have an effect: `vfl fmt` and `vfl check` parse the files
under it with that standard (the semantic analysis of `vfl lint` uses the root's), and the
language server applies its `max-file-size` to the files under it.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `standard` | string | `"2008"` | The VHDL standard to parse: `"93"` (or `"1993"`), `"2008"` (or `"08"`), `"2019"` (or `"19"`). |
| `extensions` | array of strings | `["vhd", "vhdl"]` | File extensions, without the dot, of the files treated as VHDL sources. |
| `exclude` | array of strings | `[]` | Gitignore-style globs, relative to the project root, of files and directories to skip. `.gitignore` files are honoured as well. |
| `libraries` | table | `{}` | Explicit library assignments; see below. |
| `vhdl-ls` | string | `"fallback"` | How rust_hdl's `vhdl_ls.toml` places files in libraries: `"fallback"` (merged file by file with tool files and the code, ranking last on a tie), `"prefer"` (taken as is, like `[project.libraries]`) or `"off"` (not read). See below. |
| `max-file-size` | integer or string | `"2MB"` | The language server's limit for generated files such as netlists: in a VHDL file larger than this, only the entities and packages are analyzed (so other files can still instantiate and use them), and the file is not linted; an information diagnostic at its start says so. Formatting is not affected. A number of bytes, or a string with a `KB` or `MB` unit (1024 bytes, 1024 KB); `0` for no limit. `vfl lint` is not limited. |
| `vendor-stubs` | boolean | `true` | Load vfl's bundled declarations of vendor primitive libraries (`unisim`, `xpm`, `altera_mf`, `lpm`, `altera`, `altera_lnsim`, `ecp5u`, `machxo2`, `sb_ice40_components_syn`) for a library the design uses and the project does not hold. See [Vendor libraries](#vendor-libraries). |

### `[project.libraries]`

Normally not needed: vfl puts each file in a library by itself, from these sources:

1. `[project.libraries]` in `vfl.toml`, which always wins.
2. Library lists of other tools found in the tree, read without running them: VUnit
   `run.py`, FuseSoC `.core`, Edalize EDAM (`*.eda.yml`, `edam.json`), Vivado `.xpr` and Tcl
   `read_vhdl -library` and `read_verilog -library` scripts, Quartus `.qsf` / `.qip`, `.f`
   file lists (`-makelib` and `-work` libraries, nested `-f`/`-F`), hdlmake `Manifest.py`
   (`library` and `files`) and Questa/ModelSim `.mpf` projects (`compile_to`). They place
   Verilog and SystemVerilog files too, and give them include directories and macros (see
   [`[verilog]`](#verilog)). See [design.md](design.md#project-autodiscovery) for what each
   one is read for.
3. rust_hdl's `vhdl_ls.toml` (or `.vhdl_ls.toml`) in the project root, with `$VAR`
   expansion.
4. Inference from the code: a unit referenced as `lib.unit` puts the file that declares it
   in `lib`, and `work.unit` references keep files together.
5. Files nothing places stay in `work`.

Apart from `vfl.toml`, no source is taken whole. Each file takes what its sources agree on;
where they disagree (two tool files, a stale `vhdl_ls.toml`, a list against the code), vfl
picks per file the choice that leaves the fewest unresolved library references, and
reports it as [`project/library-conflict`](lints.md#projectlibrary-conflict). Entries that
match no file, as in a list written for another directory, are read without their leading
directories when that makes them match. A `vhdl_ls.toml` written by hand often lags behind
the code, so on a tie it ranks below the code. The choice is made when the project is
loaded or a library list changes, not on every edit. See
[Merging library sources](design.md#merging-library-sources) for the algorithm. Set
`vhdl-ls = "prefer"` to take `vhdl_ls.toml` as is, like `[project.libraries]`, or
`vhdl-ls = "off"` to ignore it.

`vfl project` shows the library of each file and why it was chosen. Add an entry here only
when that guess is wrong. Each key is a library name and its value a list of globs,
relative to the project root, of the files in it:

```toml
[project.libraries]
osvvm = ["third_party/osvvm/**/*.vhd"]
uvvm_util = ["third_party/uvvm/uvvm_util/src/*.vhd"]
```

In these globs `*` also matches `/`, so `src/*.vhd` matches files in subdirectories too.
A file can be listed in several libraries; it is then analyzed once per library. A file no
entry matches is still placed by the lower-priority sources.

An entry may point outside the project root, as `../shared/**/*.vhd` or an absolute path:
the files it matches are loaded as well, as dependencies. The same holds for the entries of
`vhdl_ls.toml` (after `$VAR` expansion) and of tool files, relative to their own folder.
They are analyzed in their library, but `vfl fmt` and `vfl lint` without file arguments
only touch the files under the root. The language server watches those folders too,
through the editor or by itself.

`vfl project --vhdl-ls` prints the libraries vfl found as a `vhdl_ls.toml`, for use with
rust_hdl.

### Vendor libraries

Designs instantiate FPGA primitives from libraries the project does not hold: they come
with the vendor's tools. Without them, names from such a library are not checked, and
`sema/unknown-library` says so. vfl bundles declarations of the commonly used primitives,
written from the vendors' public documentation, and analyzes them when a file uses the
library (`use unisim.vcomponents.all`, `entity unisim.bufg`) and no file of the project
is in it:

| Library | Package | Primitives |
|---------|---------|------------|
| `unisim` | `vcomponents` | Xilinx 7 series and later: clock buffers (`BUFG`, `BUFGCE`, `BUFGMUX`, `BUFR`, ...), I/O buffers (`IBUF`, `OBUF`, `IOBUF`, `IBUFDS`, `OBUFDS`, ...), flip-flops (`FDRE`, `FDSE`, `FDCE`, `FDPE`), `LUT1`-`LUT6`, `SRL16E`, `SRLC32E`, `CARRY4`, `MUXF7/8`, `ODDR`, `IDDR`, `IDELAYE2`, `ODELAYE2`, `IDELAYCTRL`, `ISERDESE2`, `OSERDESE2`, `MMCME2_BASE/ADV`, `PLLE2_BASE/ADV`, `RAMB18E1`, `RAMB36E1`, `FIFO36E1`, `DSP48E1`, `STARTUPE2`, `DNA_PORT` |
| `xpm` | `vcomponents` | `xpm_cdc_*`, `xpm_fifo_sync`, `xpm_fifo_async`, `xpm_memory_spram/sdpram/tdpram/sprom/dprom` |
| `altera_mf` | `altera_mf_components` | Intel (Altera) megafunctions: RAM (`altsyncram`, `altdpram`, `altshift_taps`), FIFOs (`scfifo`, `dcfifo`, `dcfifo_mixed_widths`), `altpll`, DDR I/O (`altddio_in/out/bidir`), I/O buffers (`altiobuf_in/out/bidir`), LVDS (`altlvds_rx/tx`), arithmetic (`altmult_add`, `altmult_accum`, `altaccumulate`, `altsqrt`), `altera_std_synchronizer(_bundle)`, debug (`altsource_probe`, `sld_virtual_jtag`) |
| `lpm` | `lpm_components` | LPM functions: `lpm_counter`, `lpm_add_sub`, `lpm_compare`, `lpm_mult`, `lpm_divide`, `lpm_mux`, `lpm_decode`, `lpm_shiftreg`, `lpm_ff`, `lpm_constant`, `lpm_abs`, `lpm_clshift`, `lpm_bustri`, `lpm_ram_dq`, `lpm_rom` |
| `altera` | `altera_primitives_components` | I/O buffers (`ALT_INBUF`, `ALT_OUTBUF`, `ALT_IOBUF`, their `_DIFF`/`_TRI` forms), `LCELL`, `GLOBAL`, `CARRY`, `CASCADE`, `OPNDRN`, `TRI`, `DFF`, `DFFE`, `dffeas` |
| `altera_lnsim` | `altera_lnsim_components` | `altera_pll`, `altera_syncram`, `altera_mult_add` |
| `ecp5u`, `machxo2` | `components` | Lattice I/O buffers, flip-flops, `DCCA`, `GSR`, `PUR`, PLLs (`EHXPLLL`, `EHXPLLJ`), oscillators, DDR registers, block RAM (`DP16KD`, `DP8KC`) |
| `sb_ice40_components_syn` | `components` | Lattice iCE40: `SB_IO`, `SB_GB`, `SB_PLL40_CORE`, `SB_RAM40_4K`, oscillators, `SB_LUT4`, `SB_CARRY`, flip-flops |

The components and the entities of the same names then resolve: hover, go to definition and
completion work, and an actual of the wrong type is reported. The declarations hold each
primitive's ports and the generics most often set, not all of them: a primitive, port or
generic they lack is not reported, and port widths are not checked against them. A project
holding a copy of the library (its sources, in that library) uses that instead. Set
`vendor-stubs = false` to go back to leaving these libraries unchecked.

## `[format]`

Settings of `vfl fmt` and of formatting in the language server.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `style` | string | `"default"` | A named set of defaults for the other keys: `"default"`, `"leading-comma"`, `"compact"` or `"classic"`; see [Styles](#styles). Keys set explicitly win over it. |
| `max_width` | integer | `120` | Lines longer than this get their parenthesized lists broken up, one element per line, then their expressions broken at operators (`break_expressions`); see [Long lines](#long-lines). Columns are counted as displayed: Chinese, Japanese and Korean characters take two. |
| `indent` | integer | `4` | Columns per indentation level. Also the tab width with `use_tabs`. |
| `continuation_indent` | integer | `indent` | Columns added for a statement continued on the next line, outside parentheses. |
| `use_tabs` | boolean | `false` | Indent with tabs instead of spaces. Alignment padding is always spaces. |
| `keyword_case` | string | `"lower"` | Case of reserved words: `"lower"`, `"upper"` or `"preserve"`. |
| `identifier_case` | string | `"preserve"` | Case of basic identifiers: `"lower"`, `"upper"` or `"preserve"`. Extended identifiers (`\Foo\`) never change. |
| `end_label` | string | `"preserve"` | Whether `end` repeats the construct's name or label: `"add"` (`end entity counter;`, `end process p_count;`), `"remove"` (`end entity;`) or `"preserve"`. |
| `end_keyword` | string | `"preserve"` | Whether `end` repeats the optional construct keyword (`end entity`, `end architecture`, `end package body`, `end function`, ...): `"add"`, `"remove"` or `"preserve"`. |
| `space_before_label_colon` | boolean | `true` | `p_count : process` rather than `p_count: process`. |
| `space_after_keyword` | boolean | `true` | A space between `(` and the keyword before it: `process (clk)`, `port map (`, `if (`. Applies after `process`, `port`, `generic`, `map`, `parameter`, `array`, `block`, `if`, `elsif`, `while` and `until`. Calls and indexing never get a space: `f(x)`, `v(7 downto 0)`. |
| `max_blank_lines` | integer | `1` | Longer runs of blank lines are shortened to this many. |
| `interface_list` | string | `"expand"` | Layout of `generic (...)` and `port (...)` clauses; see [List layouts](#list-layouts). |
| `association_list` | string | `"expand"` | Layout of `generic map (...)` and `port map (...)`; see [List layouts](#list-layouts). |
| `close_paren` | string | `"own-line"` | Where `)` goes in a list laid out one element per line: `"own-line"` (on its own line, at the indentation of the line that opened the list) or `"attached"` (right after the last element). |
| `interface_separator` | string | `"trailing"` | Where the `;` between the elements of `generic (...)`, `port (...)` and subprogram parameter lists goes when they are on separate lines: `"trailing"` (end of the line) or `"leading"` (start of the next line); see [Separators](#separators). |
| `association_separator` | string | `"trailing"` | Where the `,` between the elements of `generic map (...)`, `port map (...)`, calls, aggregates and enumeration types goes when they are on separate lines: `"trailing"` or `"leading"`; see [Separators](#separators). |
| `case_alternative` | string | `"preserve"` | `"preserve"` keeps a first statement written on the `when ... =>` line there; `"break"` starts every statement of a case alternative on its own line. |
| `break_expressions` | boolean | `true` | A line still longer than `max_width` once its lists are broken up is broken inside its expressions, at the operators that bind loosest; see [Long lines](#long-lines). `false` only breaks lists. |
| `operator_position` | string | `"preserve"` | Where the operator goes when an expression is on several lines: `"trailing"` (end of the line: `a and` then `b`), `"leading"` (start of the next line: `a` then `and b`) or `"preserve"` (line breaks written next to an operator stay on their side; those the formatter adds go after it). |
| `line_ending` | string | `"auto"` | `"auto"` keeps the line endings the file uses (LF for new files), `"lf"` or `"crlf"` converts. |
| `on_type` | boolean | `true` | Lets editors format the line you just finished as you type: the line of a `;`, or the line above a new line. Editors have their own switch as well (`vfl.format.onType` in VS Code, **Format on type** in Notepad++), off by default; `false` here turns it off for everyone working on the project. In a block larger than 16 KB (with `[format.align] scope = "block"`), the line aligns with the lines near it rather than the whole block, to stay fast; formatting the file or a selection aligns the rest. |

`end_label` and `end_keyword` apply to entities, architectures, packages, package bodies,
contexts, configurations, components, subprogram bodies, processes, blocks, `if`, `case`,
loops, generate statements, records, physical types and protected types. A clause holding
a comment is left alone.

### Long lines

A line longer than `max_width` (not counting a comment at its end) is broken, as little
as needed:

1. Its port or generic list or map is laid out one element per line.
2. Its expressions are broken at the operators that bind loosest, all the operators of the
   same kind in a row at once: the `else` of conditional values and the `,` of selected
   ones first, then `and`, `or`, `xor`..., then `=`, `/=`, `<`..., then shifts, then `+`,
   `-`, `&`, then `*`, `/`, `mod`, `rem`. What is in fewer parentheses breaks first: in
   `if (a and b) or c then`, the `or`. An expression breaks only when it runs past
   `max_width` itself, so `assert x = y report "a long message";` does not break at `=`.
3. Calls and aggregates with several elements are laid out one element per line.
4. Last, the single index or argument of a call (`v(i + 1)`).

Each step is taken only while the line is still too long, and the line breaks written in
the file are kept: a line that fits is never changed, and running the formatter again
changes nothing. Continuation lines are indented by `continuation_indent` (or under the
first value of a conditional assignment, with `[format.align] conditional_continuation`);
inside a list, by `indent` plus `continuation_indent` from the line of the `(`. Comments
inside an expression stay where they are. With `max_width = 50`:

```vhdl
  ready <= (valid_a and enable_a) or
    (valid_b and not busy_b);
  y     <= first_value when select_first = 1 else
           second_value;
  u0 : entity work.fifo
    port map (
      write => write_request and
        not fifo_full and
        enable,
      full  => fifo_full
    );
```

With `operator_position = "leading"`, the same lines start with `or` and `and`.

### Verilog and SystemVerilog

The same settings format Verilog and SystemVerilog files, where they have a meaning:

- `max_width`, `indent`, `continuation_indent`, `use_tabs`, `max_blank_lines`,
  `line_ending` and `on_type` apply as for VHDL.
- `interface_list` lays out port lists and `#(...)` parameter lists, `association_list`
  the connections of an instance and its `#(...)` parameter values, and `close_paren`
  places their `)`. `interface_separator` places the `,` of port and `#(...)` parameter
  lists, `association_separator` that of connections, parameter values and calls.
- `space_after_keyword` puts a space between `(` and `if`, `for`, `foreach`, `while`,
  `case`, `repeat` and `wait`.
- `break_expressions` and `operator_position` break a line that is still too long at
  its operators, as for VHDL: the `:` of `?:` first, then `||`, `&&`, `|`, `^`, `&`, the
  comparisons, shifts, `+` and `-`, then `*`, `/`, `%`; then the `,` of a declaration of
  several names and the `or` of an event list. The operators of an index or a range
  (`mem[base + offset]`) break last, when nothing else on the line can. The continuation
  lines of `?:` start under the first value with `[format.align] conditional_continuation`.
- `end_label` adds or removes the name after the end of a named construct in
  SystemVerilog files: `endmodule : counter`, `endfunction : parity`, `end : g_stage`.
  Verilog has no such names, so files read as Verilog are left alone, and so is an `end`
  whose name is declared in another `` `ifdef `` branch. `space_before_label_colon`
  writes `end : name` or `end: name`, and `begin : name` likewise.
- `case_alternative = "break"` starts the statement of every case item on its own line.
- `[format.blank_lines]`: `before_begin` and `after_begin` are for the `begin` of a
  block, `before_end` for `end`, `endcase`, `endmodule` and the like, `before_process`
  for `always` and `initial` blocks and generate constructs, and
  `between_declaration_groups` separates imports, parameters, port declarations, types,
  nets and variables, genvars, and functions and tasks.
- `keyword_case`, `identifier_case` and `[format.declaration_case]` do not apply: Verilog
  is case-sensitive. Nor does `end_keyword`.

`begin` and `else` stay where they are written by default: on the line of the `if` or
`always`, or on a line of their own; [`[format.verilog]`](#formatverilog) moves them. A
statement that is the body of an `if`, a loop or an `always` without `begin` is indented
one level when it starts a line.

Connections by position (`sub u (a, b, c);`, gates), concatenations, assignment patterns
and the sets of `inside` (`{a, b}`, `'{...}`, `x inside {A, B}`) keep their elements on
the lines they are written on, and are broken one element per line only when a line is
longer than `max_width`; the values of an enumeration type go one per line when they do
not fit. When the first value in braces is written on the line of the `{`, the lines after
it start under that value (with `[format.align] conditional_continuation`, else one level
in):

```systemverilog
assign bus = {header,
              payload,
              crc};
```

A line that is still longer than `max_width` is left out of column alignment, so that it
does not push the lines around it out, and so is a line that lining up with the others
would make longer than `max_width`: the others line up without it.

Compiler directives keep the indentation they have. Code in an `` `ifdef `` branch that is
not compiled is formatted too when it reads as whole items, statements, case items,
ports, parameters, connections, arguments, members or values in braces. Otherwise (half a
statement, part of an expression, a branch more than eight `` `ifdef `` deep in code that
is not compiled) it is moved, its lines keeping their indentation relative to one another:
to where the branch compiled instead of it is, or where the code after `` `endif `` tells,
counting the `begin`, `end` and parentheses it leaves open or closes. So are constructs
the formatter keeps as written, such as `specify` blocks. `// vfl: off` and `// vfl: on`
leave the lines between them alone, in branches that are not compiled too. Formatting
some lines only (`vfl fmt --lines`, format selection, format on type) formats a branch
that is not compiled when one of the lines is in it, and on typing only a branch up to
16 KB.

### List layouts

`interface_list` and `association_list` take:

- `"expand"`: always one element per line, with `(` ending the first line.
- `"auto"`: one element per line if the list already spans several lines or does not fit in
  `max_width`; otherwise kept on one line.
- `"preserve"`: keep the line breaks as written; expand only if it does not fit.

With the defaults:

```vhdl
entity counter is
  generic (
    WIDTH     : natural := 8;
    RESET_VAL : natural := 0
  );
  port (
    clk   : in  std_logic;
    count : out unsigned(WIDTH - 1 downto 0)
  );
end;
...
  u0 : entity work.sub
    port map (
      clk     => clk,
      data_in => cnt,
      q       => open
    );
```

With `interface_list = "auto"`, `association_list = "auto"`, `close_paren = "attached"`:

```vhdl
entity counter is
  generic (WIDTH : natural := 8; RESET_VAL : natural := 0);
  port (
    clk   : in  std_logic;
    count : out unsigned(WIDTH - 1 downto 0));
end;
...
  u0 : entity work.sub
    port map (clk => clk, data_in => cnt, q => open);
  u1 : entity work.sub
    port map (
      clk     => clk,
      data_in => cnt,
      q       => q_wide_data_output_of_the_second_instance);
```

`u0` fits on one line and stays there; `u1` was written over several lines (or would not
fit in `max_width`), so it gets one association per line.

### Separators

`interface_separator` and `association_separator` take:

- `"trailing"`: the separator ends the line, as above.
- `"leading"`: the separator starts the next line. In a list whose first element starts
  a line, the separator sits left of the elements so that they line up: with `indent = 2`
  it is under the `(` line's first character, with `indent = 4` two columns further in.

A comment after a separator stays at the end of its line, and the separator moves to the
start of the next element; formatting with `"trailing"` moves it back. A list kept on one
line is not changed: `f(a, b)` stays as it is. With `interface_separator = "leading"` and
`association_separator = "leading"`:

```vhdl
entity counter is
  generic (
    WIDTH     : natural := 8 -- bits
  ; RESET_VAL : natural := 0
  );
  port (
    clk   : in  std_logic
  ; count : out unsigned(WIDTH - 1 downto 0)
  );
end;
...
  u0 : entity work.sub
    port map (
      clk     => clk
    , data_in => cnt
    , q       => open
    );
```

### Styles

`style` picks a set of defaults for the other `[format]` and `[format.align]` keys. Any key
set explicitly, in the same file or in another config file that applies, wins over the
style:

```toml
[format]
style = "leading-comma"
association_list = "auto" # wins over the style's "expand"
```

| Style | Sets |
|-------|------|
| `"default"` | Nothing: every key has the default listed above. |
| `"leading-comma"` | `interface_separator = "leading"`, `association_separator = "leading"`, and `association_list = "expand"` (also the default). |
| `"compact"` | `indent = 2`, `interface_list = "auto"`, `association_list = "auto"`, `close_paren = "attached"`, and every `[format.align]` key off except `trailing_comment`, which aligns consecutive lines only (`scope = "contiguous"`). |
| `"classic"` | `indent = 4`, `keyword_case = "upper"`, `end_label = "add"`, `end_keyword = "add"`, `association_list = "expand"`, `case_alternative = "break"`, and alignment of consecutive lines only, without the `;` (`scope = "contiguous"`, `semicolon = false`). |

## `[format.declaration_case]`

The case of identifiers by the kind of their declaration, for example constants and
generics in upper case and everything else in lower case. Each key takes `"lower"`,
`"upper"` or `"preserve"`; a kind left out follows `identifier_case`.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `entity` | string | unset | Entities. |
| `architecture` | string | unset | Architectures. |
| `package` | string | unset | Packages and package instantiations. |
| `component` | string | unset | Components. |
| `generic` | string | unset | Generics. |
| `port` | string | unset | Ports. |
| `constant` | string | unset | Constants. |
| `signal` | string | unset | Signals. |
| `variable` | string | unset | Variables, shared ones included. |
| `type` | string | unset | Types. |
| `subtype` | string | unset | Subtypes. |
| `enum_literal` | string | unset | The literals of enumeration types: `IDLE` in `type state_t is (IDLE, RUN)`. |
| `function` | string | unset | Functions. |
| `procedure` | string | unset | Procedures. |
| `alias` | string | unset | Aliases. |
| `label` | string | unset | Statement labels: processes, instances, generate statements, blocks. |

The case applies to the declaration and to every use of the name in the same file (VHDL
is case-insensitive, so this changes nothing to the design). A name declared in another
file, a library package for example, follows `identifier_case`; so does a name declared
in the file as two kinds with different cases (a constant `width` and a port `width`).
Extended identifiers (`\Foo\`) never change.

```toml
[format]
identifier_case = "lower"

[format.declaration_case]
generic = "upper"
constant = "upper"
enum_literal = "upper"
```

```vhdl
constant MAX_COUNT : natural := 2 ** WIDTH - 1;
...
if count = MAX_COUNT then
```

## `[format.blank_lines]`

How many blank lines go at some places. Each key takes a number (exactly that many
blank lines) or a range, `{ min = 1 }`, `{ max = 0 }`, `{ min = 1, max = 2 }`. A key left
out keeps the blank lines as written, up to `max_blank_lines`. None is set by default
or by a style.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `before_begin` | number or table | unset | Before the `begin` of an architecture, process, block, subprogram or generate statement. |
| `after_begin` | number or table | unset | After that `begin`. |
| `before_end` | number or table | unset | Before the `end` of a construct: entity, architecture, package, process, subprogram, `if`, `case`, loop, generate, record... |
| `before_process` | number or table | unset | Before a process, block or generate statement, and above the comment lines right above it; not for the first statement after `begin`. |
| `between_declaration_groups` | number or table | unset | Between two declarations of different kinds that follow one another (types and subtypes, constants, signals, variables, files, aliases, attributes, components, subprograms, `use` clauses), above the comment lines right above the second. |

```toml
[format.blank_lines]
after_begin = 0
before_end = 0
before_process = { min = 1 }
between_declaration_groups = 1
```

```vhdl
architecture rtl of counter is
    constant MAX : natural := 9;

    -- the count
    signal count : natural;
begin
    p_count : process (clk)
    begin
        count <= count + 1;
    end process;

    p_out : process (clk)
    ...
```

## `[format.verilog]`

Settings that only Verilog and SystemVerilog files have.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `begin` | string | `"preserve"` | Where the `begin` of the body of an `if`, `else`, loop, `always`, `initial` or case item goes: `"same-line"` (`if (x) begin`), `"own-line"` (on the next line, under the `if`) or `"preserve"` (where it is written). |
| `else` | string | `"preserve"` | Where an `else` that follows `end` goes: `"same-line"` (`end else`), `"own-line"` or `"preserve"`. |

```toml
[format.verilog]
begin = "same-line"
else = "same-line"
```

```systemverilog
always_ff @(posedge clk) begin
    if (rst) begin
        q <= '0;
    end else begin
        q <= d;
    end
end
```

A `begin` or `else` after a comment stays where it is.

## `[format.align]`

Which columns the formatter lines up, and across which lines. Every token is aligned by
default, across the whole block around it (`scope = "block"`).

| Key | Type | Default | Aligns |
|-----|------|---------|--------|
| `port_colon` | boolean | `true` | `:` in port clauses and subprogram parameter lists. |
| `port_mode` | boolean | `true` | The subtype after the mode (`in`, `out`, ...) in port clauses and parameter lists: `clk : in  std_logic;` / `q : out std_logic;`. |
| `generic_colon` | boolean | `true` | `:` in generic clauses. |
| `interface_default` | boolean | `true` | `:=` default values in generic and port clauses. |
| `assignment` | boolean | `true` | `<=` and `:=` of assignment statements. |
| `association` | boolean | `true` | `=>` in port maps, generic maps and aggregates laid out one element per line. |
| `declaration` | boolean | `true` | `:` and `:=` in object declarations and record elements, and `is` in type and subtype declarations. |
| `case_choice` | boolean | `true` | `=>` of case alternatives: all of them with `scope = "block"`, else those whose statement is on the same line. |
| `when_clause` | boolean | `true` | `when` in conditional and selected assignments. |
| `conditional_continuation` | boolean | `true` | Continuation lines of conditional and selected assignments start under the first value instead of one indentation level in. |
| `trailing_comment` | boolean | `true` | Comments at the end of lines. |
| `semicolon` | boolean | `true` | The `;` ending a line that has another aligned token: interface elements, declarations and statements each line up their `;` among themselves. |
| `scope` | string | `"block"` | Which lines align together: `"block"` or `"contiguous"`; see below. |
| `block_boundary` | string | `"blank-line"` | With `scope = "contiguous"`, what ends a run of aligned lines; see below. |

In Verilog and SystemVerilog files, `port_mode`, `port_colon`/`generic_colon` and
`interface_default` line up the types, names and default values of ports and
parameters; `declaration` those of net, variable, port and parameter declarations (each
kind among themselves) and of struct members; `assignment` the `=`, `<=` and compound
operators of consecutive assignments; `association` the `(` of named connections
(`.clk  (clk)`); and `case_choice` the statements after the `:` of case items.
`conditional_continuation` is for the values of `?:` and for the values in braces after
the first (`{a,` then `b}`).

`scope` takes:

- `"block"`: a token lines up with the same token everywhere in the block around it, even
  with other lines, blank lines or comments in between: every `<=` of a process (at any
  `if` depth), every `=>` of the port maps of an architecture, every `:` of a declarative
  part. A block is a process, an architecture, a block or generate body, a subprogram, an
  entity, a package or package body, a component, a record or protected type, and each
  generic, port or parameter list (in Verilog: a module, interface, program or package, an
  `always`/`initial` procedure, a function or task, a generate block, a struct, and each
  port or parameter list). `block_boundary` does not apply.
- `"contiguous"`: only consecutive lines of the same construct line up, until a
  `block_boundary`. This was the default before 0.5.

```vhdl
-- scope = "block" (the default), semicolon = true
process (clk)
begin
    if rising_edge(clk) then
        if rst = '1' then
            counter_value <= (others => '0');
        else
            q             <= a              ; -- out
        end if;
    end if;
end process;

-- scope = "contiguous", semicolon = false
process (clk)
begin
    if rising_edge(clk) then
        if rst = '1' then
            counter_value <= (others => '0');
        else
            q <= a; -- out
        end if;
    end if;
end process;
```

To get the layout of earlier versions back:

```toml
[format]
indent = 2

[format.align]
scope = "contiguous"
semicolon = false
```

`block_boundary` takes:

- `"blank-line"`: a blank line starts a new block.
- `"comment"`: a blank line or a full-line comment starts a new block.
- `"never"`: blank lines and comments do not end a block; any other line without the aligned
  token does. Use this to align a whole port list split into commented groups.

```vhdl
-- conditional_continuation = true, when_clause = true
y <= a when sel = '1' else
     b when sel2 = '1' else
     c;

-- conditional_continuation = false
y <= a when sel = '1' else
  b    when sel2 = '1' else
  c;
```

## `[lint]`

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `preset` | string | `"recommended"` | The starting level of every rule: `"none"` (only `syntax/error`), `"recommended"` (likely bugs) or `"strict"` (everything except `naming/*`, `style/magic-number` and `style/file-header`, which need options). The level of each rule in each preset is in [lints.md](lints.md). |
| `rules` | table | `{}` | Per-rule settings, keyed by rule id; see below. |
| `waiver` | array of tables | `[]` | Findings silenced from the config instead of the sources; see [`[[lint.waiver]]`](#lintwaiver). |
| `baseline` | string | unset | A baseline file, relative to the project root, written by `vfl lint --write-baseline`: `vfl lint` does not report the findings it lists (see [cli.md](cli.md#baselines)). `--baseline` overrides it. |
| `ignore_file_zone` | string | unset | A regular expression. The first file-header comment (a `--` or `//` line before the first line of code) that matches it is where the editor's **Ignore in this file** quick fix writes its `vfl-ignore-file` comment: on a line of its own below it and below the `vfl-ignore-file` comments already right under it, with the same comment prefix. Example: `'(?i)waivers:'`. |

### `[lint.rules]`

Each entry is either a level, or a table with an optional `level` and rule options:

```toml
[lint.rules]
"sema/unused-port" = "off"                     # a level: "off" | "info" | "warn" | "error"
"style/line-length" = { level = "error", max = 100 }
"naming/signal" = { prefix = "s_", case = "snake" }   # options alone turn a rule on at warn
```

- A level replaces the preset's level for that rule.
- A table with options and no `level` keeps the preset's level, or uses `warn` if the preset
  has the rule off. This is how `naming/*` rules are turned on.
- Rules with options: `style/line-length` (`max`), `sema/unassociated-port` (`undeclared`,
  for its quick fix), `sema/missing-branch-assignment` (`clocked`, to check clocked
  processes too), `sema/unbounded-wait` (`timeout` and `message`, for its quick fix),
  `sema/multiple-drivers` (`resolved`: `"rtl"`, `"always"` or `"never"`,
  for signals of resolved types such as `std_logic`), `sema/index-range`,
  `sema/width-mismatch` and `sema/comparison-width` (`generics`, to use generics' default
  values), `sema/constant-condition` (`constants`, to follow boolean
  constants), `sema/unused-subprogram` (`public`, to check the subprograms of packages
  across the project), `style/identifier-case` (`libraries`, to check names from `std` and
  `ieee` too), `style/magic-number` (`allow`, a list of integers), `style/file-header`
  (`pattern`, a regular expression), `style/port-order` (`clocks`, `resets`: regular
  expressions), `style/shared-variable` (`protected`, to report shared variables of
  protected types too) and every `naming/<kind>` rule (`prefix`, `suffix`, `case`,
  `pattern`). See [lints.md](lints.md) for what they do.
- `style/magic-number` and `style/file-header` are off in every preset, like `naming/*`:
  setting their options turns them on.

`info` findings are shown as notes. `vfl lint` exits with a failure status when there are
`error` findings, or from a lower level with `--fail-on warn` or `--fail-on info`.

### `[[lint.waiver]]`

A waiver silences the findings that match every key it sets, like a `-- vfl-ignore`
comment but written outside the sources: for generated or vendor files, or to review
exceptions in one place. Waivers apply on the command line and in editors.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `files` | array of strings | `[]` (every file) | Gitignore-style globs, relative to the project root: `src/legacy/**`, `*_tb.vhd` (a pattern without `/` matches at any depth), `ip/` (a directory and what is under it). |
| `rules` | array of strings | `[]` (every rule) | Rule ids or categories (`naming`, `style/*`). |
| `lines` | array | `[]` (every line) | Lines the finding starts on: numbers (`12`) or inclusive ranges (`"40:52"`), one-based. |
| `message` | string | unset | A regular expression ([Rust `regex` syntax](https://docs.rs/regex/latest/regex/#syntax)) that must match part of the message. |
| `reason` | string | unset | Why the findings are waived. Not used by vfl; for the reader. |

```toml
[[lint.waiver]]
files = ["ip/vendor/**"]
reason = "vendor code, not ours to change"

[[lint.waiver]]
files = ["src/top.vhd"]
rules = ["sema/unused-signal"]
message = "`spare_"
reason = "spare signals kept for the next board revision"

[[lint.waiver]]
files = ["src/legacy_fifo.vhd"]
rules = ["style/line-length"]
lines = ["120:180"]
```

An invalid waiver (a bad glob, regular expression or line range) is reported as a
configuration warning and ignored. Like every array, the `waiver` list of a nested config
replaces the outer one's (see [Lookup](#lookup)); a shared list can come from a file
that the configs [`extends`](#special-top-level-keys).

## `[doc]`

`vfl doc [path]` writes the documentation of the project: an index with the design
hierarchy, the block diagram of the top level and the list of entities and packages, a page per entity (description, block
symbol, generics, ports, who instantiates it, and per architecture its instances, processes,
state machines, signals, constants, types and subprograms) and a page per package. Options
on the command line (`--out`, `--format`, `--title`) override these keys. `[doc]` is read
from the configs that apply to the project root.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `out_dir` | string | `"doc"` | Where `vfl doc` writes, relative to the project root. Existing files there are overwritten, others are kept. |
| `format` | string | `"html"` | `"html"`: self-contained pages with the diagrams inline, light and dark. `"markdown"`: `.md` pages, with the diagrams as `.svg` files next to them (or Mermaid blocks, see `[doc.diagrams]`). `"asciidoc"`: `.adoc` pages for Asciidoctor (or Antora), with the diagrams as `.svg` files next to them. |
| `title` | string | unset | The title of the index page. Unset: the name of the project directory. |
| `comments` | string | `"auto"` | Which comments document a declaration: `"marked"` (only comments starting with `--` and `comment_marker`, as in TerosHDL and Doxygen), `"all"` (every comment), `"auto"` (marked comments in files that have any, all comments in the others) or `"none"`. A Verilog or SystemVerilog file has no marker: every comment above a declaration or ending its line documents it, unless this is `"none"`. |
| `comment_marker` | string | `"!"` | What follows `--` in a marked comment: `"!"` for `--!`. |
| `exclude` | array of strings | `[]` | Gitignore-style globs, relative to the project root, of files whose units are left out of the documentation (their entities still count when resolving instances). |
| `testbenches` | boolean | `true` | Document entities without ports. |
| `signals` | boolean | `true` | List the signals of architectures and packages. |
| `constants` | boolean | `true` | List constants. |
| `types` | boolean | `true` | List types and subtypes. |
| `subprograms` | boolean | `true` | List functions and procedures. |
| `processes` | boolean | `true` | List processes, with their sensitivity list, clock and the signals they drive. |
| `instances` | boolean | `true` | List the instances of each architecture. |
| `fsm` | boolean | `true` | Detect state machines and list their states and transitions. |

A comment documents the declaration, port, generic, process or instance directly below it
(no blank line between), or the one it ends the line of. Comment lines are joined, and a
blank comment line starts a new paragraph. Separator lines (`-----`) and `vfl-ignore` and
`vfl:` directives are skipped.

```vhdl
--! A FIFO with a configurable depth.
--!
--! Writes to a full FIFO are dropped.
entity fifo is
  generic (
    DEPTH : positive := 16  --! Number of words
  );
  port (
    clk : in std_logic;     --! Rising edge clock
    --! Synchronous, active high
    rst : in std_logic;
```

A state machine is a `case` on a signal or variable of an enumeration type (or on an element
of a record, such as `engine.state`) whose alternatives assign literals of that type to it, or
to a next-state object of the same type. Both one-process and two-process machines are found,
whether the process is clocked with a synchronous or an asynchronous reset, combinational
(the next-state logic of a two-process machine) or written with `wait` statements; so are
next-state logic in concurrent conditional (`next <= A when c else B`) and selected
(`with state select`) assignments, and `if state = S` tests outside of a `case`. A
transition's condition is made of the `if` conditions around the assignment. The initial state
is the literal the reset branch assigns, else the declaration's default.

[examples/uart](../examples/uart) is a small design with its generated documentation in
`examples/uart/doc`.

### `[doc.diagrams]`

`vfl schema <kind> [entity]` draws one of these diagrams alone, as SVG (the default), or for
`hierarchy` and `fsm` as Mermaid (`-f mermaid`) or Graphviz DOT (`-f dot`). The kinds are
`symbol`, `hierarchy`, `block`, `port-map` (with `--instance label`), `fsm`, `dataflow`,
`combinational`, `clocks`, `resets`, `dependencies` (no entity) and `wave` (the argument is a WaveJSON file).

A doc comment can hold a timing diagram as a fenced block in the
[WaveDrom](https://wavedrom.com/tutorial.html) WaveJSON syntax, drawn by vfl itself:

````vhdl
--! ```wavedrom
--! { signal: [
--!   { name: "valid", wave: "010.." },
--!   { name: "data",  wave: "x=x..", data: ["byte"] }
--! ] }
--! ```
````

Lanes, groups, spacers, `head` and `foot` text and `config.hscale` are drawn; the wave
characters are `0 1 l h L H u d` (levels), `p n P N` (clocks), `x` (unknown), `z`, `= 2-9`
(data), `.` (repeat) and `|` (gap). Edges, `node` arrows and skins are not drawn.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `symbol` | boolean | `true` | Draw each entity (and each component of a package) as a block: inputs on the left, outputs and bidirectional ports on the right. |
| `hierarchy` | boolean | `true` | Draw the instantiation tree on the index (and the instances of each architecture when `block` is off). A subtree already drawn higher up is not drawn again. |
| `block` | boolean | `true` | Draw each architecture with instances as a block diagram: its instances as blocks, wired to each other and to the ports of the entity by the signals of their port maps. Signals between neighbouring columns are drawn as wires, longer ones as named stubs. Architectures with more than 80 instances are left to the instance table. |
| `top` | boolean | `true` | Draw the top level on the index: the block diagram (or, without instances, the symbol) of each entity at the root of the hierarchy, or for a testbench of the entities it instantiates. |
| `port_map` | boolean | `true` | Draw each instance of an architecture as the block it instantiates, with the actual connected to each port (`open` and defaulted inputs muted) and its generic map. |
| `dataflow` | boolean | `true` | Draw each architecture with processes or concurrent assignments as its processes, assignments and instances, wired by the signals they read and drive, with each process's clock and reset. |
| `combinational` | boolean | `true` | Draw the combinational logic of each architecture: for each signal driven through more than a wire, the gates in front of it, from its inputs on the left to the signal (or the flip-flop of a register) on the right. Gates use the IEC 60617 symbols (`&`, `≥1`, `=1`, a circle for `not`); `if`, `case`, `when … else` and `with … select` become multiplexers with the choice of each input and the select from below. Processes are evaluated statement by statement (variables are replaced by their value); state machine states are left to their state diagram. |
| `clocks` | boolean | `true` | For each architecture with two or more clocks, draw its clock domains (processes and instances grouped by clock, through combinational logic) and the signals crossing them, also listed in a table. |
| `resets` | boolean | `true` | Draw a reset tree on the index for each top-level entity: where each reset port goes, through assignments and port maps, down to the processes, with their kind (synchronous or asynchronous, active high or low). |
| `dependencies` | boolean | `true` | Draw on the index which entities and packages use which packages of the project. |
| `waveforms` | boolean | `true` | Draw the ```` ```wavedrom ```` blocks of doc comments as timing diagrams (else they stay code blocks). |
| `fields` | boolean | `true` | Draw the bit layout of each record type whose field widths are known (from their subtypes, constants and generics), and of each signal with aliases of its slices. |
| `fsm` | boolean | `true` | Draw a state diagram per state machine. The transitions into the same state merge into one arrow. Every condition is written, wrapped over several lines when long (an `else` branch reads `else`); the diagram grows to make room. |
| `port_types` | boolean | `true` | Write the port types next to the pins of a symbol. |
| `generics` | boolean | `true` | Write the generics in a symbol. |
| `markdown` | string | `"svg"` | How Markdown pages draw the hierarchy and state diagrams: `"svg"` files, or `"mermaid"` blocks, which GitHub and GitLab render. Symbols are always SVG. |

### `[doc.theme]`

The colors and fonts of the HTML pages and of every diagram, in `vfl doc` (any format) and
`vfl schema`. By default the pages and the SVG files are light, and dark when the reader's
system is (in VS Code, when the editor theme is). `mode` fixes one of them; `--theme light`
(or `dark`, `auto`) on the command line replaces it for one run.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `mode` | string | `"auto"` | `"auto"`: light, and dark where the reader's system or editor is dark. `"light"` or `"dark"`: always that one, as in a PDF or a printed page. |
| `font` | string | system sans-serif | The CSS font family of the page text, such as `"Inter, sans-serif"`. |
| `mono_font` | string | system monospace | The CSS font family of code and of diagram text. Diagrams are laid out for a monospace font at 12px, so a proportional font overflows its boxes. |

#### `[doc.theme.light]`

Colors that replace the built-in ones of the light theme (and in `[doc.theme.dark]`, of the dark theme); the keys left out
keep theirs. A color is any CSS color: `"#0969da"`, `"rgb(9 105 218)"`, `"teal"`. The same
names color the pages and the diagrams, so a change carries to both.

| Key | Type | Default (light / dark) | Meaning |
|-----|------|------------------------|---------|
| `background` | string | `"#ffffff"` / `"#0d1117"` | The page background, and the diagram parts drawn over it (external blocks, label backgrounds). |
| `foreground` | string | `"#1f2328"` / `"#f0f6fc"` | Text, on the pages and in the diagrams. |
| `muted` | string | `"#59636e"` / `"#9198a1"` | Secondary text: port types, notes, open ports, the footer. |
| `border` | string | `"#d1d9e0"` / `"#3d444d"` | Lines of tables, of the sidebar and under headings. |
| `surface` | string | `"#f6f8fa"` / `"#151b23"` | The sidebar, table headers, and the fill of blocks and states. |
| `code` | string | `"#eff2f5"` / `"#262c36"` | The background of inline code. |
| `accent` | string | `"#0969da"` / `"#4493f8"` | Links, wires between blocks and the outline of the initial state. |
| `highlight` | string | `"#ddf4ff"` / `"#0c2d6b"` | The fill of block titles, port terminals and the initial state. |
| `stroke` | string | `"#424a53"` / `"#9198a1"` | Outlines of blocks, states and pins, and waveform lines. |
| `edge` | string | `"#57606a"` / `"#9198a1"` | Arrows between blocks and states. |
| `dashed` | string | `"#8c959f"` / `"#656c76"` | Dashed outlines of external blocks, and separators. |
| `grid` | string | `"#d0d7de"` / `"#3d444d"` | The time grid of waveforms. |
| `value` | string | `"#0550ae"` / `"#79c0ff"` | The actuals of a port map diagram. |
| `error` | string | `"#cf222e"` / `"#ff7b72"` | Signals crossing clock domains. |
| `wave` | array of strings | 8 pastels | The fills of WaveDrom data: `=` and `2`, then `3` to `9`. Fewer colors repeat in order. |

```toml
[doc.theme]
mode = "light"
font = "'Source Sans 3', sans-serif"
mono_font = "'JetBrains Mono', monospace"

[doc.theme.light]
accent = "#8250df"     # links, wires, initial state
highlight = "#fbefff"  # block titles
```

#### `[doc.theme.dark]`

The keys of `[doc.theme.light]`, for the dark theme. Its defaults are the second ones of the
table above.

### `[doc.spec]`

`vfl spec [path]` writes the design specification: an index of the units and of every
requirement with the tests that verify it, and a page per entity in numbered sections. What
the code says comes first: the generics and ports, with the timing of each port (a clock, a
reset, registered or sampled on a clock, or combinational, followed through the instances
it is connected to), the clocks and resets with the processes and instances that use them,
the clock domain crossings, the processes, the state machines, the registers (the signals
and ports clocked processes drive, with their clock and reset) and the instances. Spec
comments add what it cannot:

```vhdl
--! A UART transmitter.
--!
--! @req TX-1: Idles high, then sends a start bit, the data bits LSB first and a stop bit.
--! @req TX-2: Each bit lasts `CYCLES_PER_BIT` clock cycles.
entity uart_tx is
  port (
    clk   : in  std_logic;
    --! @req TX-3: `ready` is high in the cycle `data` is taken.
    ready : out std_logic;
    txd   : out std_logic  -- @spec Driven from a register, never from logic.
  );
...
  -- @spec Steps through the frame; the parity bit is sent
  -- only when `PARITY` asks for one.
  fsm : process (clk, rst_n) is
```

and in a testbench, on the test that checks them:

```vhdl
  -- @verifies TX-1, TX-2: one frame looped back
  stimulus : process is
```

A tagged comment, with or without the doc marker (`--! @req` and `-- @req` are the same),
starts a spec comment; the comment lines below it continue it, up to a blank comment line,
another tag or code (blank lines inside a ```` ``` ```` fence continue it too). It
applies to the declaration or statement below it, or to the one whose line it ends: the
entity (its overview), a generic or port (the interface tables), a register, a state
machine's signal, type or process, an instance, or else any other declaration or
statement of an architecture (the behavior, under what it applies to). `@req` takes an ID
first (`TX-1`, `TX-1:`), `@verifies` a list of IDs separated by commas or spaces, then
optionally `:` and a note. A ```` ```wavedrom ```` block in a `@spec` comment is drawn as
in the documentation. Spec comments are not doc comments: `vfl doc` leaves them out. A
package gets a page when it has spec comments. Requirements without an ID or given twice,
and tests verifying unknown requirements, are printed as warnings and listed on the index;
`vfl spec --check` fails on them.

The pages use `[doc]` for what they share with the documentation: `comment_marker`,
`exclude`, the diagrams of `[doc.diagrams]` (symbol, clocks, block, fsm, waveforms) and
the Markdown diagram style. [examples/uart/spec](../examples/uart/spec/index.md) is the
specification of the example design, and the [specification guide](spec.md) explains
spec comments and the pages in detail.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `out_dir` | string | `"spec"` | Where `vfl spec` writes, relative to the project root. Existing files there are overwritten, others are kept. |
| `format` | string | unset | `"html"`, `"markdown"` or `"asciidoc"`, as for `doc.format`. Unset: `doc.format`. |
| `title` | string | unset | The title of the index page. Unset: the documentation title followed by "specification". |
| `tag` | string | `"@spec"` | The tag that starts a spec comment. Empty: no spec comments. |
| `requirement_tag` | string | `"@req"` | The tag that starts a requirement: `-- @req ID text`. Empty: no requirements. |
| `verifies_tag` | string | `"@verifies"` | The tag naming the requirements a test checks: `-- @verifies ID, ID`. Empty: none. |
| `sections` | array of strings | all, in this order | The sections of an entity's page, in order: `"overview"`, `"interface"`, `"clocks"`, `"behavior"`, `"fsm"`, `"registers"`, `"instances"` and `"requirements"`. Leave one out to drop it; what a dropped section would show of the spec comments goes to the behavior. |
| `annotated_only` | boolean | `false` | Only entities with spec comments or requirements get a page. |
| `testbenches` | boolean | `false` | Entities without ports get a page too. Their `@verifies` comments count either way. |

## `[generate]`

Code generated from an entity or a Verilog module: `vfl new`, and the commands of the editor
integrations. The text is laid out by the formatter, so `[format]` applies to it too.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `instance_label` | string | `"u_{entity}"` | Label of a generated instantiation. `{entity}` is replaced by the entity name. |
| `testbench_name` | string | `"{entity}_tb"` | Name of a testbench entity, and of its file (with the extension of the entity's file). |
| `testbench_architecture` | string | `"sim"` | Name of a testbench architecture. |
| `testbench_instance` | string | `"dut"` | Label of the design under test in a testbench. |
| `testbench_dut` | `"component"` \| `"entity"` | `"component"` | How a testbench instantiates the design under test: a component declaration and instantiation, or an entity instantiation (`entity work.e`). |
| `clock_period` | string | `"10 ns"` | Period of the clocks a testbench drives, a VHDL time expression. |
| `reset_cycles` | integer | `5` | Clock cycles a testbench holds the resets active before releasing them. |
| `clock_pattern` | string | see below | Regular expression for the input ports driven as clocks, when no architecture of the entity shows it with `rising_edge(clk)`, `falling_edge(clk)` or `clk'event`. |
| `reset_pattern` | string | see below | Regular expression for the input ports driven as resets. |
| `active_low_pattern` | string | see below | Regular expression for the resets that are active low, when no architecture compares them with `'0'` or `'1'`. |
| `placeholder` | string | `""` | Text inserted where a value must be chosen by hand, instead of a guess: the actuals of a generated instance (instead of the formal's name), the generics without default and the stimulus of a testbench (instead of `'0'`, `0`, `(others => '0')`...), the ports a quick fix or an interface refactor associates (instead of `open` or the port's name), the arguments a refactor adds to calls and the default values of the `sema/missing-branch-assignment` fix. Empty: the guess. See below. |
| `package_name` | string | `"{entity}_pkg"` | Name of the package **Move to package** creates for the declarations of an architecture, when the library has no package of the entity yet. `{entity}` is replaced by the entity name. It first fills a package the library already has: the one this name gives, else a package before the architecture in its file, else a package the architecture or its entity uses whose name holds the entity's as a whole part (`top_types`, `pkg_top`), else one so named in the same directory. A shared package such as `common_pkg` is not chosen because it is used. |
| `components_package_name` | string | `"{library}_components"` | Name of the package `vfl new package lib` writes, when no name is given (`lib.name`). `{library}` is replaced by the library name. |

With a `placeholder` that is declared nowhere, the inserted code does not compile, and the
editor shows a `sema/unresolved-name` error at each one, until every value is chosen. It must parse
as an expression (a name such as `TODO` or `FIXME`), since generated code goes through the
formatter. In Verilog an undeclared name in a port connection is an implicit net, which
compiles: use `` `default_nettype none `` (rule `verilog/implicit-net`) to catch it.

```toml
[generate]
placeholder = "TODO"
```

The default patterns take `clk`, `sys_clk`, `clk100` and `clk_i` as clocks (not `clk_en`);
`rst`, `areset`, `rst_n`, `rstn` and `rst_i` as resets; and `rst_n`, `rstn`, `resetn` and
`rst_ni` as active low:

```toml
[generate]
clock_pattern = '(?i)^(.*_)?(clk|clock)\d*(_i|_in|_p)?$'
reset_pattern = '(?i)^(.*_)?n?(a|s)?(rst|reset)\d*(n|_n|_b|_i|_in|_ni|_n_i)?$'
active_low_pattern = '(?i)([^i]n|_b|_ni|_n_i)$|^(.*_)?n_?(a|s)?(rst|reset)'
```

A testbench has an entity without ports, a constant for each generic (with a `TODO` where
the generic has no default), a signal for each port, the design under test, a clock for each
clock input, and a stimulus process that holds the resets, waits, and ends the simulation
(`std.env.stop` from VHDL-2008, which stops the simulator without quitting it; with VHDL-93
the clocks stop and the simulation runs out of events).

The same settings apply to the code generated in Verilog and SystemVerilog (see
[`vfl new`](cli.md#vfl-new)), where `{entity}` is the module name. A Verilog testbench is a
module without ports under `` `timescale 1ns / 1ps ``, with a `localparam` for each
parameter, a `reg` or a `wire` (`logic` in SystemVerilog) for each port, the design under
test, an `always` block for each clock and `initial` blocks for the reset and the stimulus,
which ends with `$stop` (the simulator stops without quitting, as with `std.env.stop`).
`clock_period` is converted to nanoseconds; `testbench_architecture` and `testbench_dut` do
not apply. The clocks of a module are the ports of its `posedge` and
`negedge` events, and the level of a reset is the one its `always` blocks test (`if (!rst_n)`,
`negedge rst_n`); the patterns decide for the modules that show neither.

## `[header]`

The file header that [`vfl header`](cli.md#vfl-header) and the editors' **Insert or update
file header** action write at the top of a file, with the git history of the file, one
commit per line. Git runs only then: never while typing, formatting or linting. The
[file header guide](header.md) has examples of every key and field.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `template` | string | `""` | The header, one `--` comment line per line, with fields (below) and a `{history}` line of its own. Empty: no header, and the command and the action do nothing. |
| `project` | string | `""` | The project name written by `{project}`. Empty: the name of the project root folder. |
| `date_format` | string | `"%Y-%m-%d"` | The `strftime` format of every date: the fields and the history. |
| `history` | string | `"--   {date}  {author}  {subject}"` | One line of `{history}` per commit of the file (renames followed), a `--` comment with `{date}`, `{author}`, `{email}`, `{subject}` (the first line of the commit message) and `{hash}` (abbreviated). |
| `history_order` | `"newest"` \| `"oldest"` | `"newest"` | The latest commit first, or the first commit first. |
| `history_limit` | integer | `0` | The most commits listed, the latest ones; `0`: all. |
| `update_on_save` | boolean | `false` | Insert or update the header each time an editor saves the file (see below). |

The fields of `template`: `{project}` (`project` above, or the name of the project root
folder), `{file}` (the file name), `{path}` (relative to the project root),
`{author}` and `{email}` (the original author: of the first commit of the file, or the git
user when it has none), `{editor}` and `{editor_email}` (the last editor: the author of the last commit, or
the git user when the file has changes since), `{created}` (the date of the first commit, or before it the file's creation date on disk), `{modified}` (the date of the
last commit, or today when the file has changes since), `{date}` (today) and `{year}` (this
year). An unknown `{name}` is written as is. In a Verilog or SystemVerilog file every
leading `--` becomes `//`, so one template serves both languages.

```toml
[header]
template = """
-- ---------------------------------------------------------------------------
-- Project         : {project}
-- File            : {file}
-- Original author : {author} <{email}>
-- Created         : {created}
-- Last edited by  : {editor} <{editor_email}>
-- Modified        : {modified}
-- Copyright (c) {year} Example Corp
-- Description     :
-- Lint waivers    :
-- History         :
{history}
-- ---------------------------------------------------------------------------
"""
project = "Example SoC"
date_format = "%d/%m/%Y"
history = "--   {date}  {hash}  {author} <{email}>  {subject}"

[lint]
ignore_file_zone = '(?i)lint waivers\s*:'
```

A file without a header gets one, with a blank line after it; comments already at the top
that the template does not know stay under it. A file with a header gets it brought up to
date in place, on the lines from the top that are `--` comments:

- the lines with fields and the history are written again;
- the lines without fields (`-- Description :` above) are kept as written, with the text
  after them and the lines under them that the template does not know, such as a
  description on several lines;
- missing lines of the template are added at their place;
- `vfl-ignore-file` comments are kept wherever they are.

Lines are recognized by the text before their first field, spaces aside, so the alignment
of the template can change. In a file git does not know yet, `{author}` and `{email}` keep
the value the header has.

**Waivers zone**: with [`[lint]` `ignore_file_zone`](#lint) matching a line of the template
(`-- Lint waivers:` above), the editor's **Ignore in this file** quick fix writes its
`vfl-ignore-file` comments under it, and updating the header keeps them there.

**On save**: with `update_on_save = true`, VS Code (and any LSP client that sends
`textDocument/willSaveWaitUntil`, such as Neovim) and Notepad++ bring the header up to date
as the file is saved, before formatting on save; git runs then, once per save. Zed does
not ask before saving: run the action with the formatter instead, with
`"code_actions_on_format": { "source.vfl.header": true }` in its settings (formatting on
save is on by default there).

The history lists commits, so the commit being made is not in it yet: run `vfl header`
after committing (`vfl header --check` fails when a header is out of date, for CI), or
let the history stop at the previous commit.

## `[verilog]`

Verilog and SystemVerilog sources. How much vfl does with them is set by `mode`; by
default, only the names VHDL needs:

| `mode` | What vfl does with Verilog and SystemVerilog files |
|--------|------------------------------------------------------|
| `"off"` | Ignores them: they are not read, checked, formatted or linted. |
| `"names"` (default) | Reads them only for the modules VHDL instantiates, so that `entity work.fifo` resolves and its port and generic maps are checked, hover and go to definition work from VHDL, and `vfl doc`, `vfl spec` and `vfl schema` document the modules, interfaces and packages. Nothing in the Verilog files themselves is reported, formatted or colored. |
| `"full"` | Everything below: `vfl check`, `vfl fmt` and `vfl lint` work on them, and the editors format, lint, outline and color them, with hover, completion, signature help, go to definition, find references and rename in them. |

With `mode = "full"`, `vfl check` parses them. In `vfl lint`, `vfl doc`
and the language server, their modules are entities VHDL can instantiate (`entity
work.fifo`, or through a component): the generic and port maps of an entity
instantiation are checked against the module's parameters and ports, and a module goes in the libraries of the units that
instantiate it, as an entity would (`[project.libraries]` patterns apply to Verilog
files too). `vfl fmt` formats them (see [Verilog and SystemVerilog](#verilog-and-systemverilog)
under `[format]`), and `vfl lint` and the language server lint them with the rules of
[lints.md](lints.md#verilog-and-systemverilog), names resolved across the project's
Verilog files and packages. The extension of a file decides how it is parsed: files with
`sv_extensions` as SystemVerilog, files with `extensions` as Verilog. A
`` `begin_keywords `` directive in a file still changes the reserved words for the part
of the file it covers.

Statements, items and expressions may nest 128 levels deep; anything deeper is the syntax
error `nesting too deep`. The branches of an `else if` chain and of a chain of `? :` do not
count as nesting, up to 250 of them around one place.

Compiler directives are not run as a separate pass: `` `ifdef `` / `` `ifndef `` /
`` `elsif `` / `` `else `` pick the branch that is parsed, from the macros defined by
`defines`, by `` `define `` in the file and in the files it includes. Included files are
looked up in the including file's directory, then in `include_dirs`, then among the files
of the project (the file whose path ends with the name written). `vfl check`,
`vfl lint` and the language server expand macro uses (with arguments, defaults,
`` `` `` and `` `" ``) and check the resulting code; what they report in it is reported at
the macro use. `vfl fmt` formats the text as written and does not expand anything. With
the default `mode = "names"`, `vfl lint` and the language server read the modules as they
are written, so that a project of many Verilog files loads fast: a port whose size a macro
gives has no known size there. `vfl order`, `vfl doc`, `vfl spec`, `vfl schema`, `vfl new`
and `vfl project` expand the macros in both modes. A file
that holds a piece of the code of the file that includes it and no module, interface or
package (the statements of a block, the items of a `case`, the names of an `enum`, a list of
ports or connections, the items of a class) is checked as that piece; `vfl fmt` leaves such
a file as it is. An `` `include `` that is not found and a macro nothing defines are
reported by [`verilog/missing-include`](lints.md#verilogmissing-include) and
[`verilog/undefined-macro`](lints.md#verilogundefined-macro).

The tool files found in the tree add their include directories and macros to
`include_dirs` and `defines` for the files they list (a list for a test bench says nothing
of the sources it does not name), so that a project that has them needs neither key:
`+incdir+` and `+define+` (or `-incdir`, `-I`, `-define`, `-D`) in a `.f` list,
`is_include_file` files in a FuseSoC `.core` or an EDAM file, and the `vlogdefine` map and
parameters with a default of an EDAM file, `include_dirs` and `verilog_define` in a Vivado project or Tcl script,
`SEARCH_PATH` and `VERILOG_MACRO` in Quartus settings, `include_dirs` and `defines` of
VUnit's `add_source_files`, `include_dirs` in an hdlmake `Manifest.py`, and the
`+incdir+` and `+define+` of `vlog_options` in a Questa project. The directories of
`include_dirs` are searched first, and a macro of `defines` wins over a tool file's of the
same name; of two tool files that list a file, the first by path gives a macro both
define. `vfl project` lists what the tool files give. `vfl check` and `vfl fmt` look for
the tool files, which takes a walk of the project, only when a file includes another or
reads a macro.

`` `define ``s do not carry from one file to the next, as each file is read on its own. A
project that relies on the compilation order for its macros (a `defines.vh` compiled first)
names those files in `define_files`; [`verilog/undefined-macro`](lints.md#verilogundefined-macro)
names the file of the project that defines the macro, and a `define_files` entry that is not
a file is reported.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `mode` | string | `"names"` | How much of vfl works on Verilog and SystemVerilog files: `"off"`, `"names"` or `"full"` (see above). |
| `extensions` | array of strings | `["v", "vh"]` | File extensions, without the dot, of Verilog sources. |
| `standard` | string | `"1364-2005"` | The Verilog standard of those files: `"1364-1995"`, `"1364-2001"`, `"1364-2005"` (or `"1995"`, `"2001"`, `"2005"`), or a SystemVerilog one to parse `.v` files as SystemVerilog. |
| `sv_extensions` | array of strings | `["sv", "svh"]` | File extensions, without the dot, of SystemVerilog sources. |
| `sv_standard` | string | `"1800-2017"` | The SystemVerilog standard of those files: `"1800-2005"`, `"1800-2009"`, `"1800-2012"`, `"1800-2017"`, `"1800-2023"` (or `"sv2005"` ... `"sv2023"`). |
| `include_dirs` | array of strings | `[]` | Directories, relative to the project root, searched for `` `include `` files, before those of the tool files. |
| `defines` | array of strings | `[]` | Macros defined before every file, as `"NAME"` or `"NAME=value"`, besides those of the tool files. |
| `define_files` | array of strings | `[]` | Files, relative to the project root, whose `` `define ``s are in effect in every file, as if each file included them first. |
| `verilator_pragmas` | boolean | `false` | Whether `// verilator lint_off CODE` ... `// verilator lint_on CODE` silence, between them, the rules that report what the Verilator message does (see [In-source comments](#in-source-comments)). |

## `[lsp]`

Features of the language server (`vfl lsp`) that are a matter of taste. A project can set
them for everyone in `vfl.toml`; an editor can override them for its user (see below).

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `lint_delay_ms` | integer | unset | How long typing must pause, in milliseconds, before the problems of an edit are shown (and, in Notepad++, before the file is linted again). Problems then stop flickering while you type. Unset, the language server shows them as soon as the edit is analyzed and Notepad++ waits 400 ms. Hover, completion and the other requests are never delayed. |

## `[lsp.inlay_hints]`

Inlay hints are names and types the editor shows inline, in another color, without
changing the text. They are only worked out for the lines on screen, from the analysis
the language server already has.

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `ports` | boolean | `true` | The port name before each positional actual of a port map: `port map (clk:  sys_clk, ...)`. |
| `generics` | boolean | `true` | The generic name before each positional actual of a generic map. |
| `parameters` | boolean | `true` | The parameter name before each positional argument of a function or procedure call, `crc(data:  x, poly:  p)`. Calls of single-parameter subprograms of the bundled libraries (`rising_edge(clk)`, `to_integer(x)`) get none. |
| `port_types` | boolean | `false` | The mode and type of the port after each actual of a port map, named or positional: `i => s : in std_logic`. |

No hint is shown where the actual is already the formal's name (`clk` for port `clk`).

An editor can override each key with the language server's initialization options (also
accepted in `workspace/didChangeConfiguration`), whatever `vfl.toml` says:
`{ "inlayHints": { "ports": false, "port_types": true } }`. A key it leaves out keeps the
value of `vfl.toml`. The VS Code extension sends the `vfl.inlayHints.*` settings the user
set this way; VS Code's own `editor.inlayHints.enabled` turns them all off.

## In-source comments

These are not config keys, but they adjust settings for part of a file.

Lint suppression:

| Comment | Effect |
|---------|--------|
| `-- vfl-ignore rule-a, rule-b` at the end of a line | Silences those rules on that line. |
| `-- vfl-ignore rule-a` on a line of its own | Silences them on the next line of code. |
| `-- vfl-ignore-file rule-a` anywhere | Silences them in the whole file. |
| `-- vfl-ignore-start rule-a` on a line of its own | Silences them from that line to the `-- vfl-ignore-end rule-a`, or to the end of the file without one. |
| `-- vfl-ignore-end rule-a` | Ends the region of those rules; without rule ids, ends every open region. |

Without rule ids, every rule is silenced. A category (`naming`, `style`, `sema`, `verilog`)
silences all its rules. Ids may be separated by commas or spaces, and the list may be followed
by a justification after a `:` (`-- vfl-ignore sema/unused-signal : kept for the next board rev`)
or by another `--` comment explaining why. Verilog and SystemVerilog files write the same
comments with `//` (`// vfl-ignore sema/unused-signal // kept for the next board rev`) or
`/* */` (`/* vfl-ignore sema/unused-signal */`).
A region turns off only the rules it names, and regions of different rules may overlap:

```vhdl
-- vfl-ignore-start naming, style/line-length : generated by the register tool
signal REG_CTRL_0 : std_logic_vector(31 downto 0);
-- vfl-ignore-end naming
signal reg_ctrl_1 : std_logic_vector(31 downto 0); -- style/line-length still off here
-- vfl-ignore-end
```
The editor's **Ignore on this line** quick fix adds the rule to the line's `vfl-ignore`
comment, and turns any other comment ending the line into the justification
(`x <= y; -- legacy` becomes `x <= y; -- vfl-ignore rule : legacy`).
The editor's **Ignore in this file** quick fix adds the rule to the `vfl-ignore-file` comment
of the file header (the comments before the first line of code) when it has one, and
otherwise writes its comment on a line of its own just after the header, never above it.
A header with a zone for these comments names it with `[lint] ignore_file_zone`.

With `verilator_pragmas = true` under [`[verilog]`](#verilog), the lines from a
`// verilator lint_off CODE` (or `/* verilator lint_off CODE */`) to the matching
`lint_on CODE`, or to the end of the file without one, are silenced for the rules that
report what the Verilator message does. `// verilator lint_save` keeps what is switched off
at that line and `// verilator lint_restore` brings it back, ending every `lint_off` since.
It is off by default, so that comments written for
another tool hide nothing unasked. A code not listed silences nothing.

| Verilator code | Rules silenced |
|----------------|----------------|
| `WIDTH`, `WIDTHEXPAND`, `WIDTHTRUNC`, `WIDTHCONCAT` | `sema/width-mismatch`, `sema/comparison-width` |
| `CASEINCOMPLETE` | `verilog/case-default` |
| `CASEOVERLAP` | `sema/duplicate-choice` |
| `CASEWITHX` | `sema/dont-care-compare` |
| `CASEX` | `verilog/casex` |
| `CMPCONST`, `UNSIGNED` | `sema/constant-condition` |
| `SELRANGE` | `sema/index-range` |
| `UNOPT`, `UNOPTFLAT` | `sema/combinational-loop` |
| `DEFPARAM` | `verilog/defparam` |
| `STMTDLY`, `ASSIGNDLY` | `sema/synthesis-delay` |
| `INFINITELOOP` | `sema/infinite-loop` |
| `GENUNNAMED` | `style/missing-label` |
| `VARHIDDEN` | `sema/hidden-declaration` |
| `ASCRANGE`, `LITENDIAN` | `style/range-direction` |
| `BLKSEQ` | `verilog/blocking-in-clocked` |
| `COMBDLY` | `verilog/nonblocking-in-combinational` |
| `BLKANDNBLK` | `verilog/mixed-assignments` |
| `MULTIDRIVEN` | `verilog/multiple-drivers` |
| `IMPLICIT` | `verilog/implicit-net` |
| `UNUSEDSIGNAL` | `sema/unused-signal`, `sema/unused-variable`, `sema/unused-port`, `sema/unread-signal` |
| `UNUSEDPARAM` | `sema/unused-generic`, `sema/unused-constant` |
| `UNUSEDGENVAR` | `sema/unused-variable` |
| `UNUSED` | those of `UNUSEDSIGNAL` and `UNUSEDPARAM` |
| `UNDRIVEN` | `sema/undriven-signal` |
| `LATCH` | `sema/inferred-latch` |
| `PINMISSING` | `verilog/unconnected-input` |
| `DECLFILENAME` | `style/file-name` |
| `MODDUP` | `sema/duplicate-unit` |
| `SYNCASYNCNET` | `sema/mixed-reset` |

```vhdl
signal spare : std_logic;  -- vfl-ignore sema/unused-signal : kept for the next board rev
```

To silence findings without editing the sources, see [`[[lint.waiver]]`](#lintwaiver).

Formatter regions:

| Comment | Effect |
|---------|--------|
| `-- vfl: off` ... `-- vfl: on` | The lines between are kept exactly as written. |
| `-- vfl: skip` | The next statement or declaration is kept exactly as written, with the comment ending its last line. |

## Default configuration

`vfl config show` in a directory without config files prints the equivalent of:

```toml
[project]
standard = "2008"
extensions = ["vhd", "vhdl"]
exclude = []

[project.libraries]

[format]
style = "default"
max_width = 120
indent = 4
# continuation_indent = 4   # unset: follows `indent`
use_tabs = false
keyword_case = "lower"
identifier_case = "preserve"
end_label = "preserve"
end_keyword = "preserve"
space_before_label_colon = true
space_after_keyword = true
max_blank_lines = 1
interface_list = "expand"
association_list = "expand"
close_paren = "own-line"
interface_separator = "trailing"
association_separator = "trailing"
case_alternative = "preserve"
break_expressions = true
operator_position = "preserve"
line_ending = "auto"
on_type = true

[format.align]
port_colon = true
port_mode = true
generic_colon = true
interface_default = true
assignment = true
association = true
declaration = true
case_choice = true
when_clause = true
conditional_continuation = true
trailing_comment = true
semicolon = true
scope = "block"
block_boundary = "blank-line"

[format.declaration_case]

[format.blank_lines]

[format.verilog]
begin = "preserve"
else = "preserve"

[lint]
preset = "recommended"

[lint.rules]

[doc]
out_dir = "doc"
format = "html"
# title = "..."   # unset: the project directory's name
comments = "auto"
comment_marker = "!"
exclude = []
testbenches = true
signals = true
constants = true
types = true
subprograms = true
processes = true
instances = true
fsm = true

[doc.diagrams]
symbol = true
hierarchy = true
block = true
top = true
port_map = true
dataflow = true
combinational = true
clocks = true
resets = true
dependencies = true
waveforms = true
fields = true
fsm = true
port_types = true
generics = true
markdown = "svg"

[doc.theme]
mode = "auto"
# font, mono_font = "..."   # unset: the system's sans-serif and monospace

[doc.theme.light]
# background, foreground, muted, border, surface, code, accent, highlight,
# stroke, edge, dashed, grid, value, error = "..."; wave = [...]: see above

[doc.theme.dark]
# the same keys as [doc.theme.light]

[generate]
instance_label = "u_{entity}"
testbench_name = "{entity}_tb"
testbench_architecture = "sim"
testbench_instance = "dut"
testbench_dut = "component"
clock_period = "10 ns"
reset_cycles = 5
placeholder = ""
package_name = "{entity}_pkg"
components_package_name = "{library}_components"
# clock_pattern, reset_pattern, active_low_pattern: see above

[header]
template = ""
project = ""
date_format = "%Y-%m-%d"
history = "--   {date}  {author}  {subject}"
history_order = "newest"
history_limit = 0
update_on_save = false

[verilog]
mode = "names"
extensions = ["v", "vh"]
standard = "1364-2005"
sv_extensions = ["sv", "svh"]
sv_standard = "1800-2017"
include_dirs = []
defines = []
define_files = []
verilator_pragmas = false

[lsp.inlay_hints]
ports = true
generics = true
parameters = true
port_types = false
```

Editor settings (the path to `vfl`, tracing, and your own `vfl.toml` keys over the config
file) belong to the editor integration, not to `vfl.toml`; see the [VS Code extension](../editors/vscode/README.md) and the
[Notepad++ plugin](../editors/notepadpp/README.md).
