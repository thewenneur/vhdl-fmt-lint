//! The rules that other VHDL tools have (compilers, Sigasi, GHDL,
//! vhdl_ls, RTL linters), on small files: what each reports, what
//! it does not, its message and its fix.

use std::path::PathBuf;
use std::sync::Arc;

use vfl_config::Config;
use vfl_lint::{Diagnostic, FileSettings, apply_fixes, lint};
use vfl_sema::{Analysis, FileInput};
use vfl_syntax::{Standard, parse};

/// The findings of `files` (name, text) in `work`, with `config` (a
/// `vfl.toml`), as `file:line: rule: message`, and the diagnostics.
fn run(files: &[(&str, &str)], config: &str) -> (Vec<String>, Vec<Diagnostic>) {
    let config = Config::from_toml_str(config).unwrap();
    let parses: Vec<_> = files
        .iter()
        .map(|(_, text)| parse(text, Standard::Vhdl2008))
        .collect();
    let inputs = files
        .iter()
        .zip(&parses)
        .map(|((name, text), parse)| FileInput {
            path: PathBuf::from(name),
            text: Arc::from(*text),
            green: parse.green().clone(),
            libraries: vec!["work".into()],
        })
        .collect();
    let analysis = Analysis::new(inputs);
    let settings: Vec<FileSettings> = files
        .iter()
        .zip(&parses)
        .map(|((name, _), parse)| FileSettings {
            file: analysis.file_id(&PathBuf::from(name)).unwrap(),
            syntax_errors: parse.errors(),
            config: &config,
            verilog: None,
            root: None,
            library_conflicts: &[],
            target: None,
        })
        .collect();
    let result = lint(&analysis, &settings);
    assert!(
        result.config_errors.is_empty(),
        "{:?}",
        result.config_errors
    );
    let lines = result
        .diagnostics
        .iter()
        .map(|d| {
            let file = &analysis.files()[d.file as usize];
            let at = file.line_index.line_col(&file.text, d.range.start());
            format!(
                "{}:{}: {}: {}",
                file.path.display(),
                at.line + 1,
                d.rule,
                d.message
            )
        })
        .collect();
    (lines, result.diagnostics)
}

/// The findings of one file, `test.vhd`, with only `rules` on.
fn findings(text: &str, rules: &[&str]) -> Vec<String> {
    run(&[("test.vhd", text)], &only(rules)).0
}

/// A config with the `none` preset and `rules` at `warn`.
fn only(rules: &[&str]) -> String {
    let mut config = String::from("[lint]\npreset = \"none\"\n[lint.rules]\n");
    for rule in rules {
        config.push_str(&format!("\"{rule}\" = \"warn\"\n"));
    }
    config
}

/// `text` with the fix of its only finding of `rule` applied.
#[track_caller]
fn fixed(text: &str, rule: &str) -> String {
    let (lines, diagnostics) = run(&[("test.vhd", text)], &only(&[rule]));
    let [diagnostic] = diagnostics.as_slice() else {
        panic!("expected one finding: {lines:#?}");
    };
    apply_fixes(text, diagnostic.fix.as_ref()).0
}

/// A config with the `none` preset, `rules` at `warn` and the VHDL-93
/// standard.
fn only_93(rules: &[&str]) -> String {
    format!("[project]\nstandard = \"93\"\n{}", only(rules))
}

#[test]
fn read_only_targets() {
    let text = "entity test is
  generic (N : natural := 4);
  port (a : in bit; b : out bit);
end entity;
architecture rtl of test is
  constant C : bit := '0';
begin
  process (a)
  begin
    a <= '1';
    for i in 0 to 3 loop
      i := 2;
    end loop;
    b <= a;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/read-only-target"]),
        [
            "test.vhd:10: sema/read-only-target: `a` is an input port and cannot be assigned",
            "test.vhd:12: sema/read-only-target: `i` is a loop parameter and cannot be assigned",
        ]
    );
}

#[test]
fn assignment_kind() {
    let text = "entity test is end entity;
architecture rtl of test is
  signal s : bit;
begin
  process
    variable v : bit;
  begin
    s := '1';
    v <= '0';
    v := '1';
    s <= v;
    wait;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/assignment-kind"]),
        [
            "test.vhd:8: sema/assignment-kind: `s` is a signal: assign it with `<=`",
            "test.vhd:9: sema/assignment-kind: `v` is a variable: assign it with `:=`",
        ]
    );
    let one = "entity test is end entity;
architecture rtl of test is
  signal s : bit;
begin
  process begin s := '1'; wait; end process;
end architecture;
";
    assert!(fixed(one, "sema/assignment-kind").contains("s <= '1';"));
}

#[test]
fn misplaced_statements_and_return_values() {
    let text = "entity test is end entity;
architecture rtl of test is
  function f (x : bit) return bit is
  begin
    if x = '1' then
      return;
    end if;
    return x;
  end function;
  function g (x : bit) return bit is
  begin
  end function;
  procedure p is
  begin
    return '1';
  end procedure;
begin
  process
  begin
    exit;
    return;
    wait;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/misplaced-statement", "sema/return-value"]),
        [
            "test.vhd:6: sema/return-value: a function's `return` must give a value",
            "test.vhd:10: sema/return-value: this function has no `return` statement",
            "test.vhd:15: sema/return-value: a procedure's `return` cannot give a value",
            "test.vhd:20: sema/misplaced-statement: `exit` outside a loop",
            "test.vhd:21: sema/misplaced-statement: `return` outside a function or procedure",
        ]
    );
}

#[test]
fn component_mismatch() {
    let leaf = "entity leaf is
  generic (N : natural);
  port (a : in bit; b : out bit);
end entity;
architecture rtl of leaf is begin b <= a; end architecture;
";
    let top = "entity top is end entity;
architecture rtl of top is
  component leaf is
    port (a : in bit; b : in bit; c : out bit);
  end component;
  component other is port (a : in bit); end component;
begin
end architecture;
";
    let (lines, _) = run(
        &[("leaf.vhd", leaf), ("top.vhd", top)],
        &only(&["sema/component-mismatch"]),
    );
    assert_eq!(
        lines,
        [
            "top.vhd:3: sema/component-mismatch: component `leaf` does not match its entity: port `b` is `in` here but `out` in the entity; port `c` is not in the entity; the entity's generic `N` is missing and has no default"
        ]
    );
}

#[test]
fn processes_without_waits_and_with_waits() {
    let text = "entity test is end entity;
architecture rtl of test is
  signal s : bit;
  procedure tick is begin wait for 1 ns; end procedure;
begin
  process begin s <= not s; end process;
  process (s) begin wait for 1 ns; end process;
  process begin tick; end process;
  process begin wait; end process;
end architecture;
";
    assert_eq!(
        findings(
            text,
            &["sema/missing-wait", "sema/wait-in-sensitized-process"]
        ),
        [
            "test.vhd:6: sema/missing-wait: process without a sensitivity list or a `wait`: it loops forever at time 0",
            "test.vhd:7: sema/wait-in-sensitized-process: a process with a sensitivity list cannot contain `wait`",
        ]
    );
}

#[test]
fn hidden_declarations() {
    let text = "entity test is port (a : in bit); end entity;
architecture rtl of test is
  signal s : bit;
begin
  process (a)
    variable s : bit;
    variable a : bit;
  begin
    s := a;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/hidden-declaration"]),
        [
            "test.vhd:6: sema/hidden-declaration: variable `s` hides the signal of the same name declared at line 3",
            "test.vhd:7: sema/hidden-declaration: variable `a` hides the port of the same name declared at line 1",
        ]
    );
}

const CLOCKED: &str = "library ieee; use ieee.std_logic_1164.all;
entity test is
  port (clk, clk2, en, rst, d : in std_logic; q, q2 : out std_logic);
end entity;
";

#[test]
fn clocks_used_as_data_mixed_and_gated() {
    let text = format!(
        "{CLOCKED}architecture rtl of test is
  signal gclk, r : std_logic;
begin
  gclk <= clk and en;
  process (clk) begin
    if rising_edge(clk) then r <= d; end if;
  end process;
  process (clk) begin
    if falling_edge(clk) then q <= r and clk; end if;
  end process;
  process (gclk) begin
    if rising_edge(gclk) then q2 <= d; end if;
  end process;
end architecture;
"
    );
    assert_eq!(
        findings(
            &text,
            &[
                "sema/clock-as-data",
                "sema/mixed-clock-edges",
                "sema/gated-clock"
            ]
        ),
        [
            "test.vhd:8: sema/gated-clock: clock `gclk` is made by logic: a gated clock can glitch and skips the clock network; use a clock enable or a clock buffer",
            "test.vhd:8: sema/clock-as-data: clock `clk` is used as data: its value feeds logic instead of clocking registers",
            "test.vhd:13: sema/mixed-clock-edges: `clk` is used on its falling edge here and on its rising edge at line 10",
            "test.vhd:13: sema/clock-as-data: clock `clk` is used as data: its value feeds logic instead of clocking registers",
        ]
    );
}

#[test]
fn unconstrained_integers() {
    let text = "entity test is port (n : in natural; m : in integer range 0 to 7); end entity;
architecture rtl of test is
  signal a : integer;
  signal b : natural range 0 to 15;
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/unconstrained-integer"]),
        [
            "test.vhd:1: sema/unconstrained-integer: port `n` is an integer without a range: synthesis makes it 32 bits; give it a range",
            "test.vhd:3: sema/unconstrained-integer: signal `a` is an integer without a range: synthesis makes it 32 bits; give it a range",
        ]
    );
}

