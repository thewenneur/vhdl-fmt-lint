# Lint rules

`vfl lint` and the language server report findings from the rules below, in VHDL, Verilog
and SystemVerilog files. `vfl rules` prints
the same list with each rule's level in each preset. Rules are configured in the `[lint]`
table of `vfl.toml`; see [configuration.md](configuration.md#lint).

- [Levels, presets and fixes](#levels-presets-and-fixes)
- [Summary](#summary)
- [`syntax/*`](#syntax): parse errors
- [`sema/*`](#sema): semantic checks across the whole project
- [`project/*`](#project): the library sources of the project
- [`verilog/*`](#verilog): checks of Verilog and SystemVerilog only
- [`style/*`](#style): checks on the text and syntax of one file
- [`doc/*`](#doc): comments that no longer match the code
- [`vendor/*`](#vendor): checks of FPGA vendor files (Quartus `.qsf`/`.qip`, `.sdc`, Vivado `.xdc`, `.tcl`)
- [`naming/*`](#naming): naming conventions
- [Verilog and SystemVerilog](#verilog-and-systemverilog): which rules apply to them, and how

## Levels, presets and fixes

Every rule has a level: `off`, `info` (shown as a note), `warn` or `error`. `vfl lint` exits
with a failure status when there is an `error` finding, or a finding from a lower level
with `--fail-on warn` or `--fail-on info`.

The preset gives every rule its starting level:

- `none`: only `syntax/error`.
- `recommended` (the default): the rules that point at likely bugs.
- `strict`: every rule except `naming/*`, `style/magic-number`, `style/file-header`,
  `sema/logic-depth` and `project/layering`, which are off until configured.

```toml
[lint]
preset = "strict"

[lint.rules]
"sema/unused-port" = "off"                      # change a level
"style/line-length" = { max = 100 }             # set options
"naming/signal" = { level = "error", prefix = "s_" }
```

Some rules can fix what they report. A fix is either safe (it cannot change behavior) or
unsafe (it can, so it is worth a look). `vfl lint --fix` applies the safe fixes and lints
again; `vfl lint --fix --unsafe-fixes` applies both. In an editor, each fix is offered as a
quick fix, and the `source.fixAll.vfl` code action applies the safe ones.

Editors offer more quick fixes than `--fix` applies: renaming a declaration everywhere to
follow its [naming convention](#naming), adding the `use` clause for an
[undeclared name](#semaunresolved-name) that a package declares, associating the
[ports an instantiation leaves out](#semaunassociated-port), and, for every rule,
silencing it on the line or in the file with a `-- vfl-ignore` comment.

A finding can be silenced in the source with `-- vfl-ignore rule-id` at the end of its line
(or on the line above), for a region from `-- vfl-ignore-start rule-id` to
`-- vfl-ignore-end rule-id`, or for a whole file with `-- vfl-ignore-file rule-id`; see
[In-source comments](configuration.md#in-source-comments). Verilog files write the same
comments with `//`: `// vfl-ignore rule-id`.

## Summary

| Rule | recommended | strict | Fix |
|------|-------------|--------|-----|
| [`syntax/error`](#syntaxerror) | error | error | |
| [`sema/unresolved-name`](#semaunresolved-name) | error | error | |
| [`sema/unresolved-unit`](#semaunresolved-unit) | error | error | |
| [`sema/unknown-library`](#semaunknown-library) | info | info | |
| [`project/library-conflict`](#projectlibrary-conflict) | info | warn | |
| [`project/constant-port`](#projectconstant-port) | off | info |  |
| [`project/layering`](#projectlayering) | off | off |  |
| [`project/encrypted-file`](#projectencrypted-file) | info | info |  |
| [`sema/duplicate-declaration`](#semaduplicate-declaration) | error | error | |
| [`sema/duplicate-unit`](#semaduplicate-unit) | warn | warn | |
| [`sema/unassociated-port`](#semaunassociated-port) | error | error | |
| [`sema/type-mismatch`](#sematype-mismatch) | error | error | |
| [`sema/no-matching-overload`](#semano-matching-overload) | error | error | |
| [`sema/unused-signal`](#semaunused-signal) | warn | warn | unsafe |
| [`sema/unused-variable`](#semaunused-variable) | warn | warn | unsafe |
| [`sema/unused-constant`](#semaunused-constant) | warn | warn | unsafe |
| [`sema/unused-port`](#semaunused-port) | off | warn | |
| [`sema/unused-generic`](#semaunused-generic) | off | warn | |
| [`sema/unused-use`](#semaunused-use) | off | warn | unsafe |
| [`sema/unread-signal`](#semaunread-signal) | warn | warn | unsafe |
| [`sema/undriven-signal`](#semaundriven-signal) | warn | warn | |
| [`sema/sensitivity-list`](#semasensitivity-list) | warn | warn | unsafe |
| [`sema/unneeded-sensitivity`](#semaunneeded-sensitivity) | off | warn | unsafe |
| [`sema/width-mismatch`](#semawidth-mismatch) | warn | error | |
| [`sema/inferred-latch`](#semainferred-latch) | warn | error | |
| [`sema/missing-branch-assignment`](#semamissing-branch-assignment) | warn | error | safe, unsafe |
| [`sema/clock-domain-crossing`](#semaclock-domain-crossing) | info | warn | |
| [`sema/open-input`](#semaopen-input) | warn | error | |
| [`sema/inout-port`](#semainout-port) | info | warn | unsafe |
| [`sema/missing-reset`](#semamissing-reset) | info | warn | |
| [`sema/mixed-reset`](#semamixed-reset) | warn | warn | |
| [`sema/reset-polarity`](#semareset-polarity) | warn | error | |
| [`sema/fsm-unreachable-state`](#semafsm-unreachable-state) | warn | warn | |
| [`sema/fsm-stuck-state`](#semafsm-stuck-state) | info | warn | |
| [`sema/fsm-missing-state`](#semafsm-missing-state) | warn | warn | safe, unsafe |
| [`sema/incomplete-case`](#semaincomplete-case) | error | error | unsafe |
| [`sema/duplicate-choice`](#semaduplicate-choice) | error | error | safe |
| [`sema/multiple-drivers`](#semamultiple-drivers) | warn | error | |
| [`sema/combinational-loop`](#semacombinational-loop) | warn | error | |
| [`sema/index-range`](#semaindex-range) | warn | error | |
| [`sema/value-range`](#semavalue-range) | warn | error | |
| [`sema/unreachable-code`](#semaunreachable-code) | warn | warn | unsafe |
| [`sema/constant-condition`](#semaconstant-condition) | info | warn | |
| [`sema/unused-subprogram`](#semaunused-subprogram) | warn | warn | unsafe |
| [`sema/comparison-width`](#semacomparison-width) | warn | error | |
| [`sema/synthesis-delay`](#semasynthesis-delay) | off | warn | unsafe |
| [`sema/synthesis-file-io`](#semasynthesis-file-io) | off | warn | |
| [`sema/synthesis-loop`](#semasynthesis-loop) | off | warn | |
| [`sema/synthesis-initial-value`](#semasynthesis-initial-value) | off | info | unsafe |
| [`sema/synthesis-real-port`](#semasynthesis-real-port) | off | warn | |
| [`sema/integer-overflow`](#semainteger-overflow) | warn | error |  |
| [`sema/dont-care-compare`](#semadont-care-compare) | warn | error | unsafe |
| [`sema/latency-mismatch`](#semalatency-mismatch) | info | warn |  |
| [`sema/handshake`](#semahandshake) | warn | warn |  |
| [`sema/power-of-two-wrap`](#semapower-of-two-wrap) | info | warn |  |
| [`sema/init-reset-mismatch`](#semainit-reset-mismatch) | warn | warn | unsafe |
| [`sema/broken-sequence`](#semabroken-sequence) | warn | warn | unsafe |
| [`sema/unreachable-branch`](#semaunreachable-branch) | error | error | unsafe |
| [`sema/branch-clone`](#semabranch-clone) | info | warn |  |
| [`sema/signed-resize`](#semasigned-resize) | warn | warn |  |
| [`sema/signed-logical-shift`](#semasigned-logical-shift) | warn | error | unsafe |
| [`sema/conversion-overflow`](#semaconversion-overflow) | warn | error |  |
| [`sema/unused-bits`](#semaunused-bits) | info | warn |  |
| [`sema/process-restarts`](#semaprocess-restarts) | warn | warn | unsafe |
| [`sema/unbounded-wait`](#semaunbounded-wait) | info | info | unsafe |
| [`sema/redundant-conversion`](#semaredundant-conversion) | info | warn | safe, unsafe |
| [`sema/logic-depth`](#semalogic-depth) | off | off |  |
| [`sema/swapped-association`](#semaswapped-association) | off | info | unsafe |
| [`sema/expensive-operator`](#semaexpensive-operator) | info | warn |  |
| [`sema/ambiguous-call`](#semaambiguous-call) | error | error |  |
| [`sema/assignment-kind`](#semaassignment-kind) | error | error | safe |
| [`sema/association`](#semaassociation) | error | error |  |
| [`sema/attribute-specification`](#semaattribute-specification) | error | error |  |
| [`sema/circular-dependency`](#semacircular-dependency) | error | error |  |
| [`sema/clock-as-data`](#semaclock-as-data) | warn | warn |  |
| [`sema/component-mismatch`](#semacomponent-mismatch) | error | error |  |
| [`sema/configuration`](#semaconfiguration) | error | error |  |
| [`sema/conformance`](#semaconformance) | error | error |  |
| [`sema/conflicting-use`](#semaconflicting-use) | error | error |  |
| [`sema/constraint`](#semaconstraint) | error | error |  |
| [`sema/type-use`](#sematype-use) | error | error |  |
| [`sema/interface-object`](#semainterface-object) | error | error |  |
| [`sema/declared-before`](#semadeclared-before) | error | error |  |
| [`sema/default-association`](#semadefault-association) | off | info |  |
| [`sema/end-name`](#semaend-name) | error | error |  |
| [`sema/no-value`](#semano-value) | error | error |  |
| [`sema/alias`](#semaalias) | error | error |  |
| [`sema/static-name`](#semastatic-name) | error | error |  |
| [`sema/gated-clock`](#semagated-clock) | warn | warn |  |
| [`sema/hidden-declaration`](#semahidden-declaration) | info | warn |  |
| [`sema/impure-function`](#semaimpure-function) | error | error | safe |
| [`sema/infinite-loop`](#semainfinite-loop) | warn | error |  |
| [`sema/internal-tristate`](#semainternal-tristate) | warn | warn |  |
| [`sema/metavalue-assignment`](#semametavalue-assignment) | off | info |  |
| [`sema/misplaced-statement`](#semamisplaced-statement) | error | error |  |
| [`sema/missing-body`](#semamissing-body) | error | error |  |
| [`sema/missing-wait`](#semamissing-wait) | error | error | unsafe |
| [`sema/mixed-clock-edges`](#semamixed-clock-edges) | warn | warn |  |
| [`sema/mode-view`](#semamode-view) | error | error |  |
| [`sema/multi-bit-synchronizer`](#semamulti-bit-synchronizer) | warn | warn |  |
| [`sema/others-position`](#semaothers-position) | error | error |  |
| [`sema/port-bounds`](#semaport-bounds) | warn | warn |  |
| [`sema/postponed-delta`](#semapostponed-delta) | error | error |  |
| [`sema/read-only-target`](#semaread-only-target) | error | error |  |
| [`sema/reset-source`](#semareset-source) | warn | error |  |
| [`sema/return-value`](#semareturn-value) | error | error |  |
| [`sema/sensitivity-list-form`](#semasensitivity-list-form) | warn | warn | safe |
| [`sema/standard-feature`](#semastandard-feature) | error | error |  |
| [`sema/state-type`](#semastate-type) | off | info | unsafe |
| [`sema/static-condition`](#semastatic-condition) | info | warn |  |
| [`sema/superfluous-reset`](#semasuperfluous-reset) | info | warn | unsafe |
| [`sema/unconstrained-integer`](#semaunconstrained-integer) | info | warn |  |
| [`sema/unneeded-others`](#semaunneeded-others) | off | off | unsafe |
| [`sema/unregistered-output`](#semaunregistered-output) | off | info |  |
| [`sema/unsafe-fsm`](#semaunsafe-fsm) | off | info |  |
| [`sema/wait-in-sensitized-process`](#semawait-in-sensitized-process) | error | error |  |
| [`verilog/blocking-in-clocked`](#verilogblocking-in-clocked) | warn | warn | unsafe |
| [`verilog/nonblocking-in-combinational`](#verilognonblocking-in-combinational) | warn | warn | unsafe |
| [`verilog/mixed-assignments`](#verilogmixed-assignments) | warn | warn | |
| [`verilog/multiple-drivers`](#verilogmultiple-drivers) | warn | error | |
| [`verilog/implicit-net`](#verilogimplicit-net) | warn | error | |
| [`verilog/unknown-module`](#verilogunknown-module) | info | warn | |
| [`verilog/unused-type`](#verilogunused-type) | off | warn | unsafe |
| [`verilog/unconnected-input`](#verilogunconnected-input) | off | warn | |
| [`verilog/default-nettype`](#verilogdefault-nettype) | off | warn | unsafe |
| [`verilog/missing-include`](#verilogmissing-include) | warn | error | |
| [`verilog/undefined-macro`](#verilogundefined-macro) | warn | error | |
| [`verilog/unchecked-names`](#verilogunchecked-names) | info | warn | |
| [`verilog/case-default`](#verilogcase-default) | off | warn | |
| [`verilog/casex`](#verilogcasex) | off | warn | unsafe |
| [`verilog/defparam`](#verilogdefparam) | off | warn |  |
| [`verilog/empty-statement`](#verilogempty-statement) | off | warn | safe |
| [`style/no-buffer-ports`](#styleno-buffer-ports) | warn | warn | unsafe |
| [`style/no-std-logic-arith`](#styleno-std-logic-arith) | warn | warn | unsafe |
| [`style/line-length`](#styleline-length) | off | warn | |
| [`style/trailing-whitespace`](#styletrailing-whitespace) | off | warn | safe |
| [`style/tabs`](#styletabs) | off | warn | safe |
| [`style/case-others`](#stylecase-others) | warn | warn | safe |
| [`style/process-label`](#styleprocess-label) | off | warn | safe |
| [`style/positional-association`](#stylepositional-association) | off | warn | safe |
| [`style/clock-edge`](#styleclock-edge) | off | warn | unsafe |
| [`style/file-name`](#stylefile-name) | off | warn | |
| [`style/identifier-case`](#styleidentifier-case) | off | warn | safe |
| [`style/boolean-comparison`](#styleboolean-comparison) | off | warn | safe |
| [`style/magic-number`](#stylemagic-number) | off | off | |
| [`style/file-header`](#stylefile-header) | off | off | |
| [`style/one-unit-per-file`](#styleone-unit-per-file) | off | warn | |
| [`style/generic-default`](#stylegeneric-default) | off | info | |
| [`style/port-order`](#styleport-order) | off | info | |
| [`style/process-all`](#styleprocess-all) | off | info | unsafe |
| [`style/shared-variable`](#styleshared-variable) | off | warn | |
| [`style/association-order`](#styleassociation-order) | off | info | safe |
| [`style/deprecated-package`](#styledeprecated-package) | warn | warn | safe |
| [`style/literal-form`](#styleliteral-form) | warn | error | safe, unsafe |
| [`style/missing-label`](#stylemissing-label) | off | info | safe |
| [`style/multiple-declarations`](#stylemultiple-declarations) | off | info | safe |
| [`style/nested-comment`](#stylenested-comment) | warn | warn |  |
| [`style/nesting-depth`](#stylenesting-depth) | off | warn |  |
| [`style/operator-precedence`](#styleoperator-precedence) | info | warn | safe |
| [`style/prohibited`](#styleprohibited) | off | off |  |
| [`style/range-direction`](#stylerange-direction) | off | info | unsafe |
| [`style/reserved-word`](#stylereserved-word) | info | warn |  |
| [`style/secondary-unit-file`](#stylesecondary-unit-file) | off | info |  |
| [`style/unknown-pragma`](#styleunknown-pragma) | warn | warn | unsafe |
| [`style/unneeded-library`](#styleunneeded-library) | warn | warn | safe |
| [`doc/stale-reference`](#docstale-reference) | info | warn | safe |
| [`vendor/syntax`](#vendorsyntax) | error | error | |
| [`vendor/unknown-command`](#vendorunknown-command) | warn | warn | unsafe |
| [`vendor/unknown-option`](#vendorunknown-option) | warn | error | unsafe |
| [`vendor/misspelled-name`](#vendormisspelled-name) | warn | error | unsafe |
| [`vendor/missing-argument`](#vendormissing-argument) | error | error | |
| [`vendor/missing-file`](#vendormissing-file) | error | error | |
| [`vendor/duplicate-assignment`](#vendorduplicate-assignment) | warn | warn | safe |
| [`vendor/pin-conflict`](#vendorpin-conflict) | error | error | |
| [`vendor/unknown-port`](#vendorunknown-port) | info | warn | |
| [`vendor/inference`](#vendorinference) | warn | warn |  |
| [`naming/<kind>`](#naming) | off | off | |

## `syntax`

### `syntax/error`

The file does not parse: a token is missing or unexpected, or a construct is not allowed by
the configured `project.standard` (for example a VHDL-2008 feature in a VHDL-93 project).
Syntax errors take priority: while a file has one, it is the only kind of problem reported
for that file, since the other rules would read a tree the parser had to patch up and
report problems that are not there. Fix the syntax and the other rules come back. Other
files are still analyzed with what the parser recovered. This rule is on in every preset,
`none` included, but can still be turned off, and then the other rules report as usual.

## `sema`

These rules use the semantic model of the whole project: every file is parsed, put in its
library, and names are resolved across files. `vfl lint path` analyzes the project around
`path` but reports only the files under `path`.

The analysis is conservative: what it cannot know (a name from a library outside the
project, a generic type, an attribute it does not model) is treated as valid, so that valid
code gets no false errors.

### `sema/unresolved-name`

A name is not declared or not visible where it is used. This covers simple names, selected
names (`pkg.item`), a port or generic named in a map that the entity does not have, and
`exit` / `next` with a loop label that does not exist.

```vhdl
x <= undeclared;          -- `undeclared` is not declared
```

When a region `use`s something from a library outside the project (see
[`sema/unknown-library`](#semaunknown-library)), names that are not found there are not
reported, since they may come from that library.

In an editor, a quick fix adds the `use` clause of each package that declares the name, in
the project or in the bundled libraries (with its `library` clause when needed).

### `sema/unresolved-unit`

A design unit does not exist: an entity in `entity work.e`, a package in `use lib.pkg.all`,
an architecture in `entity work.e(arch)`, or the entity an architecture is `of`.

```vhdl
u3 : entity work.nothere;  -- no unit `nothere` in library `work`
```

If the unit exists but in another library, check that library's assignment with
`vfl project`.

### `sema/unknown-library`

A `library` clause names a library that no file of the project is in, so nothing from it is
checked. This is an `info` note: it often means a third-party library (OSVVM, UVVM, vendor
primitives) is outside the project root or excluded. `std`, `ieee` and `work` are always
known, and so are the vendor primitive libraries vfl bundles declarations of (`unisim`,
`xpm`, Intel's, Lattice's) once a file uses them, unless `[project]` `vendor-stubs` is
off ([configuration.md](configuration.md#vendor-libraries)).

### `sema/duplicate-declaration`

Two declarations in the same declarative region have the same name, such as two signals of
an architecture or two ports of an entity. Overloaded subprograms and enumeration literals,
and a type completing an incomplete type declaration, may share a name.

```vhdl
signal s, s : std_logic;   -- `s` is already declared in this region
```

### `sema/duplicate-unit`

Two files declare a design unit with the same name in the same library. Only one can be
used, so the other is probably a stale copy. The finding names the other location. If both
are needed, put them in different libraries with `[project.libraries]`.

### `sema/unassociated-port`

An instantiation leaves out a port of mode `in` or a generic that has no default value.
Both must be associated (ports of other modes can be left out).

```vhdl
-- entity sub has `generic (N : natural)` without a default
u2 : entity work.sub port map (a => r, y => o2);  -- generic `N` of entity `sub` must be associated
```

In an editor, a quick fix associates the ports (or generics) that must be. A second quick
fix associates every port left out, outputs and ports with a default value included. A
port gets the object of the same name when one is declared where the instantiation is
(`b => b`: a signal, port, constant, generic, variable or alias), else `open`. With the
option `undeclared = "name"`, a port that must be associated gets its own name instead,
reported as undeclared until it is replaced; the others still get `open`.
With [`[generate] placeholder`](configuration.md#generate) set, every port without an object
of its name gets that text instead, whatever this option says.

| Option | Type | Default |
|--------|------|---------|
| `undeclared` | `"open"` or `"name"` | `"open"` |

```toml
[lint.rules]
"sema/unassociated-port" = { undeclared = "name" }
```

An instantiation without a port map or generic map gets one. The new associations follow the layout of the map:
on its line when it fits on one, else one per line with the commas where the map has them
(or where `association_separator` puts them) and the arrows aligned when they are. An
instantiation that was formatted is formatted again with them. `vfl lint --fix` leaves
these alone, as the names need checking.

### `sema/type-mismatch`

An expression does not have the type its context needs, for example the value of an
assignment, an initial value or an actual in a port map.

```vhdl
signal n : integer;
...
n <= '1';   -- expected `integer`, found the character literal '1'
```

### `sema/no-matching-overload`

A subprogram call or an operator has candidates, but none accepts the arguments.

```vhdl
v <= std_logic_vector(unsigned(v) + true);  -- no `+` operator for `UNRESOLVED_UNSIGNED` and `boolean`
```

`sema/type-mismatch` and `sema/no-matching-overload` come from overload resolution as the
LRM describes it, and are only reported when every candidate is ruled out for a definite
reason.

### `sema/unused-signal`

A signal is never referenced.

### `sema/unused-variable`

A variable is never referenced.

### `sema/unused-constant`

A constant declared in an architecture, process, subprogram or block is never referenced.

For these three rules, declarations directly in an entity or a package are not reported,
because other units can use them; neither are the members of protected types.

Fix (unsafe): removes the name from its declaration, or the whole declaration and its line
when it declares only that name. It is unsafe because the initial value is no longer
evaluated, which matters when it calls an impure function.

### `sema/unused-port`

A port is not referenced by its entity or by any architecture of it. Entities without an
architecture in the project are skipped. Off in `recommended`, because ports are often kept
for interface compatibility.

### `sema/unused-generic`

A generic is not referenced by its entity or by any architecture of it. Entities without an
architecture in the project are skipped. Off in `recommended`.

### `sema/unused-use`

Nothing a use clause makes visible is used by the unit, or by the secondary units
(architectures, package body) that inherit the clause. Clauses of context declarations are
not checked. A `use lib.all` is used by the instance of a component declared in the unit when
`lib` holds an entity of that name, which the instance binds to by default (a vendor library
known from its stubs, such as `altera_mf`, is taken to hold it).

```vhdl
use ieee.math_real.all;   -- nothing from `ieee.math_real.all` is used
```

Fix (unsafe): removes the item, or the whole clause and its line when it is the only item.
It is unsafe because an unused clause can still change which declaration a name would hide
or reach.

### `sema/unread-signal`

A signal is assigned but never read. Either the logic driving it is dead, or a read is
missing.

In VHDL, the fix removes the signal, every assignment to it, and puts `open` where it is the actual
of an output port. It is offered only when every write is one of those: a signal that is
also written as part of an aggregate target or of an actual keeps no fix.

### `sema/undriven-signal`

A signal is read but never assigned, so it keeps its initial value; or an output port (mode
`out` or `buffer`) is never assigned by any architecture of its entity.

```vhdl
signal r : std_logic;
...
u2 : entity work.sub generic map (N => 1) port map (a => r, y => o2);  -- `r` is read but never assigned
```

A signal assigned through a port map (`y => s`) counts as assigned.

### `sema/sensitivity-list`

A process with a sensitivity list reads a signal the list does not name, so simulation and
synthesis disagree.

- A combinational process needs every signal it reads.
- A clocked process, written as a single `if` whose branch tests a clock edge, needs the
  signals read in the conditions up to and including the edge test, and in the branches
  before it (an asynchronous reset). Signals read under the clock edge are sampled on it
  and need not be listed.

```vhdl
comb : process (sel)
begin
  if sel = '1' then
    y <= din(0);          -- the process reads `din` but its sensitivity list does not name it
  end if;
end process;
```

Processes with `process (all)` are not checked, and neither are clocked processes of another
shape. Fix (unsafe): appends the missing signals to the list.

### `sema/unneeded-sensitivity`

A sensitivity list names a signal the process never reads. Harmless for synthesis, but it
wakes the process in simulation for nothing. Off in `recommended`.

Fix (unsafe): removes the signal from the list. There is no fix when it is the only signal,
since a process without a sensitivity list and without a `wait` never stops.

### `sema/width-mismatch`

An assignment, an initial value, or a port or generic association gives a vector a value
with a different number of elements. Synthesis tools usually reject this, and simulation
fails at run time.

Widths are linear expressions of generics and of loop and generate parameters, so a
mismatch is found whatever their values are: `std_logic_vector(W - 1 downto 0)` has `W`
elements, one fewer than `std_logic_vector(W downto 0)`. Constants are followed to their
value, or to their initial value when it depends on generics.

```vhdl
signal narrow : std_logic_vector(3 downto 0) := "101";  -- `narrow` has 4 elements but the value has 3
dout <= din(3 downto 0);    -- `dout` has 8 elements but the value has 4
reg <= din & '0';           -- `reg` has `W` elements but the value has `W + 1`
u <= resize(u16, 4);        -- `u` has 8 elements but the value has 4
```

Widths are known for objects declared with an index constraint (`(7 downto 0)`, `(W - 1
downto 0)`, `(din'range)`), or a constrained subtype or array type; constants of an
unconstrained type (`constant C : std_logic_vector := x"00"`); slices; words of memories
(`mem(i)`, when the array type gives the element's width); string and bit-string literals
(`"101"`, `x"0F"`, `8x"FF"`); concatenations (`&`); `'length`, `'high`, `'low`, `'left`
and `'right` of objects; type conversions; the logical operators and, for `numeric_std`,
`+` and `-` (the wider operand), `*` (the sum of the widths), `/`, `mod` and `rem`;
`resize`, `to_unsigned`, `to_signed`, `to_slv` and the like (their size argument), and
`shift_left`, `shift_right`, `rotate_left`, `rotate_right` and the `to_01` / `to_x01`
family (the width of their argument).

At an instantiation, the generics of the instantiated entity or component are replaced by
the actuals of its generic map, or by their default values, so each port has the width of
that instance:

```vhdl
u_fifo : entity work.fifo
  generic map (W => 16)
  port map (din => byte);   -- `din` has 16 elements (`W` in `fifo`) but the value has 8
```

An actual can depend on the generics of the instantiating unit (`W => DATA_W + 1`); one
that is not a linear expression of them (`W => log2(N)`) leaves the ports that depend on it
unchecked.

With the `generics` option (on by default), two widths that differ by an amount that
depends on generics (`W` and `N`) are compared with the generics at their default values,
and the finding says so (`, with generics at their default values`); such findings are not
reported under an `if` or `case` generate, which often exists for other values.

| Option | Type | Default |
|--------|------|---------|
| `generics` | boolean | `true` |

Only one-dimensional arrays of scalars (bit and logic vectors, `unsigned`, `signed`,
strings) are checked; aggregates (`(others => '0')`), other function results and
anything whose size depends on a run-time value are skipped. `warn` in `recommended`,
`error` in `strict`.

### `sema/inferred-latch`

A combinational process assigns a signal on some paths but not all, so the signal has to
keep its value: synthesis infers a latch.

A process is combinational when it has a sensitivity list (`all` included) and no `wait`,
or when its only `wait` is a trailing `wait on a, b;`, and it tests no clock edge.

```vhdl
comb : process (all)
begin
  if sel = '1' then
    lat <= din(0);   -- `lat` is not assigned on every path through this combinational process
  end if;
end process;
```

To fix it, assign a default at the top of the process or add the missing `else` / `when
others`. Not reported: signals only assigned in part (an element or a slice), processes
with `after` delays (simulation models), other `wait` statements, and processes that do not
parse. `warn` in `recommended`, `error` in `strict`. While
[`sema/missing-branch-assignment`](#semamissing-branch-assignment) is on, a latch it reports
a branch for is left to it.

### `sema/missing-branch-assignment`

Every signal a process assigns in a branch of an `if` or `case` must be assigned in every
branch of that statement, unless the process assigns it before the statement (a default).
An `if` that assigns such a signal must have an `else`. Each branch that leaves a signal out
is reported at its `if`, `elsif`, `else` or `when`, with the signals it misses; a gap in a
nested statement is reported there and not again on the branches around it.

```vhdl
comb : process (all)
begin
  ready <= '0';                 -- a default: branches may leave `ready` out
  if start = '1' then
    load <= '1';
    count <= 0;
  elsif stop = '1' then         -- this `elsif` branch does not assign `count`
    load <= '0';
  else                          -- this `else` branch does not assign `load` and `count`
    ready <= '1';
  end if;
end process;
```

In a combinational process (as defined for
[`sema/inferred-latch`](#semainferred-latch)), each finding points at the branch behind a
latch. With the `clocked` option, the clocked branch of clocked processes is checked too,
where a missing assignment means the register keeps its value (a clock enable); the reset
branch is left out, as it only sets the registers that have a reset value:

```toml
[lint.rules]
"sema/missing-branch-assignment" = { clocked = true }
```

Fixes: in a clocked process, the branch that leaves a register out gets `q <= q;`, and an
`if` without `else` gets an `else` with them, which keeps the design's meaning (safe, except
for `out` ports, which can only be read from VHDL-2008 on). In a combinational process, the
fix assigns the signals a default value before the statement: `'0'`, `(others => '0')`,
`false`, `0`, or the type's `'left` / `'low`. That removes the latch, so it changes the
design and is unsafe (`vfl lint --fix --unsafe-fixes`, or the quick fix in an editor).

A `case` without `when others` is complete by the language's rules, so only its
alternatives are compared; [`style/case-others`](#stylecase-others) reports it in both presets.
Not reported: signals assigned only in part (an element or a slice), processes with `wait`
(other than one trailing `wait on`) or `after` delays, and processes that do not parse.
`warn` in `recommended`, `error` in `strict`. It takes precedence over
[`sema/inferred-latch`](#semainferred-latch): a latch it explains is reported as this rule's
findings only, which name the branches to fix, where the latch finding names the signal.

### `sema/clock-domain-crossing`

A signal registered on one clock is read in a process clocked by another, without a
synchronizer. Such reads can go metastable.

```vhdl
process (clk_a) begin
  if rising_edge(clk_a) then a_reg <= sel; end if;
end process;

process (clk_b) begin
  if rising_edge(clk_b) then
    b_reg <= a_reg and sel;   -- `a_reg` is registered on `clk_a` but used here on `clk_b` without a synchronizer
  end if;
end process;
```

Clocked processes are those that test `rising_edge(clk)`, `falling_edge(clk)` or
`clk'event`, within one architecture. Not reported: a plain copy into a register
(`sync1 <= a_reg;`, the first stage of a synchronizer), memories (arrays of arrays, such as
the two ports of a dual-clock RAM), signals registered on several clocks, and processes with
`wait` (testbenches). `info` in `recommended`, `warn` in `strict`.

### `sema/open-input`

An instantiation associates an input port with `open`, and the port has no default value,
so the input floats. VHDL requires an input port that is left open to have a default.

```vhdl
-- entity leaf has `port (a : in std_logic; ...)`
u1 : entity work.leaf port map (a => open, y => y);   -- input port `a` is left open and has no default value
```

Both named (`a => open`) and positional (`open`) associations are checked. Leaving an
input out of the map altogether is [`sema/unassociated-port`](#semaunassociated-port).
`warn` in `recommended`, `error` in `strict`.

### `sema/inout-port`

An `inout` port is only read, or only driven, by its entity and its architectures, so it
could be `in` or `out`.

```vhdl
port (pad : inout std_logic);   -- inout port `pad` is never driven, so it could be `in`
...
y <= pad;
```

An `inout` port passed to an instance's `inout` port counts as both read and driven.
Entities without an architecture in the project are skipped. `info` in `recommended`,
`warn` in `strict`.

Fix (unsafe, a port declared alone): changes the mode to `in` or `out`. Component declarations of the entity keep `inout` until changed too.

### `sema/missing-reset`

A clocked process with a reset assigns a register that the reset branch does not. While
the reset is active, that register has to keep its value, so the reset becomes an enable
on it: extra logic, and a register that cannot use the flip-flop's reset.

```vhdl
process (clk, rst) begin
  if rst = '1' then
    count <= (others => '0');
  elsif rising_edge(clk) then
    count <= count + 1;
    data  <= din;   -- `data` is not reset by `rst` in this process, so the reset acts as an enable on it
  end if;
end process;
```

To fix it, reset the register too, or move it to a process without a reset. A reset is the
first condition of an `if` whose last branch is the clock edge (asynchronous), or the
first condition of an `if` that opens the clocked branch and tests a signal named like a
reset (`rst`, `reset`, `arst_n`, ...; synchronous). A synchronous reset written last in
the clocked branch, so that it overrides what comes before, does not affect the registers
it leaves out and is not reported. Not reported: memories (arrays of arrays), variables,
and processes with `wait`. `info` in `recommended`, `warn` in `strict`.

### `sema/mixed-reset`

A reset signal resets one process synchronously and another asynchronously, within one
architecture. The two kinds of register see the reset at different times, and a reset
used asynchronously should be synchronized on release.

```vhdl
a : process (clk, rst) begin
  if rst = '1' then x <= '0'; elsif rising_edge(clk) then x <= d; end if;
end process;
b : process (clk) begin
  if rising_edge(clk) then
    if rst = '1' then   -- `rst` resets this process synchronously but the process at line 1 asynchronously
      y <= '0'; else y <= x; end if;
  end if;
end process;
```

Processes inside `if` and `case` generate statements are not compared, since they often
pick one style or the other from a generic. `warn` in every preset.

### `sema/reset-polarity`

A reset signal is tested active high in one process and active low in another, within one
architecture; or its name says it is active low (`rst_n`, `resetn`, `nrst`, `rst_l`,
`rst_b`) but a process resets when it is high.

```vhdl
if rst = '1' then ...     -- in one process
if rst = '0' then ...     -- `rst` resets when low here but when high at line 1
if rst_n = '1' then ...   -- `rst_n` is named as active low but resets when high here
```

Resets are found as for [`sema/missing-reset`](#semamissing-reset). A level given by a
constant or generic (`rst = RESET_LEVEL`) is not compared. Processes inside `if` and `case`
generate statements are not compared with each other. `warn` in `recommended`, `error` in
`strict`.

### `sema/fsm-unreachable-state`

A state machine has a state that no transition reaches, from its initial value or reset.

A state machine is a `case` on a signal or variable of an enumeration type declared in the
project, whose alternatives assign literals of that type to it, or to a next-state object
of the same type that is then copied into it. Transitions are the literals assigned within
each alternative; a literal assigned outside the `case` (a default, an abort) can come from
any state, and one assigned in a reset branch is a starting state, as is the initial value
(or the first literal when there is none).

```vhdl
type state_t is (IDLE, RUN, SPARE);
...
case state is
  when IDLE  => if go = '1' then next_state <= RUN; end if;
  when RUN   => next_state <= IDLE;
  when SPARE => next_state <= IDLE;   -- no transition of `state` reaches state `SPARE` of `state_t`
end case;
```

The state machine is left alone when the state is assigned anything but a literal or the
next-state object (another signal, `state_t'succ(state)`, a function), assigned through a
procedure, an aggregate or a port map, or when a choice is a range. Only states named by a
choice are reported. `warn` in every preset.

### `sema/fsm-stuck-state`

A state machine has a reachable state that it never leaves: no transition from that state
goes to another one, so only a reset gets it out.

```vhdl
case state is
  when IDLE => if go = '1' then next_state <= DONE; end if;
  when DONE => null;   -- `state` never leaves state `DONE` once there, except by a reset
end case;
```

State machines are found as for
[`sema/fsm-unreachable-state`](#semafsm-unreachable-state). Nothing is reported when the
state is assigned a literal outside the `case` other than by a reset. A final state that
waits for a reset is sometimes intended, hence `info` in `recommended`; `warn` in `strict`.

### `sema/fsm-missing-state`

Every state of a state machine gets its own `when` in a `case` on the state. This rule
reports each state that a `case` leaves to its `when others`, on the state's literal in the
type declaration: a state added to the type and forgotten in the `case`, or one nothing
uses.

```vhdl
type state_t is (IDLE, RUN, WAIT_ACK, SPARE);
--                          ^^^^^^^^  ^^^^^ state `SPARE` has no `when` of its own:
--                                          `when others` takes it in the `case` on `state` at line 12
...
case state is
  when IDLE   => if go = '1' then state <= RUN; end if;
  when RUN    => state <= WAIT_ACK;
  when others => state <= IDLE;
end case;
```

Two fixes:

- **Add `when WAIT_ACK | SPARE`**, doing what `when others` does, before it (safe: the
  design does not change; `when others` stays for illegal encodings). Split it to give a
  state its own behavior. This is the fix `vfl lint --fix` applies.
- **Remove the unused state from the type**: offered on a missing state that nothing names
  (`SPARE` here, but not `WAIT_ACK`, which is assigned). When several are unused, each one
  also offers **Remove the N unused states** at once. Offered in editors only, when the
  type is declared in the same architecture, which then holds every use of it. Unsafe:
  `'high`, `'pos` and the state encoding change.

When the type is declared in another file (a package), the `case` keyword is reported
instead, once per `case`, with only the first fix. State machines are found as for
[`sema/fsm-unreachable-state`](#semafsm-unreachable-state). A `case` with a range choice
is left alone, and one without `when others` is
[`sema/incomplete-case`](#semaincomplete-case)'s. `warn` in every preset.

### `sema/incomplete-case`

The choices of a `case` statement or a selected assignment (`with s select`) must cover
every value of the selector's subtype once, or end with `when others`. This rule reports
the ones that leave values out, at their `case` (or `with`) keyword, with the missing
values. VHDL tools reject such a statement.

```vhdl
type state_t is (IDLE, LOAD, RUN, DONE);
...
case state is            -- the choices do not cover `DONE`
  when IDLE        => ...
  when LOAD | RUN  => ...
end case;
```

Selectors that are checked: objects (and slices or elements of array objects) of an
enumeration type (`state_t`, `std_logic`, `boolean`), of an integer subtype with static
bounds (`integer range 0 to 3`, `subtype idx_t is natural range 0 to 7`, bounds given by
constants of known value included), and one-dimensional arrays of characters of static
width (`std_logic_vector(1 downto 0)`, `bit_vector`, `unsigned`). An array of `std_logic`
has 9 values per element, so a `case` on one needs `when others` even when it lists every
combination of `'0'` and `'1'`.

Left alone: a `case` with a choice that is not a literal or a static value (a constant of
unknown value, a subtype name, `t'range`), selectors of other types or of non-static
bounds (`natural`, a generic range, a function result), matching `case?`, and statements
that do not parse.

Fix (unsafe, `case` statements only): adds the missing alternatives before `end case`, with
a `null` body to fill in: one `when` per missing literal or integer range when there are at
most 8, otherwise `when others`, which also covers arrays and character enumerations such
as `std_logic`. In a clocked process with a reset, that `when others` repeats the reset's
statements, otherwise it is `null`. `error` in every preset.

### `sema/duplicate-choice`

A choice of a `case` statement or a selected assignment names a value an earlier choice
already covers: the same literal twice, overlapping integer ranges, or the same array value
written twice (`"1010"` and `x"A"`). VHDL tools reject it. The selectors and choices checked
are those of [`sema/incomplete-case`](#semaincomplete-case). `error` in every preset.

```vhdl
case n is              -- n : integer range 0 to 3
  when 0      => ...
  when 1 to 2 => ...
  when 2      => ...   -- `2` is already covered by the choice at line 3
  when 3      => ...
end case;
```

Fix (safe, a choice wholly covered by an earlier one, among other choices of its alternative): removes it and its `|`.

### `sema/multiple-drivers`

A signal, or an overlapping part of it, is driven by more than one statement of an
architecture: two processes, a process and a concurrent assignment, two concurrent
assignments, or an instance whose `out` port is associated with it. Each driver after the
first is reported, with the line of the first.

```vhdl
flag <= a = '1';           -- flag : boolean
...
p : process (clk)
begin
  if rising_edge(clk) then
    flag <= true;           -- `flag` is also driven by the statement at line 1
  end if;
end process;
```

A signal of an unresolved type (`boolean`, `std_ulogic`, `bit_vector`, a record of these)
can have only one driver: VHDL tools reject the design. A signal of a resolved type
(`std_logic`, `std_logic_vector`) gets a resolved value, which is what a tri-state bus
needs but rarely what RTL means. The `resolved` option says when such signals are
reported:

```toml
[lint.rules]
"sema/multiple-drivers" = { resolved = "always" }   # "rtl" (default), "always" or "never"
```

- `"rtl"` (default): except in testbenches, the architectures of entities without ports,
  where several processes often drive one bus.
- `"always"`: in every architecture.
- `"never"`: only signals of unresolved types are reported.

A resolved signal that a driver may set to `'Z'` (a tri-state bus) is never reported.

Parts: drivers of different elements, slices or record fields (`v(3 downto 0)` and
`v(7 downto 4)`, `r.f` and `r.g`) do not overlap, when their indexes are static. A part
whose index is not static (`v(i)` in a `for` generate or a loop) is taken not to overlap any
other part. Statements in `if` and `case` generates (with VHDL-2008 `elsif` and `else`
alternatives) count against the statements outside them and in the same alternative; the
alternatives of one generate never coexist, and neither are statements in two different
generates compared (`if WIDE generate` and `if not WIDE generate`). Procedure calls (the
modes of their parameters are not always known) and `inout` ports of instances are left
out. `warn` in `recommended`, `error` in `strict`.

### `sema/combinational-loop`

A signal depends on itself through concurrent assignments and combinational processes,
with no register on the way. Synthesis builds a loop that oscillates or holds a value
like an unintended latch, and simulation may never settle. Reported once per loop, at its
first assignment, with the path:

```vhdl
x1 <= a and x3;   -- combinational loop with no register on the way: `x1` -> `x2` -> `x3` -> `x1`
x2 <= not x1;
x3 <= x2 or b;
```

An assignment depends on the signals it reads (values and indexes) and, in a process, on
the signals of the conditions, selectors and loop ranges it is under. Statements that
count: concurrent assignments without a clock edge or a delay, and combinational processes
(as defined for [`sema/inferred-latch`](#semainferred-latch)). Clocked processes break
every loop, as do `after` delays (`clk <= not clk after 5 ns` is a clock generator).

Statements in `if` and `case` generates are followed with the statements outside them and
in the same alternative, as for [`sema/multiple-drivers`](#semamultiple-drivers). Not
followed: variables, procedure calls and instances. `q <= q` and `q <= d when en = '1' else q` keep a value, which is a latch
([`sema/inferred-latch`](#semainferred-latch)) rather than a loop. Parts of a signal are
told apart as for [`sema/multiple-drivers`](#semamultiple-drivers): `c(1) <= c(0) and b`
is not a loop. `warn` in `recommended`, `error` in `strict`.

### `sema/index-range`

An index or a slice of an array object is outside the object's range, goes the other
direction, or is a null range, when both are static. Simulation stops with an index error,
or the slice has no elements; synthesis tools reject it.

```vhdl
signal s : std_logic_vector(7 downto 0);
...
q <= s(8 downto 1);   -- the slice `8 downto 1` is outside the range of `s` (7 downto 0)
q <= s(0 to 7);       -- the slice `0 to 7` goes `to` but `s` is declared `downto` (7 downto 0)
b <= s(8);            -- index 8 is outside the range of `s` (7 downto 0)
for i in 0 to 8 loop
  s(i) <= '0';        -- `i` takes the value 8, outside the range of `s` (7 downto 0)
end loop;
```

The range of an object comes from its subtype indication (`(7 downto 0)`,
`t_slv_array(0 to 3)(7 downto 0)`), or from the constrained subtype or array type it names
(`subtype word_t is std_logic_vector(15 downto 0)`, `type mem_t is array (0 to 3) of
...`). Indexes and bounds are static when they are made of literals and constants of known
value. Bounds that depend on generics are compared as expressions of them: in `s :
std_logic_vector(W - 1 downto 0)`, the index `W` and the slice `W downto 1` are outside the
range of `s` whatever `W` is, and are reported without the `generics` option. An index that is a loop or `for` generate parameter is checked over the parameter's
static range. Only one-dimensional arrays are checked, and only the first index of an array
of arrays (`mem(4)(0)`).

With the `generics` option (on by default), generics with a default value count as
constants of that value, and the finding says so (`, with generics at their default
values`); such findings are not reported under an `if` or `case` generate, which often
exists for other values. A null slice is not reported when it depends on a generic.

| Option | Type | Default |
|--------|------|---------|
| `generics` | boolean | `true` |

`warn` in `recommended`, `error` in `strict`.

### `sema/value-range`

A static integer value is given to an object of an integer subtype whose range does not
include it: an initial value, a constant, or an assignment.

```vhdl
signal small : integer range 0 to 7 := 8;   -- 8 is outside the range of `small` (0 to 7)
signal n : natural;
...
n <= -1;                                    -- -1 is outside the range of `n` (at least 0)
```

The range comes from the object's range constraint, or that of the subtypes and the type
it names; a bound that is not static (`integer'high`) is not checked. `warn` in
`recommended`, `error` in `strict`.

### `sema/unreachable-code`

A statement follows a `return`, an `exit` or `next` without condition, or a `wait;`, in the
same sequence of statements, so it never runs.

```vhdl
if done then
  exit;
  count := count + 1;   -- this statement is never reached: the `exit` at line 2 comes first
end if;
```

Only the first unreachable statement of a sequence is reported. Files with syntax errors are
not checked. `warn` in every preset.

Fix (unsafe): removes the statements that are never reached, up to the end of their list.

### `sema/constant-condition`

A condition of an `if` or `elsif`, or of a conditional assignment (`when`), is the literal
`true` or `false` (possibly with `not` and parentheses): either its branch never runs, or
the branches after it never do.

```vhdl
if false then             -- this condition is always `false`: its branch never runs
  q <= '0';
end if;
```

With the `constants` option, a constant whose value is the literal `true` or `false` counts
too (`if DEBUG then`); it is off by default, as such constants are usually configuration
switches. Generics are never followed, and `if` generates are left alone: `if true
generate` is a common way to group statements.

| Option | Type | Default |
|--------|------|---------|
| `constants` | boolean | `false` |

`info` in `recommended`, `warn` in `strict`.

### `sema/unused-subprogram`

A function or procedure is never called. A subprogram whose declaration and body are
separate is reported once, at its declaration; a call from within itself (recursion) or its
end label does not count.

Subprograms declared directly in a package or an entity are visible to the whole project, and
are only checked with the `public` option, which looks for calls in every unit of the
project. Operators (`"+"`) and the methods of protected types are not checked. The
functions and tasks of a Verilog package are checked the same way, against the calls in
every Verilog file of the project.

| Option | Type | Default |
|--------|------|---------|
| `public` | boolean | `false` |

`warn` in every preset.

Fix (unsafe): removes the subprogram, its declaration and its body when they are in the same unit. A subprogram of a package, whose body is in the package body, has no fix. In Verilog, removes the function or task.

### `sema/comparison-width`

Two arrays of different static widths are compared with a predefined relational operator.
`=` between vectors of different lengths is always false (and `/=` always true); `<`, `<=`,
`>` and `>=` compare element by element from the left, so `"100" > "0111"` is true,
whatever the numbers they stand for.

```vhdl
signal s : std_logic_vector(7 downto 0);
...
if s = "0000" then   -- comparison of 8 elements with 4 elements, so `=` is always false
```

Widths are worked out as for [`sema/width-mismatch`](#semawidth-mismatch), through
generics and constants: `a = b` is reported when `a` has `W` elements and `b` has `W + 1`.
With the `generics` option (on by default), widths that differ by an amount that depends on
generics are compared at the generics' default values, and the finding says so; not under
an `if` or `case` generate. Comparisons that use an operator declared by a package
(`numeric_std`'s on `unsigned`, `numeric_std_unsigned`'s on `std_logic_vector`) compare
values and are not reported.

| Option | Type | Default |
|--------|------|---------|
| `generics` | boolean | `true` |

`warn` in `recommended`, `error` in `strict`.

### `sema/synthesis-delay`

An `after` delay in a signal assignment, or a `wait for`, in RTL. Synthesis ignores
`after` (so simulation and the hardware differ) and cannot build `wait for`.

The `sema/synthesis-*` rules check the architectures of entities with ports, taken to be
RTL. Testbenches (entities without ports) are left alone, as is code between
`-- synthesis translate_off` and `-- synthesis translate_on` comments (also `pragma
translate_off`, `RTL_SYNTHESIS OFF`). Verification components with ports, such as bus
functional models, are not RTL either: silence the rules for them with a
[waiver](configuration.md#lintwaiver) on their files:

```toml
[[lint.waiver]]
files = ["tb/**", "sim/**"]
rules = ["sema/synthesis-delay", "sema/synthesis-file-io", "sema/synthesis-loop"]
```

`off` in `recommended`, `warn` in `strict`.

Fix (unsafe, `after` delays and Verilog `#` delays): removes the delay. Simulation then matches the hardware.

### `sema/synthesis-file-io`

A process in RTL declares a file, or uses a file object or `std.textio` (`line`,
`readline`, `write`, ...). Synthesis cannot read or write files while the design runs.
Functions that read a file to give a constant its initial value (a ROM image) are left
alone, as many synthesis tools support them. Reported once per process. `off` in
`recommended`, `warn` in `strict`.

### `sema/synthesis-loop`

A loop of a process in RTL has a range that reads a signal or a variable (`for i in 0 to
n loop`), or a `while` condition that does. Synthesis unrolls loops, so it needs a number of
iterations known when the design is elaborated. Attributes such as `v'range` are static.
`off` in `recommended`, `warn` in `strict`.

### `sema/synthesis-initial-value`

A signal in RTL has an initial value. Most FPGA tools load it into the registers at
configuration, but ASIC flows and some FPGA families ignore it, so a design that relies on it
needs a reset instead. Off in `recommended`, as FPGA designs often rely on initial values;
`info` in `strict`.

Fix (unsafe, initial values in declarations): removes the initial value.

### `sema/synthesis-real-port`

A port of an entity has the type `real`, or an array of `real` (`real_vector`). Synthesis
does not support floating-point ports. Generics of type `real` are fine. `off` in
`recommended`, `warn` in `strict`.

### `sema/integer-overflow`

An object of a ranged integer subtype (`integer range 0 to 9`, a subtype, `natural` counting
down) is counted with `x <= x + k` or `x := x - k` in a process, and no `if`, `elsif`, `case`
or loop around the assignment tests its value. Past the bound, the simulation stops with a
range error, while the hardware (4 bits for `0 to 9`) wraps or counts on to 15: the classic
"works in synthesis, fails in simulation" (or the reverse).

```vhdl
signal cnt : integer range 0 to 9;
...
cnt <= cnt + 1;   -- at 9: range error in simulation; 10..15 in hardware
```

Any test of the counter around the assignment counts as a guard (`if cnt = 9 then cnt <= 0;
else cnt <= cnt + 1; end if;`), and so does a `mod`. A test further away counts too, when it
stops the count in time. "In time" means it compares the counter with a value it reaches
before its bound, or with a value that is not static. The test's branches must also stop
the count, in one of these ways:

- reloading the counter (`cnt <= cnt + 1; if cnt = 9 then cnt <= 0; end if;`);
- changing what the increment runs under: the state of the `case` around it, or an enable
  of the `if` around it;
- assigning the signal that this state or enable is copied from, as in a two-process state
  machine (`if cnt = 9 then next_state <= done;` in the combinational process, or
  `next_state <= done when cnt = 9 else ...`).

For a signal, the test can be in any process of the architecture; for a variable, only in
its own process. A variable counted inside `for` loops of static length, set to a static
value just before them, is not reported when the loops cannot take it past its bound
(`ones := 0; for i in v'range loop if v(i) = '1' then ones := ones + 1; ...` on
`0 to 8` for 8 bits). Plain `integer` is not checked. `warn` in `recommended`, `error` in
`strict`.

### `sema/dont-care-compare`

A literal holding `'-'` is compared with `=` or `/=`, or is a choice of an ordinary `case`
or selected assignment. `'-'` is an ordinary value there: `op = "1--0"` is true only when
`op` holds `'-'` in those places, so in simulation it is always false (and synthesis tools
differ). Only `std_match`, the VHDL-2008 matching operators (`?=`) and `case?`/`select?`
read `'-'` as "any value".

```vhdl
if opcode = "1--0" then   -- never true in simulation
```

The fix (unsafe: it needs `numeric_std`) rewrites the comparison as
`std_match(opcode, "1--0")` (`not std_match(...)` for `/=`). Strings of type `string` are
not checked. `warn` in `recommended`, `error` in `strict`.

### `sema/latency-mismatch`

Two outputs of an entity that belong together, a valid (`*valid`, `*tvalid`, `*vld`) and
the data outputs with the same prefix (`m_tdata`, `m_tlast` for `m_tvalid`; `dout` or
`*data*` for a plain `valid`), are not delayed by the same number of registers from the
inputs. It is the usual slip after adding a pipeline stage to one of them.

```vhdl
v_d1 <= s_valid;   d_d1 <= s_data;
                   d_d2 <= d_d1;
m_valid <= v_d1;   m_data <= d_d2;   -- valid: 2 registers, data: 3
```

The count follows the architecture's assignments from the input ports, registers (clock
edges) adding one each, combinational logic none, and takes the longest path. Outputs that
depend on themselves (counters, state), on an instance or on anything undriven have no fixed
latency and are not compared. Computed on demand. `info` in `recommended`, `warn` in
`strict`.

### `sema/handshake`

An output named like a valid (`m_tvalid`, `valid`, `out_vld`) depends, through
combinational logic only, on an input named like a ready (`m_tready`, `ready`, `rdy`). AXI
and most valid/ready protocols forbid it: a source that waits for ready before raising valid
deadlocks with a sink that waits for valid before raising ready.

```vhdl
m_tvalid <= fifo_not_empty and m_tready;   -- valid waits for ready
```

Signals are followed through concurrent assignments and combinational processes; a register
on the way ends the search. Computed on demand. `warn` in every preset.

### `sema/power-of-two-wrap`

An `unsigned` whose width is `clog2(G)` (any function whose name contains `log2`) is
incremented with no test of its value, so it wraps at `2 ** clog2(G)`, which is `G` only
when `G` is a power of two, and no `assert` of the entity or architecture reads `G`. With a
FIFO of 12 entries, the pointer runs to 15, past the memory.

```vhdl
signal wr_ptr : unsigned(clog2(DEPTH) - 1 downto 0);
...
wr_ptr <= wr_ptr + 1;   -- DEPTH = 12: the pointer reaches 15
```

Add `assert DEPTH = 2 ** clog2(DEPTH) report "DEPTH must be a power of two" severity
failure;`, or wrap explicitly. When `G` has a default that is not a power of two, the message
says how far the pointer goes. Values of `G` given by instances are not looked at. `info`
in `recommended`, `warn` in `strict`.

### `sema/init-reset-mismatch`

A signal of the architecture has an initial value (`:=`) and a clocked process resets it
to another static value. On an FPGA the initial value is the state after configuration, the
reset value the state after a reset: the design starts in a state the reset never puts it in,
and the simulation before the first reset shows the former. Often a state renamed in one of
the two places.

```vhdl
signal state : state_t := IDLE;
...
if rst = '1' then state <= WAIT_CFG;   -- after configuration IDLE, after a reset WAIT_CFG
```

Values are compared as values where it is simple: `x"00"`, `"0000"` and `(others => '0')`
are the same. Testbenches are skipped. Computed on demand. `warn` in every preset.

Fix (unsafe, VHDL): gives the signal its reset value as initial value.

### `sema/broken-sequence`

In a run of neighboring assignments `t(i) <= s(j)`, or of named associations `fi => s(j)`
or `f(i) => s(j)` of one map, every element but one keeps the same offset between the two
indexes: the odd one is reported, with the index it would have.

```vhdl
q(0) <= d(0);
q(1) <= d(1);
q(2) <= d(1);   -- d(2) expected
q(3) <= d(3);
```

At least three elements must agree, so short runs and deliberate permutations are left
alone. `warn` in every preset.

Fix (unsafe): writes the index the pattern expects.

### `sema/unreachable-branch`

An `elsif` whose condition repeats an earlier one of the same `if`: its branch never runs,
usually a copy-paste slip.

```vhdl
if sel = "00" then y <= a;
elsif sel = "01" then y <= b;
elsif sel = "00" then y <= c;   -- never runs
```

Conditions are compared as written, case and spacing aside. `error` in every preset.

Fix (unsafe): removes the `elsif` branch that never runs.

### `sema/branch-clone`

Duplicated code in branches: an `if` with `else` whose branches all do the same, and two
neighboring alternatives of a `case` with the same statements, which can share one
`when a | b =>` (or one of which was copied and not changed). A `case` written as a table,
with more than 3 alternatives of one line each, repeats on purpose and is left alone.

```vhdl
case sel is
  when "00" => y <= a;
  when "01" => y <= a;   -- same as above: when "00" | "01" =>
  when others => y <= c;
end case;
```

Statements are compared as written, case and spacing aside. Alternatives that are `others`
or only `null;` are not compared. `info` in `recommended`, `warn` in `strict`. Repeated
conditions are `sema/unreachable-branch`.

### `sema/signed-resize`

`numeric_std.resize` of a `signed` value to fewer bits keeps the sign bit and the low bits
below it: neither a truncation (which keeps the low bits) nor a saturation. `resize(x, 4)` of
`"01011000"` (88) is `"0000"`.

```vhdl
y <= resize(x, 4);   -- x : signed(7 downto 0): sign bit + 3 low bits
```

Slice (`x(3 downto 0)`) to truncate, or saturate explicitly. Reported when both widths are
static. `warn` in every preset.

### `sema/signed-logical-shift`

`srl` on a `signed` value shifts zeros in at the top, so negative values turn into large
positive ones; `shift_right` (and `sra` in VHDL-2008) keep the sign.

```vhdl
y <= x srl 2;   -- x : signed: use shift_right(x, 2)
```

The fix rewrites it as `shift_right(x, n)` (unsafe: it changes the result for negative
values, which is the point). `warn` in `recommended`, `error` in `strict`.

### `sema/conversion-overflow`

A conversion that cannot hold its value: `to_integer` of an `unsigned` wider than 31 bits
(32 for `signed`), whose larger values stop the simulation and are cut in synthesis; and
`to_unsigned(v, n)` or `to_signed(v, n)` of a static value outside the `n` bits, which warns
in simulation and keeps the low bits in synthesis.

```vhdl
n <= to_integer(addr);       -- addr : unsigned(39 downto 0)
v <= to_unsigned(300, 8);    -- 300 does not fit in 8 bits
```

`warn` in `recommended`, `error` in `strict`.

### `sema/unused-bits`

A vector signal of the architecture (`std_logic_vector`, `unsigned`, `signed`, up to 4096
bits) has bits that no name reads, while others are read; or bits no assignment drives,
while others are. A dropped carry, a forgotten field of a register, bits read while still
`'U'`.

```vhdl
signal sum : unsigned(16 downto 0);
sum <= resize(a, 17) + b;
result <= sum(15 downto 0);   -- bit 16 of `sum` is never read: the carry is lost
```

Indexes and slices count when they are static; any other index counts as every bit. Ports
are left to [`sema/unused-port`](#semaunused-port). Computed on demand. `info` in
`recommended`, `warn` in `strict`. Testbenches are skipped.

### `sema/process-restarts`

A process without a sensitivity list that waits for time (`wait for`) and whose last
statement is not `wait;`, a call to `std.env.stop` or `finish`, a failing assertion or an
endless `loop`: after its last statement it starts again and replays its stimuli.

```vhdl
stim : process begin
  rst <= '1'; wait for 100 ns; rst <= '0';
  send_frame(x"55");
end process;   -- plays the reset and the frame again, forever
```

A clock generator (assignments to one signal, ending with a `wait for`) restarts on purpose
and is not reported. `warn` in every preset.

Fix (unsafe): adds `wait;` after the last statement. In an editor, another fix wraps the
statements in an endless `loop ... end loop;` instead, to repeat them on purpose.

### `sema/unbounded-wait`

In a testbench (an architecture of an entity without ports), a `wait until` or `wait on`
has no `for` clause: if the design never answers, the simulation hangs (and CI times out)
with no message saying what was awaited.

```vhdl
wait until done = '1';                 -- hangs if done never rises
wait until done = '1' for 1 ms;        -- then: assert done = '1' report "no done";
```

Clock edges (`wait until rising_edge(clk)`) and waits in procedures are not reported. `info`
in every preset.

The fix (unsafe: the wait now ends) adds `for 5 us` and, on the next line, an `assert` of
the condition (`a'event or b'event` for `wait on a, b`). Both are options:

```toml
[rules]
"sema/unbounded-wait" = { timeout = "1 ms", message = "no answer: {condition}" }
```

`{condition}` stands for what is awaited.

### `sema/redundant-conversion`

A type conversion to the type mark its operand is declared with (`unsigned(cnt)` where
`cnt` is `unsigned`; `std_ulogic(clk)` on a `std_logic` is left alone, VHDL-93 needs it), or a round trip through `integer` (`to_unsigned(to_integer(x), n)` where `x`
is `unsigned`), which adds nothing but the 31-bit limit of `integer`.

```vhdl
z <= unsigned(cnt);                       -- cnt is already unsigned
y <= to_unsigned(to_integer(x), 8);       -- resize(x, 8), without the 31-bit limit
```

The first fix removes the conversion (safe); the second uses `resize` (unsafe: it lifts the
limit). `info` in `recommended`, `warn` in `strict`.

### `sema/logic-depth`

An estimate of the levels of logic between registers, against what the clock allows: the
period (times the cycles of a multicycle path) divided by the delay of one level of logic
on the target family. It is a warning at edit time, long before place and route; the timing
report has the last word.

```text
about 9 levels of logic before register `q` (through `s2`, `s1`): `clk` at 400 MHz allows
about 5 (2.5 ns / 0.5 ns a level on AMD 7 series)
```

The clock of each clocked process is the signal of its edge. Its period comes from the
`clocks` option, or from a `create_clock -period` of the project's `.xdc`/`.sdc` files on a
port (`[get_ports clk]`) or with `-name` of that name. A register whose clock has no known
period is not checked. `set_multicycle_path N -setup` and `set_false_path`/`set_clock_groups`
apply to the registers and clocks their `get_cells`/`get_clocks`/... patterns name (`q_reg*`
matches `q`).

The cost model counts levels of 6-input LUTs: logic operators pack six inputs a level, an
`=` of `w` bits needs `1 + log6(w / 3)`, adders and `<` ride the carry chain (one level plus
one per 16 bits), a multiplier costs six, a divider one per bit, a multiplexer by a dynamic
index `log4` of its inputs, and each pair of conditions an assignment is under one level.
Combinational signals are followed back to registers and inputs. The delay of a level comes
from the family (the `family` option, or the project's vendor files, as for
[`vendor/inference`](#vendorinference)), 0.6 ns without one, or the `level-delay` option.

```toml
[lint.rules]
"sema/logic-depth" = { level = "warn", family = "artix7", clocks = { clk = 100, fast_clk = "4 ns" } }
```

| Option | Type | Default |
|--------|------|---------|
| `family` | string | from the vendor files |
| `clocks` | table of numbers (MHz) or strings | from `create_clock` |
| `level-delay` | number (ns) | the family's |

Off in every preset: turn it on to use it. Computed on demand.

### `sema/swapped-association`

In one association list, `fa => xb` and `fb => xa`: each actual's name fits the other
formal (its words are all there) and not its own. A silent wiring slip.

```vhdl
port map (din_a => s_din_b, din_b => s_din_a)
```

Crossed connections are sometimes intended (`tx => rx_line`), hence a note, off in
`recommended`, `info` in `strict`.

Fix (unsafe): swaps the two actuals.

### `sema/expensive-operator`

In an architecture of an entity with ports, a statement divides (`/`, `mod`, `rem`) by a
value that is not a constant power of two, or raises to a power (`**`) that is not constant
(`2 ** n` is a shift and is fine). Synthesis builds a large combinational divider that has to
settle in one clock cycle, which rarely meets timing.

```vhdl
q <= a / b;      -- a divider in one cycle
r <= a mod 10;   -- constant, but not a power of two
```

Declarations, generate schemes, subprograms and regions between `translate_off` and
`translate_on` are not checked. `info` in `recommended`, `warn` in `strict`.

### `sema/ambiguous-call`

A call names subprograms of two packages with the same parameter and result types.

Two `use p.all` clauses make homographs from two packages visible; the call is ambiguous and compilers reject it. Select one (`p1.f(x)`).

### `sema/assignment-kind`

A signal is assigned with `:=` or a variable with `<=`.

A parameter counts by its class: an `out` or `inout` parameter declared without `signal` is a variable (`procedure p (x : out real)` assigns `x := 1.0;`).

Fix (safe): replaces the operator with the right one.

### `sema/association`

A positional association follows a named one, a map has more positional associations than the unit has ports or generics, or an aggregate misplaces `others` or writes a choice twice.

In an aggregate: a positional association after a named one (`(1 => a, b)`), an association
after `others`, `others` beside another choice (`others | 2 => x`), and a choice written
twice (`(2 => a, 2 => b)`, compared as written). An array aggregate mixes positional and named
associations other than a last `others` (`(1, 2, 4 => 0)`): reported when a choice is a number,
a character or a range, which no record element can be.

In a procedure call: a signal given to a `variable` parameter, or a variable to a `signal`
parameter (`proc(s)` for `procedure proc (variable x : in integer)`). Only procedures
declared in the same design unit are checked.

### `sema/attribute-specification`

An attribute specification names an item of another class, or is not where the item is declared.

Also reported: an attribute that is not declared, a numeric literal that is not of the attribute's type (`1.2` for an `integer` attribute), the attribute of a design unit specified outside the declarative part of that unit, and a specification after one of the same attribute and class for `others` or `all`.

### `sema/circular-dependency`

Packages depend on each other in a cycle.

Each package of the cycle cannot be analyzed before the others.

### `sema/clock-as-data`

A clock's value is used in logic instead of clocking registers.

A clock is a signal used in a clock edge (`rising_edge(clk)`, `clk'event and clk = '1'`). Sensitivity lists, `wait` statements, procedure calls, copies (`clk_out <= clk;`) and delayed assignments (testbench clock generators) are not reported. Testbenches (entities without ports) are not checked.

### `sema/component-mismatch`

A component declaration does not match the entity it binds to: ports, generics, modes or types differ.

The entity is the default binding of the component: the entity of the same name in the libraries the file sees. Ports and generics are compared by name, mode and base type; an entity generic or input port without a default that the component leaves out is reported too.

### `sema/configuration`

A configuration names an entity, architecture, instance or component that does not match the design.

### `sema/conformance`

A subprogram body does not repeat the specification of its declaration, or the full
declaration of a deferred constant does not repeat its subtype. The two are compared as
written, without spaces, comments or case: `procedure p (x, y : integer)` and
`procedure p (x : integer; y : integer)` differ, and so do `x : integer` and
`x : in integer`. A compiler refuses such code. Overloaded subprograms are not compared.

### `sema/conflicting-use`

Two use clauses make the same name visible from two packages, so neither is.

The name is reported where it is used; selecting it (`p1.k`) or using one package only resolves it.

### `sema/constraint`

A subtype indication has too many or too few index ranges, or a constraint of the wrong kind. The bounds of a range type or of an array index are not of one numeric or discrete type.

For example `std_logic_vector range 0 to 7` or a two-dimensional array with one index range. In a type definition: `range 1.0 to 9`, `array (0 to 'B')`, `array (integer range <>, 1 to 2)`.

Also: an index constraint on an array type declared with its bounds (`fixed(1 to 2)` for `type fixed is array (1 to 4) of bit`), and before VHDL-2008 an element of an array or a record of an unconstrained array type (`record b : bit_vector; end record`). Only types declared in the same design unit are checked for both.

Also: a resolution function on an access or file type, or in the subtype of an allocator (`new resolve integer`), and a secondary unit of a physical type whose value is not an integer number of a unit declared before it in the same type (`ps = 2.5 fs`, `ps = 10 min`).

### `sema/declared-before`

An architecture or package body comes before its entity or package in the same file.

Compilers that read the file in order reject it.

### `sema/default-association`

An input port is left to its default value in an instantiation. `info` in `strict`.

An input with a default value that is not associated, or associated with `open`, silently takes the default.

### `sema/end-name`

The name after `end` is not the name of what it closes: `end architecture rtl;` for an
architecture named `behav`, `end process p2;` for the process `p1`, `end function g;` for
the function `f`. A name after the `end` of a statement without a label is reported too.
Units, components, subprograms, record, protected and physical types and labelled
statements are checked. A compiler refuses such code.

### `sema/no-value`

A unit or a label is used where a value is expected.

An entity, an architecture, a package, a configuration, a component or the label of a statement has no value: `x <= rtl;` for an architecture `rtl`, `return p1;` for a process `p1`. The prefix of an expanded name (`p1.v`) or of an attribute (`p1'path_name`) is not reported. A compiler refuses such code.

### `sema/alias`

The subtype indication of an alias is not of the type of the object it names, or names no object.

`alias b : bit is count;` for an integer `count`, or `alias t2 : t is t;` for a type `t` (an alias of a type, subprogram or other non-object has no subtype indication). A compiler refuses such code.

Before VHDL-2008, an alias of an object of a multidimensional array type takes no subtype indication.

### `sema/static-name`

A name that must be static (in a sensitivity list, a port actual or an aggregate target) has an index that reads a variable, signal, port or loop parameter, or the actual of a generic is a signal, a variable or a port.

A name in the sensitivity list of a process or a `wait`, the actual of a port (before VHDL-2008) and an element of an aggregate target must be static: `wait on a(k);` for a variable `k` is refused. A compiler refuses such code. An aggregate target that names an element twice, `(s1, s1) <= v;`, is reported by `sema/association`.

The actual of a generic is a globally static expression: `generic map (s)` for a signal `s` is refused, while `s'length` is static.

### `sema/gated-clock`

A clock is made by logic (a gated or derived clock).

The clock of a clock edge is the output of logic (`clk_g <= clk and en;`) rather than a port or a plain copy. Use a clock enable or the vendor's clock buffer instead.

### `sema/hidden-declaration`

A declaration hides an object of the same name declared around it.

For example a variable of a process with the name of a signal or port of its architecture. Reads and writes of the outer object are then impossible by its simple name.

### `sema/impure-function`

A pure function uses a signal, variable or file declared outside it, or calls an impure function.

Calls of functions declared `impure` are reported too.

Fix (safe): declares the function `impure`, in its body and in its declaration when that is in the same file. A function declared in another file has no fix: the two must agree.

### `sema/infinite-loop`

A loop without `while` or `for` is empty, or has no `exit`, `return` or `wait` and never ends.

A loop that calls a procedure is not reported, since the procedure may wait or the loop may be left by an exception.

### `sema/interface-object`

A port, generic or parameter has a class or a mode it cannot have, an attribute of it is read that cannot be, or a subprogram named by an operator symbol cannot be that operator.

A port is a signal and a generic is a constant of mode `in`. A function parameter is of mode `in` (before VHDL-2019), a constant parameter too, a function parameter is not a variable, and no parameter is of mode `linkage` or `buffer`. A procedure is not named by an operator symbol; a function is only by one of the language, with the number of parameters of that operator. The attributes `'stable`, `'quiet`, `'delayed` and `'transaction` cannot be read on a signal parameter or on a port of mode `linkage`, nor, before VHDL-2008, on an output port.

### `sema/internal-tristate`

An internal signal is assigned `'Z'`.

Ports are not reported: tri-state outputs drive pins.

### `sema/metavalue-assignment`

RTL code assigns a metavalue: `'X'`, `'U'`, `'W'` or `'-'`. `info` in `strict`.

`'Z'` is [`sema/internal-tristate`](#semainternal-tristate)'s. Testbenches are not checked.

### `sema/misplaced-statement`

A `return` is outside a subprogram, an `exit` or `next` outside a loop, or a declaration or statement stands where the language allows none of its kind.

A variable outside a process or subprogram is `shared`, and a shared variable is declared outside them. A signal is not declared in a process, a subprogram or a package body, nor a component in a process, a subprogram, an entity or a package body. A constant without value is declared in a package. An entity holds only assertions, passive procedure calls and passive processes.

### `sema/missing-body`

A package declares a subprogram, a deferred constant or a protected type that no package body completes, or a subprogram declared elsewhere has no body beside it.

Only packages of the project are checked; a package of a library outside the project (`ieee`, vendor libraries) is assumed complete.

Also: an incomplete type declaration (`type cell;`) with no full declaration later in the same declarative part.

### `sema/missing-wait`

A process has neither a sensitivity list nor a `wait`, so simulation loops forever at time 0.

A process that calls a procedure is not reported, since the procedure may wait.

Fix (unsafe, VHDL-2008 and later): makes it `process (all)`, the combinational process it most often is.

### `sema/mixed-clock-edges`

A clock is used on its rising edge in some processes and its falling edge in others.

Mixing edges halves the time available between the two sets of registers, and many FPGA flows handle it poorly.

### `sema/mode-view`

A VHDL-2019 mode view leaves out record elements or gives one mode `linkage`.

### `sema/multi-bit-synchronizer`

A vector registered on one clock is copied into another clock domain bit by bit.

Signals whose name contains `gray` are not reported.

### `sema/others-position`

`others` is not the last choice, or is combined with other choices.

### `sema/port-bounds`

An integer port is associated with an object whose range is wider than the port's.

Values flow from the actual into an input port, and from an output port into the actual.

### `sema/postponed-delta`

A postponed process assigns a signal without a delay.

An assignment `after` a non-zero delay is allowed.

### `sema/read-only-target`

An input port, a constant, a generic, an `in` parameter or a loop or generate parameter is assigned.

Compilers reject these assignments; vfl reports them as you type.

An input port, a constant, a generic, a loop or generate parameter or a literal connected, in an instantiation, to a port that is written (`out`, `inout` or `buffer`) is reported too: `o => '0'`.

A constant, a generic, a loop or generate parameter or an `in` parameter given as the actual of an `out` or `inout` parameter of a procedure is reported too: `copy(6, i);` inside `for i in ...`.

### `sema/reset-source`

An asynchronous reset comes from logic, or from a register of another clock domain without a synchronizer.

An asynchronous reset (tested before the clock edge) that is assigned from logic can glitch; one registered on another clock needs a reset synchronizer in the destination domain.

### `sema/return-value`

A function returns without a value or has no `return`, or a procedure returns a value.

### `sema/sensitivity-list-form`

A sensitivity list is empty or names a signal twice.

Fix (safe): removes the repeated name.

### `sema/standard-feature`

Code needs a later VHDL standard than the one configured: an output port is read before VHDL-2008.

Syntax of later standards (`process (all)`, `?=`, external names) is already a `syntax/error` with the standard configured; this rule reports what only analysis shows.

An output port connected to an `inout` or `buffer` port of an instance is such a read.

A condition that is a `bit` or `std_ulogic` object (`assert k;`, `if s then`) needs VHDL-2008, which applies `??` to it.

### `sema/state-type`

A state register is a vector of named constants instead of an enumeration. `info` in `strict`.

The selector of a `case` in a clocked process is a register of an array type, and two choices at least are named constants.

Fix (unsafe): declares `type <register>_t is (...)` whose literals take the names of the state constants, in declaration order, retypes the register (and the signals or variables it is copied to or from) with it, removes the constants and writes literals of a constant's value (`"00"`, `x"0"`, `(others => '0')`) as its name. Offered only when every use of the register and of the constants fits an enumeration: assignments, `case` and `with .. select` choices, `=` and `/=`, sensitivity lists. A slice, a conversion, a port map or a constant of another file leaves the finding without a fix.

### `sema/static-condition`

A condition or assertion compares constants, so its value is known before simulation.

Only comparisons of integer constants with one named constant at least; comparisons of literals only are [`sema/constant-condition`](#semaconstant-condition)'s.

### `sema/superfluous-reset`

A signal is reset but never assigned on the clock edge.

Signals assigned elsewhere too are left to [`sema/multiple-drivers`](#semamultiple-drivers).

Fix (unsafe): removes the assignment in the reset branch. The signal then keeps its initial value.

### `sema/type-use`

An access, file or protected type is used where the language allows none: a constant, a signal, an attribute, the elements of a file.

A constant, a generic, a signal, a port or an attribute cannot be of an access, a file or a protected type, nor of a record or an array that holds one. The elements of a file type cannot be either, nor of a multidimensional array type, an access type cannot designate a file type, and before VHDL-2019 a record or an array has no element of a file type.

### `sema/unconstrained-integer`

A signal or port of RTL code is an integer without a range, which synthesis makes 32 bits wide.

Generics, constants, loop parameters and testbenches are not checked.

### `sema/unneeded-others`

A `case` has `when others` though its choices cover every value.

Only enumeration selectors. Many guidelines want `when others` in every `case`, so the rule is off in both presets.

Fix (unsafe): removes the `when others` alternative.

### `sema/unregistered-output`

An output port is driven by combinational logic rather than a register. `info` in `strict`.

Testbenches are not checked.

### `sema/unsafe-fsm`

A state machine has no safe encoding attribute. `info` in `strict`.

The state register is of an enumeration type of the project with more than two values, and no safe-state or encoding attribute (`fsm_safe_state`, `safe_state`, `syn_encoding`, `fsm_encoding`, `enum_encoding`) is in the file or in the file of the type. A `when others` branch that does more than `null` (a hand-written recovery, such as `when others => state <= idle;`) counts as safe.

In an editor, a quick fix adds the attribute the project's FPGA vendor reads, told by its
vendor files (the part or family they name, else their kind: `.xdc` is AMD, `.qsf` Intel,
`.lpf` Lattice, `.cst` Gowin...): `fsm_safe_state` = `"reset_state"` on the signal for
AMD Vivado, `syn_encoding` = `"safe"` on the type for Intel, Lattice, Microchip and Gowin
synthesis. With no vendor told, both are offered. When the type is in a package, its
attribute goes in the package file (Notepad++ only edits the open file, so offers the
Vivado one alone there).

### `sema/wait-in-sensitized-process`

A process with a sensitivity list contains a `wait`.

## `project`

### `project/library-conflict`

The library sources of the project disagree about the library of a file: two tool files
(a VUnit `run.py`, a Vivado or Quartus project...), `vhdl_ls.toml` or the code itself (a
`lib.unit` reference that can only mean this file) put it in different libraries. vfl
picks the opinion that leaves the fewest unresolved library references around the file,
or all of them together when that is what resolves them, and reports here what each
source said and what it chose. `[project.libraries]` in `vfl.toml` is never questioned:
list the file there to settle it. See
[Merging library sources](design.md#merging-library-sources).

```text
rtl/pkg.vhd:1:1: info[project/library-conflict] Library sources disagree: build.tcl and
`good.pkg` in tb/tb.vhd say `good`; old.tcl says `stale`. vfl uses `good` (0 unresolved
references against at least 3). Choose in [project.libraries] of vfl.toml.
```

The same finding is shown where what vfl set aside is written, so it can be fixed there:
on the entry of a vendor file (`.qsf`, `.qip`, `.tcl`...) that names the file, and on a
`lib.unit` reference that puts it in a library vfl did not take.

```text
old.tcl:1:24: info[project/library-conflict] This entry puts rtl/pkg.vhd in `stale`, but
vfl uses `good` (see project/library-conflict on that file).
```

### `project/constant-port`

Across the whole project, every instance of an entity associates an input port with the
same constant (by name, with a literal or an aggregate), at least twice: the logic that
handles the port's other values is dead, and the interface is wider than it needs to be.

```vhdl
u0 : entity work.filt port map (bypass => '0', ...);
u1 : entity work.filt port map (bypass => '0', ...);   -- `bypass` is '0' everywhere
```

Reported at the port's declaration. Positional associations and ports left to their default
are not counted. An instance in a Verilog or SystemVerilog module counts too: one that
connects the port to something other than that constant clears the finding. The rule reads every instance of the project, once per lint run, and only
when it is on: off in `recommended`, `info` in `strict`.

### `project/layering`

Dependency rules between directories: the files under a path pattern must not use some
libraries or packages (`library` and `use` clauses), nor instantiate units of some libraries
or from some paths. It keeps test and simulation code out of RTL, like the import boundaries
of other languages.

```toml
[lint.rules]
"project/layering" = { level = "error", deny = { "rtl/**" = ["uvvm_*", "osvvm", "std.textio", "tb/**"] } }
```

Entries without `/` are globs on library names and `library.package` (`std.textio`,
`uvvm_*`); entries with `/` are globs on the path of the instantiated unit's file. Paths are
relative to the project root. Off until configured.

### `project/encrypted-file`

A file contains encrypted (IEEE 1735) code, which is not checked.

Reported once per file, on the first `protect` directive or comment.

## `verilog`

These rules apply to Verilog and SystemVerilog files only. A block is clocked when its event
control has an edge (`always @(posedge clk)`, `always_ff`), combinational when it has none
(`always @*`, `always @(a or b)`, `always_comb`).

### `verilog/blocking-in-clocked`

A clocked block assigns a signal with `=`. Other blocks reading the signal on the same edge
then see the new value or the old one depending on the order the simulator runs the blocks,
and simulation stops matching the flip-flops synthesis builds. A temporary is not reported:
a variable declared in the block, or one nothing outside the block reads.

```verilog
always @(posedge clk) q = d;    // blocking assignment to `q` in a clocked `always` block; use `<=`
```

Fix (unsafe): replaces `=` with `<=`. It changes behavior when the block reads the signal
after assigning it.

### `verilog/nonblocking-in-combinational`

A combinational block assigns with `<=`. The block does not see its own assignments until it
runs again, so a value read after being assigned is stale, and simulation can loop through
extra delta cycles. An assignment with a delay or an event before its value
(`y <= #5 a;`) is not reported: it models a wire that delays every change, which `=`
would not.

Fix (unsafe): replaces `<=` with `=`.

### `verilog/mixed-assignments`

A variable is assigned with `=` in one place and with `<=` in another. The two kinds take
effect at different times of a time step, so which value a reader sees depends on the order
the simulator runs the blocks. A variable declared in a block or a function, and the
alternatives of an `if` or `case` generate, which never coexist, are not reported.

```verilog
always @(posedge clk) q <= d;
always @(posedge clk) if (clear) q = 1'b0;   // `q` is assigned with both `=` and `<=`
```

### `verilog/multiple-drivers`

A variable is assigned by two `always` blocks, or by a block and a continuous assignment.
Synthesis cannot build it, and simulation keeps whichever assignment ran last. A `wire`, a
`uwire` or an output port driven by two continuous assignments (or by one and the value of
its declaration) is reported too, as the drivers fight; a `tri`, `wand` or `wor` net, an
`inout` port and a net with a driver that can be `z` are meant to have several. Assignments
to different bits (`q[0]` in one, `q[1]` in another) are not reported; assignments to
constant bit ranges that overlap (`q[3:0]` and `q[2]`) are. `initial` blocks are not
drivers, nor are the alternatives of an `if` or `case` generate, which never coexist. What
an instance drives through its output ports is not counted.

### `verilog/implicit-net`

A name nothing declares is connected to a port (`and g (n, a, b)`, `.y(n)`) or assigned by
a continuous assignment. Verilog declares it as an implicit 1-bit wire, so a typo or a
missing declaration of a vector goes unnoticed. Not reported under
`` `default_nettype none ``, where such a name is an error that
[`sema/unresolved-name`](#semaunresolved-name) reports.

### `verilog/unknown-module`

An instance names a module that no file of the project declares: no Verilog module,
interface, program or primitive, and no VHDL entity. Its connections cannot be checked, and
what it drives or reads is unknown. The cells of the bundled vendor libraries (`IBUF`,
`FDRE`) are known, and so are the usual Xilinx, Intel and Lattice primitives by name
(`MMCME4_BASE`, `altsyncram`, `SB_PLL40_CORE`). Nothing is reported for a name that an
included file that is not found, a macro or code an `` `ifdef `` leaves out may declare.
`info` in `recommended`, as a project often leaves the cells of its technology library out
of the files vfl reads.

A VHDL entity of the name does not count when the instance names ports or parameters and
none of them is one of the entity's: the instance is taken to be of another module of that
name, and the message says so. A typo in the only port an instance names reads the same.

```verilog
fifo_sync u_fifo (.clk(clk));   // no file of the project declares the module `fifo_sync`
```

### `verilog/unused-type`

A `typedef` of a module is named nowhere in it. An enumeration one of whose names is used
is not reported, nor is a type with `unused` in its name, a type of a package or an
interface (other files may use it), or a type of a module that includes a file in its body
or has a macro that is not expanded where a declaration goes: either may name the type.

Fix (unsafe): removes the `typedef`, with its lines.

### `verilog/unconnected-input`

An instance of a module of the project leaves an input port unconnected: the port is not
named, or is named with nothing (`.en()`). An input port with a default value is not
reported, nor is an instance connected with `.*`. Verilog allows unconnected inputs, and the
input floats (`z`), hence `off` in `recommended`.

```verilog
leaf u2 (.d(d), .q(q2));    // input port `en` of `leaf` is not connected
```

### `verilog/default-nettype`

A file declares a module without `` `default_nettype none `` in effect, so a name nothing
declares becomes an implicit wire instead of an error. Each such module is reported, at its
keyword. The directive is in effect from where it appears to the next `` `default_nettype ``.

Fix (unsafe): adds `` `default_nettype none `` on the line before the module. A name the code leaves undeclared no longer compiles.

### `verilog/missing-include`

An `` `include `` names a file that is not in the directory of the including file, not in
the `include_dirs` of [`[verilog]`](configuration.md#verilog), and not a file of the project
whose path ends with the name written. The macros and declarations
of that file are unknown, so macro uses may be reported as undefined
([`verilog/undefined-macro`](#verilogundefined-macro)) and the names of the modules of the
file are not checked ([`verilog/unchecked-names`](#verilogunchecked-names)). A missing file
included by an included file is reported at the `` `include `` of the linted file.

### `verilog/undefined-macro`

A macro is used that nothing defines: no `` `define `` before the use, in the file or in a
file it includes, and no entry of `defines` or `define_files` under
[`[verilog]`](configuration.md#verilog). The use is parsed where it stands, as an expression,
an item or a statement, and what it stands for is not checked. A project whose macros come
from the command line of its tools, or from a file every file is compiled after, lists them
in `defines` or `define_files`; when another file of the project defines the macro, the
message names that file. A macro used in the body of another macro is reported at the use
of the latter. Nothing is reported in a file that another file of the project includes, as
its macros may come from that file.

### `verilog/unchecked-names`

The names of a module are not checked, because a name might come from something vfl cannot
see: a package the module imports that no file of the project declares, a file it includes
that is not found, or a macro nothing defines used where a declaration goes. In such a module
[`sema/unresolved-name`](#semaunresolved-name) and
[`verilog/implicit-net`](#verilogimplicit-net) stay silent; this finding says so once per
module, at the cause, and `vfl lint` ends with the number of such modules. The unused, unread
and undriven checks still run there, as what the module declares itself is known: see
[the table of the shared rules](#verilog-and-systemverilog) for where they do not.

### `verilog/case-default`

A `case` in a combinational block has no `default` item and does not list every value of
its selector. The block keeps the previous value for the missing values, a latch (see
[`sema/inferred-latch`](#semainferred-latch)), unless everything it assigns is assigned
before the `case`. A `case` is taken as complete when it is `unique` or `priority`, has a
`full_case` synthesis directive (`(* full_case *)` or `// synopsys full_case`), lists every
member of an enumeration, or lists every value of a selector of up to 12 bits.

### `verilog/casex`

A `casex` statement. It takes an `x` or a `z` as matching anything, in its items and in its
selector alike: a selector that is unknown in simulation takes the first item, and the
simulation shows a value the hardware may not have. `casez` with `?` in the items says the
same and only `z` is a wildcard; SystemVerilog has `case (...) inside`.

Fix (unsafe): writes `casez`, with the `x` digits of the items written `?`. The items match as before; an unknown selector no longer matches.

### `verilog/defparam`

A `defparam` statement. It sets a parameter of an instance from somewhere else, so the
instance does not show its own configuration, and the standard lists it for removal. Give
the value in the instance: `fifo #(.DEPTH(16)) u_fifo (...)`.

### `verilog/empty-statement`

A `;` on its own among the statements of a `begin` ... `end` block, as in `y = a;;`. It is
an empty statement and changes nothing, but it is often what is left of an edit. The `;`
after a macro use is not reported, as the macro may be the whole statement, and neither is
the one that stands for the body of an `if` or a loop. The fix removes it, with its line
when it is alone on it.

## `style`

These rules look at one file's text and syntax tree (`style/identifier-case` and
`style/shared-variable` also at what its names resolve to).

### `style/no-buffer-ports`

A port has mode `buffer`. Since VHDL-2008, ports of mode `out` can be read, and earlier code
can use an internal signal; `buffer` ports complicate connections in older tools.

Fix (unsafe), with `standard = "2008"` or later: changes the mode to `out`. It is unsafe
because the port's actual in each instantiation must then be a signal that is not also
driven elsewhere.

### `style/no-std-logic-arith`

A use clause names one of the Synopsys packages `std_logic_arith`, `std_logic_unsigned` or
`std_logic_signed`, which are not standard and conflict with `ieee.numeric_std`. Use
`numeric_std` (and `numeric_std_unsigned` in VHDL-2008).

Fix (unsafe): names `numeric_std` instead, or `numeric_std_unsigned` for
`std_logic_unsigned` with `standard = "2008"` or later. It is unsafe because arithmetic
written for the Synopsys packages may then need conversions.

### `style/line-length`

A line is longer than `max` columns. Columns are counted as displayed: wide characters
(Chinese, Japanese, Korean) take two, as in the formatter's `max_width`. Off in `recommended`.

| Option | Type | Default |
|--------|------|---------|
| `max` | integer | `120` |

```toml
"style/line-length" = { max = 100 }
```

This limit is separate from the formatter's `format.max_width` (also 120 by default), which
is where the formatter starts breaking lines.

### `style/trailing-whitespace`

A line ends with spaces or tabs. Fix (safe): removes them. `vfl fmt` removes them too.
The lines inside a multi-line block comment (`/* */`) are not checked: their blanks are part
of the comment, which `vfl fmt` keeps as written.

### `style/tabs`

A line's indentation contains a tab. `vfl fmt` with `format.use_tabs = false` (the default)
re-indents with spaces.

Fix (safe): replaces the indentation with spaces, a tab reaching the next multiple of
`format.indent` columns.

### `style/case-others`

A `case` statement has no `when others` alternative. The choices must still cover every
value, but a `when others` keeps the statement complete when the selector's type grows, and
makes the default explicit. Reported at `case`. The fix adds `when others` before `end case`,
which is legal even when the other choices cover every value (safe). In a clocked process
with a reset (`rst`, `nreset`, ...) it repeats the reset's statements, so an unexpected value
goes back to the reset state; otherwise its body is `null`. `warn` in
both presets. A `case` that [`sema/incomplete-case`](#semaincomplete-case) reports is not
reported again, so a safe fix cannot hide that error.

### `style/process-label`

A process has no label. Labels name processes in simulators and synthesis reports.

Fix (safe): adds a label named after the first signal the process assigns (`count_proc`), or `process_<line>`, with `_` added while the file uses the name.

### `style/positional-association`

A component or entity instantiation maps ports or generics by position:
`port map (clk, open, o)`. Named association (`clk => clk`) survives changes to the
entity's port order.

Fix (safe): names the formals of the positional associations, from the instantiated entity
or component when it is in the project.

### `style/clock-edge`

A clock edge is tested as `clk'event and clk = '1'` (or `= '0'`, in either order) instead
of `rising_edge(clk)` / `falling_edge(clk)`.

Fix (unsafe): replaces the expression with `rising_edge(clk)` or `falling_edge(clk)`. It is
unsafe because `rising_edge` also excludes transitions from `'X'` or `'L'`, which changes
simulation for those values.

### `style/file-name`

A file's name, without its extension, differs from the name of every primary unit it
declares (entity, package, context, configuration, package instantiation). The comparison
ignores case. The finding suggests the name of the first unit, with the file's extension:
`expected top.vhd`.

### `style/identifier-case`

A name is written with another case than its declaration: `clk` declared as `Clk`. VHDL
ignores the case of identifiers, so the code works, but readers and searches see two
names.

Fix (safe): writes the name as declared. Names declared in `std` and `ieee` (`STD_LOGIC`)
are only checked with the `libraries` option; extended identifiers (`\Name\`) are never.
This rule compares uses with their declaration; [`naming/*`](#naming) rules check the
declarations themselves, and the formatter's `identifier_case` can rewrite every name in one
case, so the two do not overlap.

| Option | Type | Default |
|--------|------|---------|
| `libraries` | boolean | `false` |

### `style/boolean-comparison`

A boolean is compared with `true` or `false`: `if valid = true`, `if done /= false`. The
boolean is already the condition.

Fix (safe): `x = true` and `x /= false` become `x`; `x = false` and `x /= true` become
`not x`.

### `style/magic-number`

An integer literal is written in a statement instead of a named constant: `count <= count +
7;`. Literals in declarations (constants, generics' defaults, signals and their
constraints, types), in generic maps and in physical literals (`10 ns`) are not reported,
nor are the numbers of the `allow` option. Off in every preset; setting options turns it on
at `warn`.

| Option | Type | Default |
|--------|------|---------|
| `allow` | array of integers | `[0, 1, 2]` |

```toml
"style/magic-number" = { allow = [0, 1, 2, 8] }
```

### `style/file-header`

The comments before the first token of a file do not match the `pattern` option, a regular
expression ([Rust `regex` syntax](https://docs.rs/regex/latest/regex/#syntax)) that must
match part of them; anchor it with `\A` to require it at the very top. Off in every preset;
setting `pattern` turns it on at `warn`. Without `pattern`, the rule reports a configuration
warning.

| Option | Type | Default |
|--------|------|---------|
| `pattern` | string | none |

```toml
"style/file-header" = { pattern = '\A-- Copyright \(c\) 20[0-9]{2} Example Corp' }
```

### `style/one-unit-per-file`

A file declares more than one primary unit (entity, package, context, configuration,
package instantiation). Each primary unit after the first is reported. An architecture or a
package body in the file of its entity or package is fine.

### `style/generic-default`

A generic of an entity or a component has no default value, so every instantiation must
associate it. Generic types, subprograms and packages are not checked. `info` in `strict`.

### `style/port-order`

A clock or reset port of an entity comes after another port. Clocks and resets are
recognized by name, with the patterns of `[generate]`
([`clock_pattern` and `reset_pattern`](configuration.md#generate)) unless the options set
others. `info` in `strict`.

| Option | Type | Default |
|--------|------|---------|
| `clocks` | string (regular expression) | `[generate] clock_pattern` |
| `resets` | string (regular expression) | `[generate] reset_pattern` |

### `style/process-all`

In VHDL-2008 and later, a combinational process (no `wait`, no clock edge) lists the signals
of its sensitivity list instead of using `process (all)`, which cannot leave one out. `info`
in `strict`.

Fix (unsafe): replaces the list with `all`. It changes simulation when the list leaves out
a signal the process reads (see [`sema/sensitivity-list`](#semasensitivity-list)).

### `style/shared-variable`

A shared variable is declared. Shared variables of a type that is not protected are not
allowed since VHDL-2002 and race in simulation; those of a protected type are reported only
with the `protected` option.

| Option | Type | Default |
|--------|------|---------|
| `protected` | boolean | `false` |

## `doc`

Comments checked against the code they describe.

### `doc/stale-reference`

Comments that no longer match the code: a header line before the first unit that names a
file (`-- File: uart_rx.vhd`) other than this one, or a unit (`-- Entity: uart_rx`) the file
does not declare, usually a copy left unchanged or a rename; and a
[`@verifies`](spec.md) comment naming a requirement no `@req` comment of the project
defines, in a VHDL file or in a comment of a Verilog one. The tags are those of
`[doc.spec]`.

```vhdl
-- File: uart_rx.vhd       (in uart_tx.vhd)
-- @verifies UART-9        (no "-- @req UART-9" anywhere)
```

`info` in `recommended`, `warn` in `strict`.

Fix (safe, header lines): writes the name of the file, with or without its extension as written, or of the first unit of the file.

### `style/association-order`

Named associations are not in the order of the declarations. `info` in `strict`.

Fix (safe, when every association is named): puts the associations in the order of the declarations, keeping the layout of the list.

### `style/deprecated-package`

A use clause names a deprecated or non-IEEE package of the `ieee` library, or one of a later standard.

`std_logic_textio` (deprecated by VHDL-2008), `std_logic_misc`, and the VHDL-2008 packages (`numeric_std_unsigned`, `fixed_pkg`, `float_pkg`, …) before VHDL-2008. `std_logic_arith` and its siblings are [`style/no-std-logic-arith`](#styleno-std-logic-arith)'s.

Fix (safe, `std_logic_textio` only): removes it from the use clause, or the whole clause.

### `style/literal-form`

An integer literal has a negative exponent, or a range is in parentheses.

`1e-3` is not an integer literal; `(0 to 7)` where a range is expected is an aggregate in some tools.

Fix: removes the parentheses around a range (safe), or writes the literal as a real one, `1.0e-3` (unsafe: its type changes).

### `style/missing-label`

A statement of a kind the `statements` option lists has no label. `info` in `strict`.

| Option | Type | Default |
|--------|------|---------|
| `statements` | list of `"loop"`, `"if"`, `"case"` | `["loop"]` |

Fix (safe): adds a label: `i_loop` for `for i in`, `state_case` for `case state is`, otherwise the statement and its line (`if_14`), with `_` added while the file uses the name.

### `style/multiple-declarations`

A declaration declares several objects. `info` in `strict`.

For example `signal a, b : bit;`.

Fix (safe): writes one declaration per name, each on its own line.

### `style/nested-comment`

A block comment contains `/*`.

### `style/nesting-depth`

Statements are nested deeper than `max` (5). `warn` in `strict`.

| Option | Type | Default |
|--------|------|---------|
| `max` | integer | `5` |

### `style/operator-precedence`

An operator's precedence differs from what the expression suggests: `not a = b`, `a sll n + 1`.

`not a = b` is `(not a) = b`; `a sll n + 1` is `a sll (n + 1)`.

Fix (safe): adds the parentheses that show what the expression already computes: `(not a) = b`, `a sll (n + 1)`.

### `style/prohibited`

The code uses a keyword, operator, attribute or pragma the `prohibited` options list.

Nothing is prohibited until the options list it, so the rule is off in both presets.

| Option | Type | Default |
|--------|------|---------|
| `keywords` | list of strings | `[]` |
| `operators` | list of strings | `[]` |
| `attributes` | list of strings (without `'`) | `[]` |
| `pragmas` | list of strings | `[]` |

### `style/range-direction`

A vector's range goes in the other direction than the project's (`downto` by default). `info` in `strict`.

| Option | Type | Default |
|--------|------|---------|
| `direction` | `"to"` or `"downto"` | `"downto"` |

Fix (unsafe): writes the range the other way, `7 downto 0` for `0 to 7`. The bits are numbered the other way, so literals, slices and indexes of the object change meaning.

### `style/reserved-word`

A name is a reserved word of a later VHDL standard, or an entity or port name is a SystemVerilog keyword.

### `style/secondary-unit-file`

An architecture or package body is away from its primary unit, in a file whose name does not name it. `info` in `strict`.

`alu_rtl.vhd` names the entity `alu` and is not reported.

### `style/unknown-pragma`

A `-- synthesis` or `-- pragma` comment has a directive tools do not know.

Comments starting with `pragma`, `synthesis`, `synopsys`, `rtl_synthesis`, `exemplar` or `cadence` are checked; a word that looks like a directive (with `_`, or ending in `on` or `off`) and is not one of the Synopsys, Cadence and vendor directives is reported, with the nearest known one.

Fix (unsafe, when a known directive is one or two letters away): writes that directive. Tools then act on it.

### `style/unneeded-library`

A library clause names `work` or `std`, or a library nothing uses.

Fix (safe): removes the name, or the whole clause.

## `vendor`

These rules check the files FPGA tools read besides the HDL: Quartus settings (`.qsf`) and
IP file lists (`.qip`), timing constraints (`.sdc`, as Quartus, Vivado, Libero, Radiant,
Gowin and Efinity read them), Vivado constraints (`.xdc`), Tcl build scripts (`.tcl`),
Microchip Libero and Lattice Radiant physical constraints (`.pdc`, `.ldc`), Lattice Diamond
preferences (`.lpf`) and Gowin physical constraints (`.cst`). `vfl lint` checks the
vendor files under the paths it is given, and the language server those open in the editor.
Each file is checked on its own, from its text: nothing is run, and what a command builds at
run time (a path from an unknown variable, a `[glob]`) is not checked.

Suppressions are written in comments: `# vfl-ignore vendor/pin-conflict` on a line of
its own or after `;` at the end of a command (`set_location_assignment PIN_A1 -to a ;#
vfl-ignore`), or `// vfl-ignore vendor/pin-conflict` in a `.lpf` or a `.cst`.

### `vendor/syntax`

A brace, quote or bracket is not closed, or characters follow a closing brace or quote
(`{a}b`). Tcl reads the rest of the file as part of the open word, so everything after it is
lost to the tool. In a `.lpf` or a `.cst`, a quote is not closed on its line, or a statement
lacks its `;`, which joins it to the next.

### `vendor/unknown-command`

A command is not known, and is one or two letters away from one that is: in a `.qsf` or a
`.qip`, the Quartus settings commands and Tcl's own; in a `.sdc` or a `.xdc`, the SDC
commands with their Quartus and Vivado extensions; in a `.pdc` or a `.ldc`, the Libero and
Radiant constraint commands (`set_io`, `set_iobank`, `ldc_set_location`, `ldc_set_port`,
...) and the SDC ones; in a `.lpf` or a `.cst`, the statements (`LOCATE`, `IOBUF`,
`FREQUENCY`, `IO_LOC`, `IO_PORT`, ...). Commands the file defines with `proc` are known.

```tcl
set_global_assignmnt -name FAMILY "Cyclone V"   # did you mean `set_global_assignment`?
create_clok -period 10 [get_ports clk]           # did you mean `create_clock`?
```

Tcl scripts (`.tcl`) may call any command their tool defines, so they are checked only with
the `strict` option, which also reports the unknown commands that are not near misses.

| Option | Type | Default |
|--------|------|---------|
| `strict` | boolean | `false` |

Fix (unsafe, when a known command is close): writes that command.

### `vendor/unknown-option`

A command is passed an option it does not take, such as `-nmae` for `-name`. Checked for the
Quartus assignment commands and the main SDC commands (`create_clock`,
`create_generated_clock`, `set_false_path`, `set_multicycle_path`, `set_max_delay`,
`set_min_delay`, `set_input_delay`, `set_output_delay`, `set_clock_groups`,
`set_clock_uncertainty`); the tool would stop on it.

Fix (unsafe, when a known option is close): writes that option.

### `vendor/misspelled-name`

A Quartus assignment name (`-name`) or a Vivado property name (`set_property`) is not known,
and is one or two letters away from one that is. Names that are not near a known one are
left alone, since every tool version adds some.

```tcl
set_global_assignment -name VHLD_INPUT_VERSION VHDL_2008   # did you mean `VHDL_INPUT_VERSION`?
set_property IOSTANDRD LVCMOS33 [get_ports led]           # did you mean `IOSTANDARD`?
```

The attributes of `IOBUF` in a `.lpf` and of `IO_PORT` in a `.cst` are checked the same way
(`PULLMODE=UP` in a `.cst`: did you mean `PULL_MODE`?).

Fix (unsafe): writes the name it is close to. The tool then applies the assignment.

### `vendor/missing-argument`

A command lacks what it needs: `-name` or a value of an assignment, the location or `-to` of
`set_location_assignment`, the value of an option at the end of the line, `-period` of
`create_clock`, a delay or ports of `set_input_delay`, a `-group` of `set_clock_groups`, a
property, value and objects of `set_property`, `-iobuf` of `ldc_set_port`, the object and
site of `LOCATE`, the port and pin of `IO_LOC`. `set_false_path` without `-from`, `-to` or
`-through` is reported too: it cuts every path of the design.

### `vendor/missing-file`

A file a vendor file names does not exist: a source, IP, constraints or script file of a
Quartus assignment (`VHDL_FILE`, `VERILOG_FILE`, `QIP_FILE`, `SDC_FILE`, `IP_FILE`, ...), a
`source`d script, or a file a Vivado script reads (`read_vhdl`, `read_verilog`, `read_xdc`,
`add_files`, ...). Variables the file sets, `$::quartus(qip_path)`, `[info script]` and the
`file` commands are followed. A relative path is looked for next to the file and from the
project root, and for a `.qip`, `.sdc` or `.tcl` in the directories above it too. Since
build flows often run the tool in a directory below the file, `../x` is also looked for as
`x`.

### `vendor/duplicate-assignment`

The same assignment is made twice at the top level of a file: a Quartus global or instance
assignment with the same name, target and section, a pin location of the same port (also
`set_io -pinname`, `ldc_set_location -site`, `LOCATE COMP ... SITE` and `IO_LOC`), a Vivado
property of the same objects, an `IOBUF` or `IO_PORT` attribute of the same port, or a clock
of the same name (without `-add`). The second
usually overrides the first by mistake. Assignments that take several values (source files,
`SEARCH_PATH`, `VERILOG_MACRO`, ...) are reported only when the value repeats too.
Assignments inside `if` or `proc` bodies are not compared.

Fix (safe, when both set the same value): removes the repeated command and its line.

### `vendor/pin-conflict`

One pin is assigned to two ports: `set_location_assignment PIN_A1` in a `.qsf`,
`PACKAGE_PIN` in a `.xdc`, `set_io -pinname` or `ldc_set_location -site` in a `.pdc`,
`LOCATE COMP ... SITE` in a `.lpf`, or `IO_LOC` in a `.cst`. The fitter rejects it. With
the project's analysis, only ports the design has are compared: board files often give one
pin several names (a bus bit and a single signal), of which a design uses one, and the tools
ignore the assignments of ports the design does not have.

### `vendor/unknown-port`

A pin assignment, an I/O setting (`set_io`, `IOBUF PORT`, `IO_PORT`) or a `[get_ports ...]`
names a port that the design does not have, often
after a port was renamed. In a `.qsf`, the ports are those of `TOP_LEVEL_ENTITY`; elsewhere,
those of any entity or module of the project. Bits (`data[3]`) count as their port, and
patterns (`data[*]`, `-regexp`, `-filter`) are not checked. The rule needs the project's
analysis: the language server and `vfl lint` have it. It is a note in the `recommended`
preset because board files often place every pin of the board whatever the design uses
(the tool ignores those assignments with a warning).

### `vendor/inference`

HDL that keeps the target FPGA from inferring its dedicated blocks, which today shows up
minutes later in the synthesis report:

- a memory (an array of vectors, 16 words and 1024 bits or more) assigned in the reset branch of a clocked
  process: block RAM contents cannot be reset, so it becomes flip-flops (checked for any
  family);
- a memory written on a clock edge and read without one (`q <= mem(addr)` outside the
  clocked process), larger than what the family builds from LUTs: block RAM reads on a clock
  edge;
- a multiplication of two non-constant operands wider than one DSP block of the family
  (25 x 18 on AMD 7 series, 27 x 18 on UltraScale, 27 x 27 on Intel Cyclone V and newer,
  18 x 18 on Lattice, Microchip and Gowin; an `unsigned` operand needs one more bit);
- on AMD, a shift register of more than 4 stages (`sr <= sr(14 downto 0) & d`) with a
  reset: SRLs have no reset. Shorter ones are synchronizers, which belong in flip-flops.

```vhdl
if rst = '1' then
  mem <= (others => (others => '0'));   -- 1024 x 16 bits in flip-flops, not a block RAM
```

The family comes from the `family` option (a family or a part: `artix7`,
`xc7a35tcpg236-1`, `Cyclone V`, `5CSEMA5F31C6`, `LFE5U-85F`, `MPF300T`, `GW1NR-9`), or else
from the project's vendor files: `set_global_assignment -name FAMILY` or `DEVICE` in a
`.qsf`, `-part` or `set_property PART` in a Vivado `.tcl`, the part of an `.xpr`, a Lattice
`.ldf` or a Gowin project. Without one, only memory resets are checked.

| Option | Type | Default |
|--------|------|---------|
| `family` | string | from the vendor files |

`warn` in every preset. Testbenches are skipped. Computed on demand.

## `naming`

One rule per kind of declaration, `naming/<kind>`. They are off in every preset; setting
options turns a rule on at `warn`.

| Rule | Applies to |
|------|-----------|
| `naming/entity` | entities |
| `naming/architecture` | architectures |
| `naming/package` | packages (and package instantiations) |
| `naming/component` | components |
| `naming/signal` | signals |
| `naming/variable` | variables |
| `naming/constant` | constants |
| `naming/generic` | generics |
| `naming/port` | ports of every mode |
| `naming/input-port` | ports of mode `in` |
| `naming/output-port` | ports of mode `out` or `buffer` |
| `naming/inout-port` | ports of mode `inout` |
| `naming/type` | types |
| `naming/subtype` | subtypes |
| `naming/function` | functions |
| `naming/procedure` | procedures |
| `naming/alias` | aliases |
| `naming/process` | process labels |
| `naming/instance` | instance labels |
| `naming/generate` | generate statement labels |
| `naming/module` | Verilog modules, interfaces and programs |
| `naming/parameter` | Verilog parameters |
| `naming/task` | Verilog tasks |
| `naming/interface` | Verilog interfaces (`naming/module` when not set) |
| `naming/enum-member` | Verilog names of an `enum` |
| `naming/genvar` | Verilog genvars |
| `naming/modport` | Verilog modports |
| `naming/macro` | Verilog macros (`` `define ``) |

Options, all optional:

| Option | Type | Meaning |
|--------|------|---------|
| `prefix` | string | The name must start with this (compared without case). |
| `suffix` | string | The name must end with this (compared without case). |
| `case` | string | The case of the name between the prefix and the suffix: `"snake"` or `"lower"` (no upper-case letters), `"upper"` (no lower-case letters), `"pascal"` (starts upper-case, no `_`), `"camel"` (starts lower-case, no `_`), or `"any"`. |
| `pattern` | string | A regular expression ([Rust `regex` syntax](https://docs.rs/regex/latest/regex/#syntax)) the whole name must match. |

```toml
[lint.rules]
"naming/signal"      = { prefix = "s_", case = "snake" }
"naming/constant"    = { prefix = "C_", case = "upper" }
"naming/type"        = { suffix = "_t" }
"naming/input-port"  = { suffix = "_i" }
"naming/output-port" = { suffix = "_o" }
"naming/instance"    = { pattern = "(u|i)_[a-z0-9_]+" }
```

```vhdl
signal valid : std_logic;   -- signal `valid` should start with `s_`
```

The checks run in the order `prefix`, `suffix`, `case`, `pattern`, and a declaration gets at
most one finding: the first problem found. A port is checked against `naming/port` first,
then against the rule for its mode, so both can be used together. Extended identifiers
(`\name\`) are not checked. A rule with an invalid option (an unknown `case`, a pattern
that does not compile) is reported as a configuration warning and skipped.

In an editor, a quick fix renames the declaration everywhere to a name that follows every
convention that applies to it: the prefixes and suffixes added, the rest of the name in the
convention's case (`dataValid` becomes `s_data_valid` for `{ prefix = "s_", case =
"snake" }`). There is none when no such name matches the `pattern`, or when the new name
would clash with another declaration.

## Verilog and SystemVerilog

With `[verilog]` `mode = "full"` (see [configuration.md](configuration.md#verilog)),
Verilog and SystemVerilog files are linted with the [`verilog/*`](#verilog) rules and these
shared ones:

Macros are expanded before the rules run, so the code a macro makes is checked like code
written out. A finding in that code is reported at the macro use, once however many times
the macro body has it, and has no fix. A file that holds a piece of the code of the file
that includes it (a list of ports, the items of a `case`, the statements of a block, the
names of an `enum`, the items of a class) is parsed as that piece: an error in it is
reported, and the rules that need a module do not run on it.

| Rule | In Verilog |
|------|-----------|
| [`syntax/error`](#syntaxerror) | Parse errors, in the standard `[verilog]` sets for the file's extension. The rules that need the meaning of the code wait for the file to parse; an end label that names another construct (`end : other`) is reported and does not stop them. |
| [`sema/unresolved-name`](#semaunresolved-name) | A name no declaration of the module, its file, an imported package or an included file declares, under `` `default_nettype none `` (otherwise see [`verilog/implicit-net`](#verilogimplicit-net)). A name after `::` that the package does not declare (`pkg::WIDHT`, `import pkg::nope;`), a field after `.` that the `struct` or `union` does not have, a name an interface or the modport of a port does not have, and a name a labelled generate block does not declare. A port or parameter an instance names that the module or VHDL entity does not have, and more ports or parameter values connected by position than it has. Nothing is reported in a module that imports a package or includes a file the project does not have: [`verilog/unchecked-names`](#verilogunchecked-names) says so. Names reached through an instance (`u_core.state`) and the members of a class are not checked: a name that starts with an instance of any module of the project is taken to be found through the modules above the one that uses it. A module whose port or parameter list holds a macro that is not expanded may have more ports than those written, so the ports an instance names are not checked against it. |
| [`sema/no-matching-overload`](#semano-matching-overload) | A call of a function or task of the module, its file or a package with fewer or more arguments than it takes, arguments with a default value being optional. |
| [`sema/duplicate-unit`](#semaduplicate-unit) | Two modules, interfaces, programs or primitives of one library with the same name, in one file or in two, or two packages: which one an instance or an import gets depends on the order the files are compiled in. Each is reported, with where the others are. |
| [`sema/read-only-target`](#semaread-only-target) | An assignment to an input port, a parameter or `localparam`, a genvar in a procedure, or a net (`wire`) in a procedure. |
| [`sema/duplicate-declaration`](#semaduplicate-declaration) | A name declared twice in one scope. `output q; reg q;` declares one port. |
| [`sema/unused-signal`](#semaunused-signal), [`sema/unread-signal`](#semaunread-signal), [`sema/undriven-signal`](#semaundriven-signal), [`sema/unused-port`](#semaunused-port), [`sema/unused-generic`](#semaunused-generic) | Nets, variables, ports and parameters of a module. A name containing `unused` (any case) is left alone, as Verilator does: `wire unused_ok = &{a, b};`. A method called on a queue, an array or an object may change it (`q.push_back(x)`, `q.delete`), unless it is one of the built-in ones that only read (`size`, `exists`, `find`, `xor`, `unique`, the `next` of an enumeration, ...). Not reported in a module that includes a file in its body, which may use anything. A macro that is not expanded where a declaration goes silences the checks of constants, genvars, functions, tasks, types and imports only: nets, variables, ports and parameters are still reported. |
| [`sema/unused-variable`](#semaunused-variable), [`sema/unused-constant`](#semaunused-constant), [`sema/unused-subprogram`](#semaunused-subprogram), [`sema/unused-use`](#semaunused-use) | A genvar, a `localparam`, a function or task, and an `import` of a module that nothing in it uses; for a `typedef` see [`verilog/unused-type`](#verilogunused-type). Those of a package or an interface are not reported, as other files use them; with its `public` option `sema/unused-subprogram` looks for calls of a package's functions and tasks in every Verilog file. An `import` is not reported when the package is not in the project or exports what it imports. |
| [`sema/sensitivity-list`](#semasensitivity-list), [`sema/unneeded-sensitivity`](#semaunneeded-sensitivity) | The event list of a combinational `always @(...)`. |
| [`sema/inferred-latch`](#semainferred-latch) | A variable a combinational block assigns on some paths only. A `for` loop is taken to run. An `if` on parameters is decided at elaboration, so either branch counts. A `default` that assigns less than the items do is not a path of a `case` that lists every value or has a `full_case` directive. A temporary nothing outside the block reads is not reported. |
| [`sema/width-mismatch`](#semawidth-mismatch) | An assignment, or a port connection, whose sides differ in width, widths being computed from parameters. The width of a port sized by a parameter of its module (`input [W-1:0] d`) is computed with the values the instance gives, and with the defaults for the others; not for an instance a `defparam` of the module names. A connection of an array of instances (`sub u [3:0] (...)`) may have the width of the port or that of the ports of all the instances. Not reported when the value uses arithmetic, a shift, a macro or `$signed`/`$unsigned`, when a 1-bit value is extended, when a constant fits, when the target is an `integer` loop index, or for a shift register (`q <= {q, d}`). |
| [`sema/missing-reset`](#semamissing-reset), [`sema/mixed-reset`](#semamixed-reset), [`sema/reset-polarity`](#semareset-polarity) | Clocked blocks with a reset: asynchronous in the event list, synchronous as the first `if` assigning constants. |
| [`sema/fsm-unreachable-state`](#semafsm-unreachable-state), [`sema/fsm-stuck-state`](#semafsm-stuck-state) | A `case` on a variable of an enumeration, or on one whose labels are parameters (`localparam IDLE = 0`). |
| [`sema/comparison-width`](#semacomparison-width) | `==`, `!=`, `<`, `<=`, `>` or `>=` between two values of different widths, the narrower one being extended, and a comparison with a sized constant that does not fit the other side. Not reported when a side uses arithmetic, a shift or a macro, for a constant that fits, or for `===` and `!==`. |
| [`sema/index-range`](#semaindex-range) | A bit select, a part select (`[7:4]`, `[4 +: 4]`) or an index of a memory outside the declared range, or a part select that goes the other way than the declaration, bounds being computed from parameters. Not reported under an `if` or `case` generate, which may leave the select out. |
| [`sema/value-range`](#semavalue-range) | A sized literal whose digits need more bits than its size: `4'hFF`. |
| [`sema/constant-condition`](#semaconstant-condition) | An `if` or `?:` whose condition is a literal (`if (1'b0)`), and a comparison of an unsigned value with zero that is always true or false (`u >= 0`, `u < 0`). A condition that is a macro, a parameter or a generate `if` is a switch and not reported; with the `constants` option a `localparam` is. |
| [`sema/duplicate-choice`](#semaduplicate-choice) | A `case` item whose value an earlier item of the same `case` has, values being computed from parameters and `localparam`s. In a `casez`, a `casex` and a `case ... inside`, also a pattern that is never taken, because the patterns before it match every value it does (`4'b10??` after `4'b1???`); patterns that only share some values are a priority encoder and are not reported, except in a `unique` or `unique0` case, whose items may not match the same value. Patterns are sized literals of at most 64 bits and one size; names and the ranges of a set (`[1:3]`) are not compared. |
| [`sema/dont-care-compare`](#semadont-care-compare) | `==` or `!=` with a literal that has `x` or `z` bits, which is never true, and a `case` item with `x` or `z` bits (`x` bits in a `casez`), which never matches. In SystemVerilog the unsafe fix writes `==?` or `!=?`. |
| [`sema/combinational-loop`](#semacombinational-loop) | A net or variable that depends on itself through continuous assignments and combinational blocks, also directly (`assign a = a & b;`). A bit selected with a constant (`c[1]`) is followed on its own, so a chain through the bits of a vector is not a loop; part selects (`c[3:1]`) and selects with a variable are not followed. A value a block assigns and then reads is not a loop (`x = a; x = x ^ b;`). Loops through the ports of an instance are not seen. |
| [`sema/clock-domain-crossing`](#semaclock-domain-crossing) | A register of one clock read in a block clocked by another, unless it is copied into a register first (a synchronizer). Within one module: a crossing through the ports of an instance is not seen. |
| [`sema/multi-bit-synchronizer`](#semamulti-bit-synchronizer) | A vector registered on one clock and copied whole into a register of another. |
| [`sema/gated-clock`](#semagated-clock) | A clock of an `always` block that an `assign` or a block of the module makes with logic (`clk & en`, a multiplexer). A plain copy or an inversion is not reported. |
| [`sema/clock-as-data`](#semaclock-as-data) | A clock of the module read in logic. An event list, a port connection, a copy to another clock and testbench code (`initial`, blocks with delays) are not reported. |
| [`sema/mixed-clock-edges`](#semamixed-clock-edges) | A clock used with `posedge` in some blocks of a module and `negedge` in others. Blocks between `translate_off` and `translate_on` do not count. |
| [`sema/reset-source`](#semareset-source) | An asynchronous reset that an `assign` makes with logic, or that is a register of another clock. |
| [`sema/internal-tristate`](#semainternal-tristate) | A net or variable that is not a port and is assigned a value with `z` bits. |
| [`sema/init-reset-mismatch`](#semainit-reset-mismatch) | A variable declared with an initial value that its reset branch sets to another constant. A negative value is not compared, as its bits depend on a width. |
| [`sema/synthesis-delay`](#semasynthesis-delay) | A `#` delay in a module with ports. Code between `translate_off` and `translate_on`, and a module without ports (a testbench), are not reported. |
| [`sema/synthesis-initial-value`](#semasynthesis-initial-value) | A variable of a module with ports with an initial value in its declaration, or assigned in an `initial` block. |
| [`sema/synthesis-loop`](#semasynthesis-loop) | A `for`, `while`, `do` or `repeat` loop of a module with ports whose bound or condition reads a net or variable. |
| [`sema/infinite-loop`](#semainfinite-loop) | A `forever`, a `while (1)`, a `do ... while (1)`, a `for (;;)` or an `always` without an event list whose body has no delay, event control, `wait`, `fork`, `disable`, `break`, `return` or call of a task: it never lets simulation time advance. |
| [`sema/hidden-declaration`](#semahidden-declaration) | A declaration of a function, task or block with the name of one of the module or of a scope around it. |
| [`style/one-unit-per-file`](#styleone-unit-per-file) | A module, interface, program or package after the first one of a file. Nested modules are part of their module. |
| [`style/file-header`](#stylefile-header) | The comments before the first code of the file, matched against `pattern`. |
| [`style/magic-number`](#stylemagic-number) | A number in a statement, a continuous assignment or a port connection. Literals in declarations, in parameter values and in delays are not reported, nor are the numbers of `allow`. |
| [`style/case-others`](#stylecase-others) | A `case` without a `default` item. One that [`verilog/case-default`](#verilogcase-default) reports is not reported twice. The fix adds `default: ;`, except to a `unique` or `priority` case. |
| [`style/process-all`](#styleprocess-all) | A combinational `always @(a or b)`; in SystemVerilog also `always @*`. The unsafe fix writes `always_comb` in SystemVerilog files and `always @*` in Verilog files. A block with a delay, an event control or a `wait` in it is not reported, as `always_comb` may not wait, and in SystemVerilog neither is one [`sema/inferred-latch`](#semainferred-latch) reports, which is an `always_latch`. |
| [`style/nesting-depth`](#stylenesting-depth) | `if`, `case` and loop statements nested deeper than `max`. An `else if` is at the depth of its `if`. |
| [`style/multiple-declarations`](#stylemultiple-declarations) | A declaration of several nets, variables, ports, parameters or genvars: `wire a, b;`. |
| [`style/nested-comment`](#stylenested-comment) | As in VHDL-2008: a `/*` inside a block comment. |
| [`style/range-direction`](#stylerange-direction) | A packed range that counts the other way than `direction`: `[0:7]` with the default. The unpacked dimensions of a memory (`mem [0:255]`) are not reported. |
| [`style/prohibited`](#styleprohibited) | The keywords (`casex`, `defparam`, ...), operators (`===`, ...), attributes (`(* keep *)`) and pragmas (`// synopsys full_case`) the options list. |
| [`style/missing-label`](#stylemissing-label) | A generate block without a label, for the kinds `statements` lists: `loop` for a `for` generate, `if` and `case` for the others. |
| [`style/line-length`](#styleline-length), [`style/trailing-whitespace`](#styletrailing-whitespace), [`style/tabs`](#styletabs) | As in VHDL. |
| [`style/process-label`](#styleprocess-label) | An `always`, `always_comb`, `always_ff` or `always_latch` block whose `begin` has no label. |
| [`style/positional-association`](#stylepositional-association) | Ports or parameter values connected by position. Gates and primitives are positional by definition and not reported. |
| [`style/file-name`](#stylefile-name) | Compared with the modules, interfaces, programs and packages of the file. |
| [`naming/*`](#naming) | Modules (`naming/module`), interfaces (`naming/interface`, or `naming/module` when that is not set), packages, parameters (`naming/parameter`), `localparam`s (`naming/constant`), ports, nets and variables of a module (`naming/signal`) or of a block or function (`naming/variable`, also the arguments of a function or task), types, names of an `enum` (`naming/enum-member`), genvars (`naming/genvar`), modports (`naming/modport`), macros (`naming/macro`), functions, tasks (`naming/task`), instances, labels of blocks (`naming/process`) and of generate blocks (`naming/generate`). |

The other `sema/*` and `style/*` rules are VHDL only. `vfl rules` marks the rules that
apply to Verilog files, and `vfl rules --explain <rule>` prints the row above.

A Verilog module may instantiate a VHDL entity of the project: the instance is checked
against the entity's ports and generics like one of a module (names without case, widths
for `std_logic` and `std_ulogic` ports), and renaming the entity, a port or a generic in an
editor renames it in the Verilog instances too, as renaming a module, a port or a parameter
renames it in the VHDL instances.