#[test]
fn reset_sources() {
    let text = format!(
        "{CLOCKED}architecture rtl of test is
  signal arst, rst2 : std_logic;
begin
  arst <= rst or en;
  process (clk) begin
    if rising_edge(clk) then rst2 <= rst; end if;
  end process;
  process (clk, arst) begin
    if arst = '1' then q <= '0'; elsif rising_edge(clk) then q <= d; end if;
  end process;
  process (clk2, rst2) begin
    if rst2 = '1' then q2 <= '0'; elsif rising_edge(clk2) then q2 <= d; end if;
  end process;
end architecture;
"
    );
    assert_eq!(
        findings(&text, &["sema/reset-source"]),
        [
            "test.vhd:13: sema/reset-source: asynchronous reset `arst` comes from logic (line 8): a glitch resets the registers",
            "test.vhd:16: sema/reset-source: asynchronous reset `rst2` is registered on `clk` but resets registers clocked by `clk2`: its release needs a reset synchronizer in that domain",
        ]
    );
}

#[test]
fn impure_uses_in_pure_functions() {
    let text = "entity test is end entity;
architecture rtl of test is
  signal s : bit;
  impure function now_s return bit is begin return s; end function;
  function f (x : bit) return bit is
    variable v : bit;
  begin
    v := x;
    return v and s and now_s;
  end function;
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/impure-function"]),
        [
            "test.vhd:9: sema/impure-function: pure function `f` uses the signal `s` declared outside it; declare it `impure`",
            "test.vhd:9: sema/impure-function: pure function `f` calls the impure function `now_s`",
        ]
    );
}

#[test]
fn circular_dependencies_and_order() {
    let a = "use work.b.all;\npackage a is constant x : integer := 1; end package;\n";
    let b = "use work.a.all;\npackage b is constant y : integer := 2; end package;\n";
    let (lines, _) = run(
        &[("a.vhd", a), ("b.vhd", b)],
        &only(&["sema/circular-dependency"]),
    );
    assert_eq!(
        lines,
        [
            "a.vhd:2: sema/circular-dependency: circular dependency: `a` -> `b` -> `a`",
            "b.vhd:2: sema/circular-dependency: circular dependency: `b` -> `a` -> `b`",
        ]
    );
    let text = "architecture rtl of test is begin end architecture;
entity test is end entity;
";
    assert_eq!(
        findings(text, &["sema/declared-before"]),
        [
            "test.vhd:1: sema/declared-before: `rtl` comes before its entity `test` in this file; it must be analyzed after it"
        ]
    );
}

#[test]
fn missing_bodies() {
    let text = "package p is
  function f (x : bit) return bit;
  procedure q;
  constant c : integer;
  type pt is protected
    procedure inc;
  end protected;
end package;
package body p is
  function f (x : bit) return bit is begin return x; end function;
end package body;
";
    assert_eq!(
        findings(text, &["sema/missing-body"]),
        [
            "test.vhd:3: sema/missing-body: the package body does not define `q`",
            "test.vhd:4: sema/missing-body: deferred constant `c` has no full declaration in a package body",
            "test.vhd:5: sema/missing-body: protected type `pt` has no body",
        ]
    );
}

#[test]
fn associations() {
    let text = "entity leaf is port (a : in bit; b : out bit); end entity;
architecture rtl of leaf is begin b <= a; end architecture;
entity test is end entity;
architecture rtl of test is
  signal x, y, z : bit;
begin
  u1 : entity work.leaf port map (a => x, y);
  u2 : entity work.leaf port map (x, y, z);
  u3 : entity work.leaf port map (b => y, a => x);
end architecture;
";
    assert_eq!(
        findings(text, &["sema/association", "style/association-order"]),
        [
            "test.vhd:7: sema/association: a positional association cannot follow a named one",
            "test.vhd:8: sema/association: 3 positional associations, but the unit has 2 ports",
            "test.vhd:9: style/association-order: `a` is associated after `b` but declared before it",
        ]
    );
}

#[test]
fn ambiguous_calls() {
    let text = "package p1 is function f (x : integer) return integer; end package;
package body p1 is function f (x : integer) return integer is begin return x; end function; end package body;
package p2 is function f (x : integer) return integer; end package;
package body p2 is function f (x : integer) return integer is begin return x; end function; end package body;
use work.p1.all; use work.p2.all;
entity test is end entity;
architecture rtl of test is
  constant c : integer := f(1);
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/ambiguous-call"]),
        [
            "test.vhd:8: sema/ambiguous-call: `f` is ambiguous: `p1` and `p2` declare it with the same parameter and result types"
        ]
    );
}

#[test]
fn configurations() {
    let text = "entity leaf is end entity;
architecture rtl of leaf is begin end architecture;
entity test is end entity;
architecture rtl of test is
  component leaf is end component;
begin
  u1 : leaf;
end architecture;
configuration cfg of test is
  for rtl
    for u1, u9 : leaf use entity work.leaf(rtl); end for;
  end for;
end configuration;
configuration cfg2 of test is
  for nope
  end for;
end configuration;
";
    assert_eq!(
        findings(text, &["sema/configuration"]),
        [
            "test.vhd:11: sema/configuration: architecture `rtl` has no instance labeled `u9`",
            "test.vhd:15: sema/configuration: entity `test` has no architecture `nope`",
        ]
    );
}

#[test]
fn attribute_specifications_and_constraints() {
    let text = "library ieee; use ieee.std_logic_1164.all;
entity test is end entity;
architecture rtl of test is
  constant c : bit := '0';
  signal s : std_logic_vector(3 downto 0);
  attribute keep : boolean;
  attribute keep of c : signal is true;
  attribute keep of s : signal is true;
  type matrix is array (natural range <>, natural range <>) of bit;
  signal m : matrix(0 to 3);
  signal n : natural(0 to 3);
  signal v : std_logic_vector range 0 to 3;
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/attribute-specification", "sema/constraint"]),
        [
            "test.vhd:7: sema/attribute-specification: `c` is a constant, not a signal",
            "test.vhd:10: sema/constraint: `matrix` has 2 indexes, but 1 index range is given",
            "test.vhd:11: sema/constraint: `natural` is a scalar type: constrain it with `range`",
            "test.vhd:12: sema/constraint: `std_logic_vector` is an array type: constrain it with an index range in parentheses",
        ]
    );
}

#[test]
fn units_resolutions_aggregates_incomplete_types() {
    let text = "entity test is end entity;
architecture rtl of test is
  type len is range 0 to 1000 units
    a;
    b = 10 a;
    c = 2.5 b;
    d = 10 min;
    e = b;
  end units;
  type cell;
  type link is access integer;
  function f (x : bit_vector) return bit is begin return '0'; end;
  subtype bad_link is f link;
  type arr is array (1 to 4) of integer;
  type rec is record x, y : integer; end record;
  constant ok1 : arr := (1, 2, others => 0);
  constant ok2 : rec := (1, y => 2);
  constant bad1 : arr := (1, 2, 4 => 0, 3 => 0);
begin
  process
    variable p : link := new f integer;
  begin
    wait;
  end process;
end architecture;
";
    let rules = ["sema/constraint", "sema/association", "sema/missing-body"];
    assert_eq!(
        findings(text, &rules),
        [
            "test.vhd:6: sema/constraint: the value of a secondary unit is an integer number of a unit",
            "test.vhd:7: sema/constraint: `min` is not a unit of this type declared before",
            "test.vhd:10: sema/missing-body: the incomplete type `cell` has no full declaration in the same declarative part",
            "test.vhd:13: sema/constraint: `link` is an access or file type: it takes no resolution function",
            "test.vhd:18: sema/association: an array aggregate is all positional or all named: only `others` can follow a positional association",
            "test.vhd:21: sema/constraint: the subtype of an allocator takes no resolution function",
        ]
    );
}

#[test]
fn constrained_arrays_and_elements() {
    let text = "entity test is end entity;
architecture rtl of test is
  type open_a is array (natural range <>) of bit;
  type fixed is array (1 to 4) of bit;
  type grid is array (1 to 2, 1 to 2) of bit;
  subtype ok1 is open_a(1 to 2);
  subtype bad1 is fixed(1 to 2);
  type ok2 is array (1 to 2) of open_a(1 to 3);
  type bad2 is array (1 to 2) of open_a;
  type rec is record
    a : open_a(0 to 1);
    b : open_a;
    c : fixed;
  end record;
  type ok3 is file of open_a;
  type bad3 is file of grid;
begin
end architecture;
";
    let rules = ["sema/constraint", "sema/type-use"];
    assert_eq!(
        run(&[("test.vhd", text)], &only_93(&rules)).0,
        [
            "test.vhd:7: sema/constraint: `fixed` is a constrained array type: it takes no index constraint",
            "test.vhd:9: sema/constraint: `open_a` is an unconstrained array type: an element is constrained before VHDL-2008",
            "test.vhd:12: sema/constraint: `open_a` is an unconstrained array type: an element is constrained before VHDL-2008",
            "test.vhd:16: sema/type-use: the elements of the file type `bad3` are of a multidimensional array type",
        ]
    );
    // VHDL-2008 allows unconstrained elements.
    assert_eq!(
        findings(text, &rules),
        [
            "test.vhd:7: sema/constraint: `fixed` is a constrained array type: it takes no index constraint",
            "test.vhd:16: sema/type-use: the elements of the file type `bad3` are of a multidimensional array type",
        ]
    );
}

#[test]
fn conflicting_use_clauses() {
    let text = "package p1 is constant k : integer := 1; end package;
package p2 is constant k : integer := 2; end package;
use work.p1.all; use work.p2.all;
entity test is end entity;
architecture rtl of test is
  constant c : integer := k;
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/conflicting-use"]),
        [
            "test.vhd:6: sema/conflicting-use: `k` is not visible: both `p1` and `p2` declare it; select it (`p1.k`)"
        ]
    );
}

#[test]
fn output_reads_before_2008() {
    let text = "entity test is port (a : in bit; q : out bit); end entity;
architecture rtl of test is
  signal s : bit;
begin
  q <= a;
  s <= q;
end architecture;
";
    assert_eq!(
        run(&[("test.vhd", text)], &only_93(&["sema/standard-feature"])).0,
        ["test.vhd:6: sema/standard-feature: `q` is an output port: reading it requires VHDL-2008"]
    );
    assert!(findings(text, &["sema/standard-feature"]).is_empty());
}

/// The port map of a binding indication connects an output port: not a read.
#[test]
fn an_output_port_in_a_binding_port_map_is_not_read() {
    let text = "entity leaf is port (a : in bit; q : out bit); end entity;
architecture rtl of leaf is
begin
  q <= a;
end architecture;
entity test is port (a : in bit; q : out bit); end entity;
architecture rtl of test is
  component cell port (din : in bit; dout : out bit); end component;
  for u1 : cell use entity work.leaf(rtl) port map (a => din, q => dout);
begin
  u1 : cell port map (din => a, dout => q);
end architecture;
";
    let found = run(&[("test.vhd", text)], &only_93(&["sema/standard-feature"])).0;
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn mode_views() {
    let text = "package p is
  type rec is record a : bit; b : bit; c : bit; end record;
  view v of rec is
    a : in;
    b : out;
  end view;
end package;
";
    let parse = parse(text, Standard::Vhdl2019);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    let analysis = Analysis::new(vec![FileInput {
        path: PathBuf::from("test.vhd"),
        text: Arc::from(text),
        green: parse.green().clone(),
        libraries: vec!["work".into()],
    }]);
    let file = analysis.file_id(&PathBuf::from("test.vhd")).unwrap();
    let lines: Vec<String> = analysis
        .extra_checks(file, &|id| id == "sema/mode-view", Standard::Vhdl2019)
        .into_iter()
        .map(|d| d.message)
        .collect();
    assert!(
        lines.iter().any(|l| l.contains("gives no mode to `c`")),
        "{lines:#?}"
    );
}

#[test]
fn process_forms_loops_and_postponed() {
    let text = "entity test is port (a : in bit); end entity;
architecture rtl of test is
  signal s : bit;
begin
  p2 : process (a, a) begin s <= a; end process;
  p3 : process begin loop end loop; end process;
  p4 : process begin loop s <= a; end loop; end process;
  p5 : process begin loop s <= a; wait on a; end loop; end process;
  p6 : postponed process (a) begin s <= a; end process;
  p7 : postponed process (a) begin s <= a after 1 ns; end process;
end architecture;
";
    let rules = [
        "sema/sensitivity-list-form",
        "sema/infinite-loop",
        "sema/postponed-delta",
    ];
    assert_eq!(
        findings(text, &rules),
        [
            "test.vhd:5: sema/sensitivity-list-form: `a` is named twice in the sensitivity list",
            "test.vhd:6: sema/infinite-loop: empty loop",
            "test.vhd:7: sema/infinite-loop: this loop has no `exit`, `return` or `wait`: it never ends, and simulation hangs",
            "test.vhd:9: sema/postponed-delta: a postponed process cannot assign a signal without a delay: it would start a delta cycle",
        ]
    );
    let fixed = fixed(
        text.replace("loop end loop", "loop wait; end loop")
            .replace("loop s <= a; end loop", "loop s <= a; wait; end loop")
            .replace(
                "p6 : postponed process (a) begin s <= a;",
                "p6 : postponed process (a) begin s <= a after 1 ns;",
            )
            .as_str(),
        "sema/sensitivity-list-form",
    );
    assert!(fixed.contains("p2 : process (a) begin"), "{fixed}");
}

#[test]
fn static_conditions_and_port_bounds() {
    let text = "entity test is port (a : in bit); end entity;
architecture rtl of test is
  constant N : integer := 4;
  signal s : bit;
  signal r : integer range 0 to 7;
  signal r2 : integer range 0 to 3;
begin
  p5 : process (a) begin if N > 8 then s <= a; end if; end process;
  p6 : process (a) begin if N > 2 then s <= a; elsif N = 4 then s <= '0'; end if; end process;
  u : entity work.sub port map (x => r);
  u2 : entity work.sub port map (x => r2);
end architecture;
entity sub is port (x : in integer range 0 to 3); end entity;
";
    assert_eq!(
        findings(text, &["sema/static-condition", "sema/port-bounds"]),
        [
            "test.vhd:8: sema/static-condition: this condition is always false: its constants make it `4 > 8`",
            "test.vhd:9: sema/static-condition: this condition is always true: its constants make it `4 > 2`",
            "test.vhd:9: sema/static-condition: this condition is always true: its constants make it `4 = 4`",
            "test.vhd:10: sema/port-bounds: `r` (0 to 7) can take values outside the range of the port it is associated with (0 to 3)",
        ]
    );
}

#[test]
fn associations_by_default_and_order_and_others() {
    let text = "entity sub is generic (g : integer := 1); port (a : in bit := '0'; b : in bit; c : out bit); end entity;
architecture rtl of sub is begin c <= a; end architecture;
entity test is port (x : in bit; y : out bit); end entity;
architecture rtl of test is
  type st is (s0, s1);
  signal s : st;
  signal v : bit;
begin
  u1 : entity work.sub port map (c => y, b => x);
  u2 : entity work.sub port map (a => x, b => x, c => open);
  process (s) begin
    case s is when s0 => v <= '0'; when s1 => v <= '1'; when others => v <= '0'; end case;
  end process;
end architecture;
";
    assert_eq!(
        findings(
            text,
            &[
                "sema/default-association",
                "sema/unneeded-others",
                "style/association-order"
            ]
        ),
        [
            "test.vhd:9: sema/default-association: input port `a` is not associated and takes its default value",
            "test.vhd:9: style/association-order: `b` is associated after `c` but declared before it",
            "test.vhd:12: sema/unneeded-others: the other choices already cover every value: `when others` is never taken",
        ]
    );
}

const RTL: &str = "library ieee; use ieee.std_logic_1164.all;
entity test is port (clka, clkb, rst, a : in std_logic; d : in std_logic_vector(3 downto 0); o : out std_logic_vector(3 downto 0); p, q, z : out std_logic); end entity;
architecture rtl of test is
  type st is (idle, run, done);
  signal state : st;
  signal ra, rb : std_logic_vector(3 downto 0);
  signal k, t : std_logic;
  signal enc : std_logic_vector(1 downto 0);
  constant S0 : std_logic_vector(1 downto 0) := \"00\";
  constant S1 : std_logic_vector(1 downto 0) := \"01\";
begin
  process (clka, rst) begin
    if rst = '1' then ra <= (others => '0'); k <= '1'; state <= idle;
    elsif rising_edge(clka) then
      ra <= d;
      case state is when idle => state <= run; when run => state <= done; when done => state <= idle; end case;
    end if;
  end process;
  process (clkb) begin
    if rising_edge(clkb) then
      rb <= ra;
      case enc is when S0 => enc <= S1; when S1 => enc <= S0; when others => enc <= S0; end case;
    end if;
  end process;
  t <= 'Z' when a = '1' else k;
  o <= rb;
  p <= k;
  q <= t and a;
  z <= 'X';
end architecture;
";

#[test]
fn register_transfer_rules() {
    assert_eq!(
        findings(
            RTL,
            &[
                "sema/superfluous-reset",
                "sema/multi-bit-synchronizer",
                "sema/unsafe-fsm",
                "sema/state-type",
                "sema/internal-tristate",
                "sema/unregistered-output",
                "sema/metavalue-assignment",
            ]
        ),
        [
            "test.vhd:5: sema/unsafe-fsm: state machine `state` has no safe encoding: an upset can leave it in an illegal state it never leaves; set your synthesis tool's safe-state attribute",
            "test.vhd:8: sema/state-type: state register `enc` is a vector of named constants: an enumeration type lets tools check and encode the states",
            "test.vhd:13: sema/superfluous-reset: `k` is reset but never assigned on the clock edge: it is a constant, and needs no register or reset",
            "test.vhd:21: sema/multi-bit-synchronizer: the bits of `ra` cross from `clka` to `clkb` through one register each: they can arrive in different cycles; use a handshake, a FIFO or a Gray code",
            "test.vhd:25: sema/internal-tristate: internal tri-state on `t`: FPGAs have none inside; synthesis makes multiplexers or fails",
            "test.vhd:28: sema/unregistered-output: output `q` is driven by combinational logic, not by a register",
            "test.vhd:29: sema/metavalue-assignment: `z` gets the metavalue 'X': simulation propagates it while synthesis picks any value",
        ]
    );
}

#[test]
fn style_structure_rules() {
    let text = "library ieee; library work; use ieee.std_logic_1164.all;
entity test is port (a, b, c : in bit; n : in integer; q : out bit; m : out integer; v : out bit_vector(0 to 3)); end entity;
architecture rtl of test is
  signal s1, s2 : bit;
  signal w : bit_vector(0 to 3);
  /* outer /* inner */
  constant k : integer := 1e-3;
begin
  q <= not a = b;
  m <= n + 1 sll 2;
  process (a) begin
    if a = '1' then if b = '1' then if c = '1' then if a = '1' then if b = '1' then if c = '1' then s1 <= a; end if; end if; end if; end if; end if; end if;
    for i in 0 to 3 loop w(i) <= a; end loop;
  end process;
  -- synopsys translate_off
  -- pragma foo_bar
  -- synthesis translate_on
  v <= w;
end architecture;
";
    let rules = [
        "style/nesting-depth",
        "style/multiple-declarations",
        "style/unneeded-library",
        "style/operator-precedence",
        "style/nested-comment",
        "style/literal-form",
        "style/range-direction",
        "style/unknown-pragma",
        "style/missing-label",
    ];
    assert_eq!(
        findings(text, &rules),
        [
            "test.vhd:1: style/unneeded-library: library `work` is always visible: this clause is not needed",
            "test.vhd:2: style/range-direction: vectors in this project use `downto`",
            "test.vhd:4: style/multiple-declarations: 2 objects in one declaration: declare one per line",
            "test.vhd:5: style/range-direction: vectors in this project use `downto`",
            "test.vhd:6: style/nested-comment: `/*` inside a block comment: block comments do not nest, so the first `*/` ends both",
            "test.vhd:7: style/literal-form: an integer literal cannot have a negative exponent; write a real literal (`1.0e-3`)",
            "test.vhd:9: style/operator-precedence: `not` applies to its operand only, before `=`: write `(not a) = b` or `not (a = b)`",
            "test.vhd:10: style/operator-precedence: `n + 1` is computed before `sll`: add parentheses to show it",
            "test.vhd:12: style/nesting-depth: statements nested 7 deep (more than 5): move the inner part to a subprogram or flatten the conditions",
            "test.vhd:13: style/missing-label: `loop` statement without a label",
            "test.vhd:16: style/unknown-pragma: unknown pragma `pragma foo_bar`: tools ignore it",
        ]
    );
    let fixed = fixed(text, "style/unneeded-library");
    assert!(fixed.starts_with("library ieee; use ieee"), "{fixed}");
}

#[test]
fn prohibited_constructs_and_reserved_words() {
    let text = "entity test is port (a : in bit; q : out bit; logic : in bit); end entity;
architecture rtl of test is
  shared variable sv : integer;
begin
  q <= a'delayed(1 ns);
  -- synopsys full_case
end architecture;
";
    let config = "[lint]\npreset = \"none\"\n[lint.rules]\n\"style/reserved-word\" = \"warn\"\n\"style/prohibited\" = { level = \"warn\", keywords = [\"shared\"], attributes = [\"delayed\"], pragmas = [\"full_case\"] }\n";
    assert_eq!(
        run(&[("test.vhd", text)], config).0,
        [
            "test.vhd:1: style/reserved-word: `logic` is a SystemVerilog keyword: Verilog code cannot instantiate or connect it",
            "test.vhd:3: style/prohibited: the keyword `shared` is prohibited in this project",
            "test.vhd:5: style/prohibited: the attribute `'delayed` is prohibited in this project",
            "test.vhd:6: style/prohibited: the pragma `full_case` is prohibited in this project",
        ]
    );
}

#[test]
fn encrypted_and_secondary_unit_files() {
    let entity = "entity alu is end entity;\n";
    let arch =
        "architecture rtl of alu is begin end architecture;\n-- pragma protect begin_protected\n";
    let config = only(&["project/encrypted-file", "style/secondary-unit-file"]);
    assert_eq!(
        run(&[("alu.vhd", entity), ("impl.vhd", arch)], &config).0,
        [
            "impl.vhd:1: style/secondary-unit-file: `rtl` is not in the file of its entity `alu`, and this file's name does not say whose it is",
            "impl.vhd:2: project/encrypted-file: encrypted (IEEE 1735) code: its contents are not checked",
        ]
    );
    assert!(
        run(
            &[("alu.vhd", entity), ("alu_rtl.vhd", arch)],
            &only(&["style/secondary-unit-file"])
        )
        .0
        .is_empty()
    );
}

#[test]
fn others_position_and_deprecated_packages() {
    let text = "library ieee; use ieee.std_logic_misc.all; use ieee.std_logic_1164.all;
entity test is port (a : in bit; q : out bit); end entity;
architecture rtl of test is
  signal v : bit_vector(3 downto 0);
begin
  process (a) begin
    case a is when others => q <= '0'; when '1' => q <= '1'; end case;
  end process;
  v <= (others => '0', 0 => a);
  with a select q <= '0' when others, '1' when '1';
  v <= (others | 1 => '0');
end architecture;
";
    assert_eq!(
        findings(text, &["sema/others-position", "style/deprecated-package"]),
        [
            "test.vhd:1: style/deprecated-package: `std_logic_misc` is not an IEEE package (it is Synopsys'); VHDL-2008 has its reduction operators (`and v`)",
            "test.vhd:7: sema/others-position: `others` must be the last case alternative",
            "test.vhd:9: sema/others-position: `others` must be the last association",
            "test.vhd:10: sema/others-position: `others` must be the last choice",
            "test.vhd:11: sema/others-position: `others` cannot be combined with other choices",
        ]
    );
}

#[test]
fn structure_fixes() {
    let wrap = |decls: &str, stmts: &str| {
        format!(
            "entity test is\nend entity;\narchitecture rtl of test is\n{decls}begin\n{stmts}end architecture;\n"
        )
    };
    assert_eq!(
        fixed(
            &wrap("  signal a, b : bit := '0'; -- note\n", ""),
            "style/multiple-declarations"
        ),
        wrap(
            "  signal a : bit := '0';\n  signal b : bit := '0'; -- note\n",
            ""
        )
    );
    let process = |body: &str| {
        wrap(
            "  signal a, b, c : bit;\n  signal v : bit_vector(3 downto 0);\n",
            &format!("  process (all)\n  begin\n{body}  end process;\n"),
        )
    };
    let fix = |body: &str, rule: &str| {
        let text = process(body);
        let (lines, diagnostics) = run(&[("test.vhd", &text)], &only(&[rule]));
        let d = diagnostics
            .iter()
            .find(|d| d.rule == rule)
            .unwrap_or_else(|| panic!("{lines:#?}"));
        apply_fixes(&text, d.fix.as_ref()).0
    };
    assert_eq!(
        fix(
            "    c <= '1' when not a = b else '0';\n",
            "style/operator-precedence"
        ),
        process("    c <= '1' when (not a) = b else '0';\n")
    );
    assert_eq!(
        fix("    v <= v sll 1 + 1;\n", "style/operator-precedence"),
        process("    v <= v sll (1 + 1);\n")
    );
    assert_eq!(
        fix(
            "    for i in (0 to 3) loop\n    end loop;\n",
            "style/literal-form"
        ),
        process("    for i in 0 to 3 loop\n    end loop;\n")
    );
    let text = "entity test is\n  port (v : in bit_vector(0 to 7));\nend entity;\n";
    assert_eq!(
        fixed(text, "style/range-direction"),
        "entity test is\n  port (v : in bit_vector(7 downto 0));\nend entity;\n"
    );
    let text = "entity test is\nend entity;\n-- pragma translate_of\n";
    assert_eq!(
        fixed(text, "style/unknown-pragma"),
        "entity test is\nend entity;\n-- pragma translate_off\n"
    );
    let text = "entity test is\n  generic (N : integer := 1e-3);\nend entity;\n";
    assert_eq!(
        fixed(text, "style/literal-form"),
        "entity test is\n  generic (N : integer := 1.0e-3);\nend entity;\n"
    );
    let config = "[lint]\npreset = \"none\"\n[lint.rules]\n\"style/missing-label\" = { level = \"warn\", statements = [\"loop\", \"if\", \"case\"] }\n";
    let label = |body: &str| {
        let text = process(body);
        let (_, diagnostics) = run(&[("test.vhd", &text)], config);
        let mut out = text.clone();
        // Applied from the end, so earlier ranges stay put.
        for d in diagnostics.iter().rev() {
            out = apply_fixes(&out, d.fix.as_ref()).0;
        }
        out
    };
    assert_eq!(
        label(
            "    for i in 0 to 3 loop\n    end loop;\n    case a is\n      when others => null;\n    end case;\n    if a = '1' then\n    end if;\n"
        ),
        process(
            "    i_loop: for i in 0 to 3 loop\n    end loop;\n    a_case: case a is\n      when others => null;\n    end case;\n    if_14: if a = '1' then\n    end if;\n"
        )
    );
    // A name the file uses already is not taken.
    assert_eq!(
        fixed(
            &process("    b <= a;\n").replace("signal a, b, c", "signal a, b, b_proc"),
            "style/process-label"
        ),
        process("    b <= a;\n")
            .replace("signal a, b, c", "signal a, b, b_proc")
            .replace("  process (all)", "  process_7: process (all)")
    );
    assert_eq!(
        fixed(&process("    c <= a;\n"), "style/process-label"),
        process("    c <= a;\n").replace("  process (all)", "  c_proc: process (all)")
    );
}

#[test]
fn impure_function_fix() {
    let text = "package p is
  signal s : bit;
  pure function f return bit;
end package;
package body p is
  pure function f return bit is
  begin
    return s;
  end function;
end package body;
";
    assert_eq!(
        fixed(text, "sema/impure-function"),
        text.replace("pure function", "impure function")
    );
    let text = "entity test is
end entity;
architecture rtl of test is
  signal s : bit;
  function f return bit is
  begin
    return s;
  end function;
begin
end architecture;
";
    assert_eq!(
        fixed(text, "sema/impure-function"),
        text.replace("  function f", "  impure function f")
    );
}

#[test]
fn removal_fixes() {
    let arch = |decls: &str, stmts: &str| {
        format!(
            "entity test is\n  port (a : in bit; y : out bit);\nend entity;\narchitecture rtl of test is\n{decls}begin\n{stmts}end architecture;\n"
        )
    };
    assert_eq!(
        fixed(&arch("", "  y <= a after 1 ns;\n"), "sema/synthesis-delay"),
        arch("", "  y <= a;\n")
    );
    assert_eq!(
        fixed(
            &arch("  signal s : bit := '1';\n", "  y <= s;\n  s <= a;\n"),
            "sema/synthesis-initial-value"
        ),
        arch("  signal s : bit;\n", "  y <= s;\n  s <= a;\n")
    );
    let f = "  function f(x : bit) return bit is\n  begin\n    return x;\n    report \"never\";\n    report \"twice\";\n  end function;\n";
    assert_eq!(
        fixed(&arch(f, "  y <= f(a);\n"), "sema/unreachable-code"),
        arch(
            &f.replace("    report \"never\";\n    report \"twice\";\n", ""),
            "  y <= f(a);\n"
        )
    );
    assert_eq!(
        fixed(&arch(f, "  y <= a;\n"), "sema/unused-subprogram"),
        arch("", "  y <= a;\n")
    );
    let pkg = "package p is\n  procedure q;\nend package;\npackage body p is\n  procedure r is\n  begin\n  end procedure;\n  procedure q is\n  begin\n    null;\n  end procedure;\nend package body;\n";
    assert_eq!(
        fixed(pkg, "sema/unused-subprogram"),
        pkg.replace("  procedure r is\n  begin\n  end procedure;\n", "")
    );
    let text = "entity test is\n  port (a : inout bit;\n        y : out bit);\nend entity;\narchitecture rtl of test is\nbegin\n  y <= a;\nend architecture;\n";
    assert_eq!(fixed(text, "sema/inout-port"), text.replace("inout", "in"));
}

#[test]
fn order_others_reset_and_wait_fixes() {
    let text = "entity sub is port (a : in bit; b : in bit; c : out bit); end entity;
architecture rtl of sub is begin c <= a; end architecture;
entity test is port (x : in bit; y : out bit); end entity;
architecture rtl of test is
  type st is (s0, s1);
  signal s : st;
  signal v : bit;
begin
  u1 : entity work.sub port map (c => y,
                                 a => x, b => x);
  process (s) begin
    case s is
      when s0 => v <= '0';
      when s1 => v <= '1';
      when others => v <= '0';
    end case;
  end process;
end architecture;
";
    assert_eq!(
        fixed(text, "style/association-order"),
        text.replace(
            "(c => y,\n                                 a => x, b => x)",
            "(a => x,\n                                 b => x, c => y)"
        )
    );
    assert_eq!(
        fixed(text, "sema/unneeded-others"),
        text.replace("      when others => v <= '0';\n", "")
    );
    let text = "library ieee; use ieee.std_logic_1164.all;
entity test is port (clk, rst, a : in std_logic; q : out std_logic); end entity;
architecture rtl of test is
  signal k : std_logic;
begin
  process (clk, rst) begin
    if rst = '1' then
      q <= '0';
      k <= '1';
    elsif rising_edge(clk) then
      q <= a and k;
    end if;
  end process;
end architecture;
";
    assert_eq!(
        fixed(text, "sema/superfluous-reset"),
        text.replace("      k <= '1';\n", "")
    );
    let text = "entity test is port (a : in bit; y : out bit); end entity;
architecture rtl of test is
begin
  process begin
    y <= a;
  end process;
end architecture;
";
    assert_eq!(
        fixed(text, "sema/missing-wait"),
        text.replace("  process begin", "  process (all) begin")
    );
}

#[test]
fn duplicate_choice_fix() {
    let text = "entity test is port (s : in integer range 0 to 3; y : out bit); end entity;
architecture rtl of test is
begin
  process (s) begin
    case s is
      when 0 | 1 => y <= '0';
      when 2 | 1 => y <= '1';
      when others => y <= '0';
    end case;
  end process;
end architecture;
";
    assert_eq!(
        fixed(text, "sema/duplicate-choice"),
        text.replace("when 2 | 1", "when 2")
    );
}

#[test]
fn deprecated_textio_is_removed() {
    let text = "library ieee;\nuse ieee.std_logic_1164.all;\nuse ieee.std_logic_textio.all;\nentity test is\nend entity;\n";
    assert_eq!(
        fixed(text, "style/deprecated-package"),
        text.replace("use ieee.std_logic_textio.all;\n", "")
    );
}

#[test]
fn unsafe_fsm_sees_the_attribute_in_the_types_package() {
    let pkg = "package fsm_pkg is
  type t_state is (idle, run, done);
  attribute syn_encoding : string;
  attribute syn_encoding of t_state : type is \"safe\";
end package;
";
    let top = "use work.fsm_pkg.all;
entity fsm is port (clk : in bit); end entity;
architecture rtl of fsm is
  signal state : t_state;
begin
  process (clk) begin
    if clk'event and clk = '1' then
      case state is when idle => state <= run; when run => state <= done; when done => state <= idle; end case;
    end if;
  end process;
end architecture;
";
    let config = only(&["sema/unsafe-fsm"]);
    assert!(
        run(&[("pkg.vhd", pkg), ("test.vhd", top)], &config)
            .0
            .is_empty()
    );
    let bare = pkg
        .replace(
            "  attribute syn_encoding of t_state : type is \"safe\";\n",
            "",
        )
        .replace("  attribute syn_encoding : string;\n", "");
    assert_eq!(
        run(&[("pkg.vhd", &bare), ("test.vhd", top)], &config)
            .0
            .len(),
        1
    );
}

#[test]
fn unsafe_fsm_trusts_a_when_others_that_recovers() {
    let fsm = |others: &str| {
        format!(
            "entity fsm is port (clk : in bit); end entity;
architecture rtl of fsm is
  type t_state is (idle, run, done, spare);
  signal state : t_state;
begin
  process (clk) begin
    if clk'event and clk = '1' then
      case state is when idle => state <= run; when run => state <= done; {others} end case;
    end if;
  end process;
end architecture;
"
        )
    };
    let count = |others: &str| findings(&fsm(others), &["sema/unsafe-fsm"]).len();
    assert_eq!(count("when others => state <= idle;"), 0);
    assert_eq!(count("when others => null;"), 1);
    assert_eq!(
        count("when done => state <= idle; when spare => state <= idle;"),
        1
    );
}

#[test]
fn end_names() {
    let text = "entity test is end entity tset;
architecture rtl of test is
  type rec is record a : bit; end record cer;
  function f return bit is
  begin
    return '0';
  end function g;
begin
  p1 : process
  begin
    l1 : for i in 0 to 1 loop
      null;
    end loop l2;
    wait;
  end process p2;
  process
  begin
    wait;
  end process p3;
  b1 : block
  begin
  end block b1;
end architecture rtl;
";
    assert_eq!(
        findings(text, &["sema/end-name"]),
        [
            "test.vhd:1: sema/end-name: `tset` closes what `test` opens: the names must be the same",
            "test.vhd:3: sema/end-name: `cer` closes what `rec` opens: the names must be the same",
            "test.vhd:7: sema/end-name: `g` closes what `f` opens: the names must be the same",
            "test.vhd:13: sema/end-name: `l2` closes what `l1` opens: the names must be the same",
            "test.vhd:15: sema/end-name: `p2` closes what `p1` opens: the names must be the same",
            "test.vhd:19: sema/end-name: `p3` closes a statement that has no label",
        ]
    );
}

#[test]
fn access_and_file_types_where_none_is_allowed() {
    let text = "\
package p is
  type ptr is access integer;
  type ft is file of integer;
  type rec is record
    p : ptr;
  end record;
end package;
use work.p.all;
entity e is
  port (q : in rec);
end entity;
use work.p.all;
architecture a of e is
  type ok is access rec;
  type f_ptr is file of ptr;
  type f_rec is file of rec;
  type f_ft is file of ft;
  type to_file is access ft;
  type arr is array (1 to 2) of ft;
  type with_file is record
    f : ft;
  end record;
  attribute at : ptr;
  constant c : ptr := null;
  signal s : rec;
  signal fine : integer;
  file f : ft;
  shared variable v : ptr;
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/type-use"]),
        [
            "test.vhd:10: sema/type-use: the port `q` is of, or holds, an access type: only a variable can be",
            "test.vhd:15: sema/type-use: the elements of the file type `f_ptr` are of, or hold, an access type",
            "test.vhd:16: sema/type-use: the elements of the file type `f_rec` are of, or hold, an access type",
            "test.vhd:17: sema/type-use: the elements of the file type `f_ft` are of, or hold, a file type",
            "test.vhd:18: sema/type-use: the access type `to_file` designates a file type",
            "test.vhd:19: sema/type-use: `arr` has an element of a file type",
            "test.vhd:20: sema/type-use: `with_file` has an element of a file type",
            "test.vhd:23: sema/type-use: the attribute `at` is of, or holds, an access type: only a variable can be",
            "test.vhd:24: sema/type-use: the constant `c` is of, or holds, an access type: only a variable can be",
            "test.vhd:25: sema/type-use: the signal `s` is of, or holds, an access type: only a variable can be",
        ]
    );
}

#[test]
fn interface_classes_modes_and_attributes() {
    let text = "\
entity e is
  generic (g : integer; signal bad_g : integer);
  port (
    variable bad_p : in bit;
    signal i : in bit;
    o : out bit;
    l : linkage bit
  );
end entity;
architecture a of e is
  function f (x : inout integer; signal s : in bit) return boolean is
  begin
    return s'stable or s'event;
  end function;
  procedure p (signal s : in bit; constant c : out bit; k : linkage bit; v : out bit) is
    variable b : boolean;
  begin
    b := s'quiet(1 ns);
  end procedure;
begin
  process
    variable b : boolean;
    variable t : bit;
  begin
    b := i'stable and o'stable and l'quiet;
    t := o'delayed(1 ns);
    wait;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/interface-object"]),
        [
            "test.vhd:2: sema/interface-object: `bad_g`: a generic is a constant, not a signal",
            "test.vhd:4: sema/interface-object: `bad_p`: a port is a signal, not a variable",
            "test.vhd:11: sema/interface-object: `x`: a function parameter is of mode `in`",
            "test.vhd:13: sema/interface-object: `s'stable`: `s` is a signal parameter: this attribute of it cannot be read",
            "test.vhd:15: sema/interface-object: `c`: a constant parameter is of mode `in`",
            "test.vhd:15: sema/interface-object: `k`: a parameter cannot be of mode `linkage`",
            "test.vhd:18: sema/interface-object: `s'quiet`: `s` is a signal parameter: this attribute of it cannot be read",
            "test.vhd:25: sema/interface-object: `l'quiet`: `l` is a port of mode `linkage`: this attribute of it cannot be read",
        ]
    );
    assert_eq!(
        run(&[("test.vhd", text)], &only_93(&["sema/interface-object"])).0,
        [
            "test.vhd:2: sema/interface-object: `bad_g`: a generic is a constant, not a signal",
            "test.vhd:4: sema/interface-object: `bad_p`: a port is a signal, not a variable",
            "test.vhd:11: sema/interface-object: `x`: a function parameter is of mode `in`",
            "test.vhd:13: sema/interface-object: `s'stable`: `s` is a signal parameter: this attribute of it cannot be read",
            "test.vhd:15: sema/interface-object: `c`: a constant parameter is of mode `in`",
            "test.vhd:15: sema/interface-object: `k`: a parameter cannot be of mode `linkage`",
            "test.vhd:18: sema/interface-object: `s'quiet`: `s` is a signal parameter: this attribute of it cannot be read",
            "test.vhd:25: sema/interface-object: `o'stable`: `o` is an output port: reading this attribute of it requires VHDL-2008",
            "test.vhd:25: sema/interface-object: `l'quiet`: `l` is a port of mode `linkage`: this attribute of it cannot be read",
            "test.vhd:26: sema/interface-object: `o'delayed`: `o` is an output port: reading this attribute of it requires VHDL-2008",
        ]
    );
}

#[test]
fn aggregate_form() {
    let text = "entity test is end entity;
architecture rtl of test is
  type three is array (1 to 3) of integer;
  type rec is record a, b : integer; end record;
  constant ok1 : three := (1, 2, others => 0);
  constant ok2 : rec := (b => 1, a => 2);
  constant ok3 : three := (1 | 2 => 5, 3 => 6);
  constant c1 : three := (1 => 10, others => 20, 2 => 25);
  constant c2 : three := (1 => 1, 2, 3);
  constant c3 : three := (1 => 1, others | 2 => 0);
  constant c4 : three := (1 => 1, 2 => 2, 2 => 3, others => 0);
  constant c5 : rec := (a => 1, A => 2);
  signal s : bit_vector(0 to 1) := ('0' => '1', '0');
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/association"]),
        [
            "test.vhd:8: sema/association: no association can follow `others`",
            "test.vhd:9: sema/association: a positional association cannot follow a named one",
            "test.vhd:10: sema/association: `others` must be the only choice of its association",
            "test.vhd:11: sema/association: this choice is written twice in the aggregate",
            "test.vhd:12: sema/association: this choice is written twice in the aggregate",
            "test.vhd:13: sema/association: a positional association cannot follow a named one",
        ]
    );
}

#[test]
fn parameter_class_of_actuals() {
    let text = "entity test is end entity;
architecture rtl of test is
  signal s : integer;
begin
  process
    variable v : integer;
    procedure byvar (variable x : in integer; y : integer := 0) is begin end;
    procedure bysig (signal x : in integer) is begin end;
    procedure anything (x : in integer) is begin end;
    procedure inner (signal a : in integer; variable b : inout integer) is
    begin
      bysig(a);
      byvar(b);
      byvar(a);
    end;
  begin
    byvar(v);
    bysig(s);
    anything(s);
    anything(v);
    byvar(s);
    bysig(x => v);
    wait;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/association"]),
        [
            "test.vhd:14: sema/association: `a` is a signal and cannot be the actual of variable parameter `x`",
            "test.vhd:21: sema/association: `s` is a signal and cannot be the actual of variable parameter `x`",
            "test.vhd:22: sema/association: `v` is a variable and cannot be the actual of signal parameter `x`",
        ]
    );
}

#[test]
fn conformance_and_local_bodies() {
    let text = "package p is
  procedure same (x, y : integer);
  procedure split (x, y : integer);
  procedure mode (x : integer);
  function over (x : integer) return integer;
  function over (x : bit) return integer;
  constant c : integer;
  constant d : natural;
end package;
package body p is
  procedure same (x, y : INTEGER) is begin end procedure; -- as declared
  procedure split (x : integer; y : integer) is begin end procedure;
  procedure mode (x : in integer) is begin end procedure;
  function over (x : integer) return integer is begin return 0; end function;
  function over (x : bit) return integer is begin return 0; end function;
  constant c : integer := 1;
  constant d : integer := 2;
  procedure local (x : integer);
end package body;
entity test is end entity;
architecture rtl of test is
  function f (a : bit) return bit;
  function f (a : bit) return bit is begin return a; end function;
  function g (a : bit) return bit;
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/conformance", "sema/missing-body"]),
        [
            "test.vhd:12: sema/conformance: the specification of `split` is not written as in its declaration",
            "test.vhd:13: sema/conformance: the specification of `mode` is not written as in its declaration",
            "test.vhd:17: sema/conformance: the subtype of `d` is not written as in its declaration",
            "test.vhd:18: sema/missing-body: `local` is declared but has no body here",
            "test.vhd:24: sema/missing-body: `g` is declared but has no body here",
        ]
    );
}

#[test]
fn misplaced_declarations_operators_and_names_written_twice() {
    let text = "package p is
  procedure \"and\";
  function \"abs \" return real;
  function \"not\" (a : real; b : integer := 12) return integer;
  function \"and\" (a : real) return integer;
  function \"+\" (a : real) return integer;
  function \"AND\" (a, b : real) return integer;
  procedure q (signal s : buffer bit);
  function f (variable v : integer) return integer;
  constant deferred : integer;
  shared variable ok : integer;
end package;
entity test is
  component c is end component;
begin
  s <= '1';
end entity;
architecture rtl of test is
  variable v : integer;
  constant k : integer;
  type t is (x, y, x);
  type r is record f : bit; g, f : bit; end record;
  type c is ('a', 'b', 'a', 'A');
begin
  process
    signal s : bit;
    shared variable w : integer;
    variable fine : integer;
  begin
    wait;
  end process;
end architecture;
";
    let rules = [
        "sema/misplaced-statement",
        "sema/interface-object",
        "sema/duplicate-declaration",
    ];
    assert_eq!(
        run(&[("test.vhd", text)], &only_93(&rules)).0,
        [
            "test.vhd:2: sema/interface-object: `\"and\"`: a procedure is named by an identifier, not an operator symbol",
            "test.vhd:3: sema/interface-object: `\"abs \"`: this string is not an operator symbol",
            "test.vhd:4: sema/interface-object: `\"not\"`: this operator has one parameter, not 2",
            "test.vhd:5: sema/interface-object: `\"and\"`: this operator has two parameters, not 1",
            "test.vhd:8: sema/interface-object: `s`: a parameter cannot be of mode `buffer`",
            "test.vhd:9: sema/interface-object: `v`: a function parameter is a constant, a signal or a file",
            "test.vhd:14: sema/misplaced-statement: a component cannot be declared in an entity",
            "test.vhd:16: sema/misplaced-statement: an entity holds only assertions, passive procedure calls and passive processes",
            "test.vhd:19: sema/misplaced-statement: a variable declared in an architecture must be `shared`",
            "test.vhd:20: sema/misplaced-statement: a constant without value is declared in a package",
            "test.vhd:21: sema/duplicate-declaration: `x` is already a literal of this type",
            "test.vhd:22: sema/duplicate-declaration: `f` is already an element of this record",
            "test.vhd:23: sema/duplicate-declaration: `'a'` is already a literal of this type",
            "test.vhd:26: sema/misplaced-statement: a signal cannot be declared in a process",
            "test.vhd:27: sema/misplaced-statement: a shared variable cannot be declared in a process",
        ]
    );
}

#[test]
fn modes_of_ports_connected_in_an_instantiation() {
    let text = "entity sub is
  port (i : in bit; o : out bit; io : inout bit; b : buffer bit; v : out bit_vector(0 to 3));
end entity;
entity test is
  port (pi : in bit; po, po2 : out bit; pio : inout bit; pb : buffer bit; n : in integer;
        pv : out bit_vector(0 to 3));
end entity;
architecture rtl of test is
  component sub is
    port (i : in bit; o : out bit; io : inout bit; b : buffer bit; v : out bit_vector(0 to 3));
  end component;
  signal arr : bit_vector(0 to 3);
  for all : sub use entity work.sub port map (i, o, io, b, v);
begin
  ok : sub port map (i => pi, o => po, io => pio, b => pb, v => pv);
  index : sub port map (i => pio, o => arr(n), io => pio, b => pb, v => open);
  u1 : sub port map (i => pi, o => pi, io => pi, b => pi, v => open);
  u2 : sub port map (pi, po, po, po2, open);
end architecture;
";
    let rules = ["sema/read-only-target", "sema/standard-feature"];
    assert_eq!(
        run(&[("test.vhd", text)], &only_93(&rules)).0,
        [
            "test.vhd:17: sema/read-only-target: `pi` is an input port and cannot be connected to a port that is written",
            "test.vhd:17: sema/read-only-target: `pi` is an input port and cannot be connected to a port that is written",
            "test.vhd:17: sema/read-only-target: `pi` is an input port and cannot be connected to a port that is written",
            "test.vhd:18: sema/standard-feature: `po` is an output port: connecting it to an `inout` or `buffer` port requires VHDL-2008",
            "test.vhd:18: sema/standard-feature: `po2` is an output port: connecting it to an `inout` or `buffer` port requires VHDL-2008",
        ]
    );
    // VHDL-2008 allows an output there.
    assert_eq!(findings(text, &rules).len(), 3);
}

#[test]
fn read_only_objects_and_literals_connected_to_written_ports() {
    let text = "entity sub is
  port (i : in bit; o : out bit; io : inout bit; b : buffer bit; v : out bit_vector(0 to 3);
        n : out integer);
end entity;
entity test is
  generic (g : bit := '0');
  port (pi : in bit; po : out bit);
end entity;
architecture rtl of test is
  constant c : bit := '0';
  signal s : bit;
  signal arr : bit_vector(0 to 3);
begin
  ok : entity work.sub port map (i => '1', o => s, io => s, b => s, v => arr(0 to 3), n => open);
  u1 : entity work.sub port map (i => c, o => c, io => g, b => s, v => open, n => 3);
  u2 : entity work.sub port map ('1', '0', s, s, \"0101\", open);
  gen : for k in 0 to 3 generate
    u3 : entity work.sub port map (i => g, o => arr(k), io => s, b => s, v => open, n => k);
  end generate;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/read-only-target"]),
        [
            "test.vhd:15: sema/read-only-target: `c` is a constant and cannot be connected to a port that is written",
            "test.vhd:15: sema/read-only-target: `g` is a generic and cannot be connected to a port that is written",
            "test.vhd:15: sema/read-only-target: `3` is a literal and cannot be connected to a port that is written",
            "test.vhd:16: sema/read-only-target: `'0'` is a literal and cannot be connected to a port that is written",
            "test.vhd:16: sema/read-only-target: `\"0101\"` is a literal and cannot be connected to a port that is written",
            "test.vhd:18: sema/read-only-target: `k` is a generate parameter and cannot be connected to a port that is written",
        ]
    );
}

#[test]
fn bounds_of_type_definitions() {
    let text = "\
package p is
  constant n : integer := 4;
  constant pi : real := 3.14;
  type days is (mon, tue, wed, thu);
  type work is (mon, tue, wed);
  type ok1 is range 0 to n - 1;
  type ok2 is range -1.0 to 1.0;
  type ok3 is array (0 to n - 1, 'a' to 'z') of bit;
  type ok4 is array (natural range <>, days range <>) of bit;
  type ok5 is array (tue to thu) of bit;
  type r1 is range 1.0 to 9;
  type r2 is range false to true;
  type r3 is range \"000\" to (1 + 1);
  type a1 is array (0 to 'B') of integer;
  type a2 is array (integer range <>, 1 to 2) of bit;
  type a3 is array (mon to wed) of integer;
  type a4 is array (positive to 7) of integer;
  type a5 is array (5, 2) of bit;
  type a6 is array (0 to pi) of bit;
end package;
";
    assert_eq!(
        findings(text, &["sema/constraint"]),
        [
            "test.vhd:11: sema/constraint: the bounds of a range type are of one type: `real` and `integer` are mixed",
            "test.vhd:12: sema/constraint: a bound of a range type is an integer or a real, not an enumeration",
            "test.vhd:12: sema/constraint: a bound of a range type is an integer or a real, not an enumeration",
            "test.vhd:13: sema/constraint: a bound of a range type is an integer or a real, not a string",
            "test.vhd:14: sema/constraint: the bounds of an index range are of one type: `integer` and `character` are mixed",
            "test.vhd:15: sema/constraint: an array type has all its indexes unconstrained (`range <>`) or none",
            "test.vhd:16: sema/constraint: the bounds of this index range do not name one enumeration type",
            "test.vhd:17: sema/constraint: a bound of an index range is a discrete value, not a type",
            "test.vhd:18: sema/constraint: an index is a range or a discrete type, not a value",
            "test.vhd:18: sema/constraint: an index is a range or a discrete type, not a value",
            "test.vhd:19: sema/constraint: a bound of an index range is a discrete value, not a real",
        ]
    );
}

#[test]
fn attribute_specifications_declared_typed_placed_and_ordered() {
    let text = "entity test is
  attribute a : integer;
  attribute a of test : entity is 1;
end entity;
architecture rtl of test is
  attribute r : real;
  signal s1, s2, s3 : bit;
  attribute r of s1 : signal is 1.0;
  attribute r of s2 : signal is 10;
  attribute r of others : signal is 2.0;
  attribute r of s3 : signal is 3.0;
  attribute a of s3 : signal is 1.5;
  attribute missing of s3 : signal is 1;
  attribute a of test : entity is 2;
  attribute a of rtl : architecture is 3;
begin
  b : block
    attribute a of rtl : architecture is 4;
  begin
  end block;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/attribute-specification"]),
        [
            "test.vhd:9: sema/attribute-specification: `r` is of type real: this value is an integer",
            "test.vhd:11: sema/attribute-specification: `r` is already specified for `others` or `all` of this class: that specification is the last",
            "test.vhd:12: sema/attribute-specification: `a` is of type integer: this value is a real",
            "test.vhd:13: sema/attribute-specification: `missing` is not a declared attribute",
            "test.vhd:14: sema/attribute-specification: the attribute of `test` is specified in the declarative part of that unit",
            "test.vhd:18: sema/attribute-specification: the attribute of `rtl` is specified in the declarative part of that unit",
        ]
    );
}

#[test]
fn an_attribute_from_an_unknown_library_is_not_reported_undeclared() {
    let text = "library foo;
use foo.attrs.all;
entity test is
  signal s : bit;
  attribute mark_debug of s : signal is \"true\";
end entity;
";
    assert!(findings(text, &["sema/attribute-specification"]).is_empty());
}

#[test]
fn units_and_labels_have_no_value() {
    let text = "entity test is end entity;
architecture rtl of test is
  type t is range rtl to 3;
  signal s : integer;
  type pair is record rtl, b : integer; end record;
  signal r : pair;
  function f return integer is
  begin
    return rtl;
  end function;
begin
  b : block
    signal x : integer;
  begin
    x <= 1;
  end block;
  s <= b;
  s <= b.x + 1;
  p : process
    variable v : integer;
  begin
    v := test;
    v := p.v;
    r := (rtl => 1, b => 2);
    report p'path_name;
    wait;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/no-value", "sema/constraint"]),
        [
            "test.vhd:3: sema/constraint: a bound of a range type is an integer or a real, not a unit or label",
            "test.vhd:9: sema/no-value: `rtl` is an architecture: it has no value",
            "test.vhd:17: sema/no-value: `b` is a label: it has no value",
            "test.vhd:22: sema/no-value: `test` is an entity: it has no value",
        ]
    );
}

/// A state machine whose `case` has `when others` and `choices` for
/// states of `(IDLE, SPARE, RUN, WAIT_ACK, DONE)`.
fn fsm_case(choices: &str) -> String {
    format!(
        "library ieee;
use ieee.std_logic_1164.all;
entity e is
  port (clk, go : in std_logic);
end entity;
architecture rtl of e is
  type state_t is (IDLE, SPARE, RUN, WAIT_ACK, DONE);
  signal state : state_t := IDLE;
begin
  process (clk)
  begin
    if rising_edge(clk) then
      case state is
{choices}        when others =>
          state <= IDLE;
      end case;
    end if;
  end process;
end architecture;
"
    )
}

#[test]
fn fsm_missing_states_and_their_two_fixes() {
    let rule = "sema/fsm-missing-state";
    let text = fsm_case(
        "        when IDLE =>
          if go = '1' then state <= RUN; end if;
        when RUN =>
          state <= WAIT_ACK;
",
    );
    // On each missing literal, in source order.
    let message = |state: &str| {
        format!(
            "test.vhd:7: sema/fsm-missing-state: state `{state}` has no `when` of its own: `when others` takes it in the `case` on `state` at line 13"
        )
    };
    let (lines, diagnostics) = run(&[("test.vhd", &text)], &only(&[rule]));
    assert_eq!(
        lines,
        [message("SPARE"), message("WAIT_ACK"), message("DONE")]
    );
    let column = |d: &Diagnostic| &text[std::ops::Range::<usize>::from(d.range)];
    assert_eq!(
        diagnostics.iter().map(column).collect::<Vec<_>>(),
        ["SPARE", "WAIT_ACK", "DONE"]
    );
    // One alternative doing what `when others` does, for all of them:
    // nothing changes, and `--fix` applies it once.
    let (fixed_text, applied) =
        apply_fixes(&text, diagnostics.iter().filter_map(|d| d.fix.as_ref()));
    assert_eq!(applied, 1);
    assert!(
        fixed_text.contains(
            "          state <= WAIT_ACK;
        when SPARE | WAIT_ACK | DONE =>
          state <= IDLE;
        when others =>"
        ),
        "{fixed_text}"
    );
    // Or a state nothing names leaves the type, alone or with the other
    // unused ones; `WAIT_ACK` is assigned.
    assert!(diagnostics[1].also.is_empty());
    let titles: Vec<&str> = diagnostics[2]
        .also
        .iter()
        .map(|f| f.title.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            "Remove the unused state `DONE` from `state_t`",
            "Remove the 2 unused states from `state_t`"
        ]
    );
    assert!(diagnostics[2].also.iter().all(|f| !f.safe));
    let removed = |d: &Diagnostic, i: usize| apply_fixes(&text, Some(&d.also[i])).0;
    let done = removed(&diagnostics[2], 0);
    assert!(
        done.contains("type state_t is (IDLE, SPARE, RUN, WAIT_ACK);"),
        "{done}"
    );
    let spare = removed(&diagnostics[0], 0);
    assert!(
        spare.contains("type state_t is (IDLE, RUN, WAIT_ACK, DONE);"),
        "{spare}"
    );
    for d in [&diagnostics[0], &diagnostics[2]] {
        let all = removed(d, 1);
        assert!(
            all.contains("type state_t is (IDLE, RUN, WAIT_ACK);"),
            "{all}"
        );
    }

    // Every state named, or no `when others` (`sema/incomplete-case`'s).
    let all = fsm_case(
        "        when IDLE | SPARE | RUN => null;
        when WAIT_ACK | DONE => null;
",
    );
    assert!(findings(&all, &[rule]).is_empty());
    let no_others = text.replace("        when others =>\n          state <= IDLE;\n", "");
    assert!(findings(&no_others, &[rule]).is_empty());
}

#[test]
fn fsm_missing_state_removal_needs_the_type_in_the_unit() {
    let pkg = "package p is
  type state_t is (IDLE, RUN, DONE);
end package;
";
    let text = "library ieee;
use ieee.std_logic_1164.all;
use work.p.all;
entity e is
  port (clk : in std_logic);
end entity;
architecture rtl of e is
  signal state : state_t;
begin
  process (clk)
  begin
    if rising_edge(clk) then
      case state is
        when IDLE => state <= RUN;
        when others => state <= IDLE;
      end case;
    end if;
  end process;
end architecture;
";
    let (lines, diagnostics) = run(
        &[("p.vhd", pkg), ("test.vhd", text)],
        &only(&["sema/fsm-missing-state"]),
    );
    // The literals are in another file: on the `case`.
    assert_eq!(
        lines,
        [
            "test.vhd:13: sema/fsm-missing-state: `when others` takes states `RUN`, `DONE` of `state_t`: give every state its own `when`"
        ]
    );
    assert!(diagnostics[0].fix.is_some());
    // Another file may use `DONE`.
    assert!(diagnostics[0].also.is_empty());
}

#[test]
fn read_only_objects_as_actuals_of_written_parameters() {
    let text = "entity test is port (a : in integer); end entity;
architecture rtl of test is
  procedure copy (variable vi : in integer; variable vo : out integer) is begin vo := vi; end;
  procedure drive (signal so : inout integer) is begin end;
  procedure look (signal si : in integer) is begin end;
  constant c : integer := 1;
  type arr is array (0 to 3) of integer;
begin
  process
    variable v : integer;
    variable w : arr;
  begin
    for i in 0 to 1 loop
      copy(i, v);
      copy(6, i);
      copy(c, w(i));
      copy(vo => c, vi => 1);
    end loop;
    drive(a);
    look(a);
    wait;
  end process;
end architecture;
";
    assert_eq!(
        findings(text, &["sema/read-only-target"]),
        [
            "test.vhd:15: sema/read-only-target: `i` is a loop parameter and cannot be the actual of an `out` or `inout` parameter",
            "test.vhd:17: sema/read-only-target: `c` is a constant and cannot be the actual of an `out` or `inout` parameter",
        ]
    );
}

#[test]
fn aliases_of_the_type_of_their_object() {
    let text = "entity test is end entity;
architecture rtl of test is
  type t is range 1 to 10;
  subtype small is integer range 0 to 3;
  signal count : integer;
  signal b : bit;
  signal v : bit_vector(0 to 3);
  alias a1 : bit is count;
  alias a2 : t is t;
  alias a3 : small is count;
  alias a4 : bit_vector(3 downto 0) is v;
  alias a5 : integer is b;
  alias a6 is count;
begin
end architecture;
";
    assert_eq!(
        findings(text, &["sema/alias"]),
        [
            "test.vhd:8: sema/alias: `count` is of type `integer`: the subtype of its alias must be of that type",
            "test.vhd:9: sema/alias: `t` is not an object: its alias cannot have a subtype indication",
            "test.vhd:12: sema/alias: `b` is of type `bit`: the subtype of its alias must be of that type",
        ]
    );
    let grid = "entity test is end entity;
architecture rtl of test is
  type grid is array (natural range <>, natural range <>) of bit;
  signal g : grid(0 to 1, 0 to 1);
  alias a1 : grid is g;
  alias a2 is g;
begin
end architecture;
";
    assert_eq!(
        run(&[("test.vhd", grid)], &only_93(&["sema/alias"])).0,
        [
            "test.vhd:5: sema/alias: `g` is a multidimensional array: before VHDL-2008 its alias takes no subtype indication"
        ]
    );
    assert!(findings(grid, &["sema/alias"]).is_empty());
}

#[test]
fn names_that_must_be_static() {
    let text = "entity test is port (q : out bit; n : in integer); end entity;
architecture rtl of test is
  component c is port (a : in bit); end component; component d is generic (x, y : integer); end component;
  constant k : integer := 1;
  signal a, b : bit_vector(0 to 3);
  signal i : integer;
begin
  u1 : c port map (a(i));
  u2 : c port map (a => a(k));
  u4 : c port map (a => a(a'high));
  g : for j in 0 to 1 generate
    u3 : c port map (a(j));
  end generate;
  process (a(n), b(0 to k), b(0 to i))
    variable v : integer;
    variable w : bit_vector(0 to 1);
  begin
    wait on a(v);
    for m in 0 to 1 loop wait on a(m); end loop;
    (a(v), b(k)) <= w;
    (a(1), a(1)) <= w;
    (q, q) <= w;
  end process;
  u5 : d generic map (i, y => a'length);
end architecture;
";
    assert_eq!(
        run(
            &[("test.vhd", text)],
            &only_93(&["sema/static-name", "sema/association"])
        )
        .0,
        [
            "test.vhd:8: sema/static-name: the actual of a port must be a static name: its index reads `i`, a signal",
            "test.vhd:14: sema/static-name: a name in a sensitivity list must be a static name: its index reads `n`, a port",
            "test.vhd:14: sema/static-name: a name in a sensitivity list must be a static name: its index reads `i`, a signal",
            "test.vhd:18: sema/static-name: a name in a sensitivity list must be a static name: its index reads `v`, a variable",
            "test.vhd:19: sema/static-name: a name in a sensitivity list must be a static name: its index reads `m`, a loop parameter",
            "test.vhd:20: sema/static-name: an element of an aggregate target must be a static name: its index reads `v`, a variable",
            "test.vhd:21: sema/association: `a(1)` is assigned twice by this aggregate",
            "test.vhd:22: sema/association: `q` is assigned twice by this aggregate",
            "test.vhd:24: sema/static-name: the actual of a generic is a static expression: `i` is a signal",
        ]
    );
}

#[test]
fn parameter_classes_and_bit_conditions() {
    let text = "library ieee; use ieee.std_logic_1164.all;
entity test is end entity;
architecture rtl of test is
  procedure p1 (a : out real; signal b : out real; variable c : inout real; d, e : inout real) is
  begin
    a <= 1.0;
    b <= 1.0;
    c <= 1.0;
    e <= 1.0;
    b := 1.0;
  end procedure;
  signal s : std_ulogic;
begin
  process
    variable k : bit;
    variable ok : boolean;
  begin
    assert k;
    assert ok;
    if ok then end if;
    while k loop end loop;
    wait;
  end process;
end architecture;
";
    assert_eq!(
        run(
            &[("test.vhd", text)],
            &only_93(&["sema/assignment-kind", "sema/standard-feature"])
        )
        .0,
        [
            "test.vhd:6: sema/assignment-kind: `a` is a variable parameter: assign it with `:=`",
            "test.vhd:8: sema/assignment-kind: `c` is a variable parameter: assign it with `:=`",
            "test.vhd:9: sema/assignment-kind: `e` is a variable parameter: assign it with `:=`",
            "test.vhd:10: sema/assignment-kind: `b` is a signal parameter: assign it with `<=`",
            "test.vhd:18: sema/standard-feature: `k` is of type `bit`: a condition of that type requires VHDL-2008",
            "test.vhd:21: sema/standard-feature: `k` is of type `bit`: a condition of that type requires VHDL-2008",
        ]
    );
}

#[test]
fn state_type_fix_makes_an_enumeration() {
    let text = "library ieee; use ieee.std_logic_1164.all;
entity test is port (clk, rst, go : in std_logic; busy : out std_logic); end entity;
architecture rtl of test is
  constant IDLE : std_logic_vector(1 downto 0) := \"00\";
  constant RUN  : std_logic_vector(1 downto 0) := \"01\";
  constant DONE : std_logic_vector(1 downto 0) := b\"10\";
  signal state, next_state : std_logic_vector(1 downto 0) := \"00\";
begin
  process (clk, rst) begin
    if rst = '1' then state <= (others => '0');
    elsif rising_edge(clk) then null;
    end if;
  end process;
  process (clk) begin
    if rising_edge(clk) then
      next_state <= state;
      case state is
        when IDLE => if go = '1' then state <= RUN; end if;
        when RUN => state <= \"10\";
        when others => state <= IDLE;
      end case;
    end if;
  end process;
  busy <= '1' when state /= IDLE else '0';
end architecture;
";
    assert_eq!(
        fixed(text, "sema/state-type"),
        "library ieee; use ieee.std_logic_1164.all;
entity test is port (clk, rst, go : in std_logic; busy : out std_logic); end entity;
architecture rtl of test is
  type state_t is (IDLE, RUN, DONE);
  signal state, next_state : state_t := IDLE;
begin
  process (clk, rst) begin
    if rst = '1' then state <= IDLE;
    elsif rising_edge(clk) then null;
    end if;
  end process;
  process (clk) begin
    if rising_edge(clk) then
      next_state <= state;
      case state is
        when IDLE => if go = '1' then state <= RUN; end if;
        when RUN => state <= DONE;
        when others => state <= IDLE;
      end case;
    end if;
  end process;
  busy <= '1' when state /= IDLE else '0';
end architecture;
"
    );
}

#[test]
fn state_type_without_fix_when_the_vector_is_needed() {
    // `o <= enc` needs the vector: no enumeration can take its place.
    let text = RTL.replace("  o <= rb;", "  o <= rb;\n  o(1 downto 0) <= enc;");
    let (lines, diagnostics) = run(&[("test.vhd", &text)], &only(&["sema/state-type"]));
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(diagnostics[0].fix.is_none());
    // The plain RTL case gets one.
    let fixed = fixed(RTL, "sema/state-type");
    assert!(
        fixed.contains("  type enc_t is (S0, S1);\n  signal enc : enc_t;\n"),
        "{fixed}"
    );
    assert!(!fixed.contains("constant S0"), "{fixed}");
}
