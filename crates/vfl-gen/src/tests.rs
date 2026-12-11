use super::*;
use vfl_syntax::parse;

/// The format defaults before block alignment, which the expected texts
/// below are laid out with.
fn legacy() -> Config {
    let mut config = Config::default();
    config.format.indent = 2;
    config.format.align.scope = vfl_config::AlignScope::Contiguous;
    config.format.align.semicolon = false;
    config
}

const COUNTER: &str = "\
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity counter is
  generic (
    WIDTH : natural := 8;  -- bits
    STEP  : positive
  );
  port (
    clk, rst_n : in  std_logic;
    en         : in  std_logic := '1';
    q          : out unsigned(WIDTH - 1 downto 0)
  );
end entity counter;

architecture rtl of counter is
begin
  process (clk, rst_n)
  begin
    if rst_n = '0' then
      q <= (others => '0');
    elsif rising_edge(clk) then
      if en = '1' then
        q <= q + STEP;
      end if;
    end if;
  end process;
end architecture rtl;
";

fn entity(text: &str) -> Entity {
    let root = parse(text, Standard::Vhdl2008).syntax();
    let unit = entity_units(&root).next().unwrap();
    let mut entity = Entity::from_unit(&unit, "work").unwrap();
    for unit in root.children() {
        entity.learn_from(&unit);
    }
    entity
}

#[test]
fn reads_generics_and_ports() {
    let e = entity(COUNTER);
    assert_eq!(e.name, "counter");
    let generics: Vec<_> = e
        .generics
        .iter()
        .map(|g| (&*g.name, g.default.as_deref()))
        .collect();
    assert_eq!(generics, [("WIDTH", Some("8")), ("STEP", None)]);
    let ports: Vec<_> = e
        .ports
        .iter()
        .map(|p| (&*p.name, p.mode, &*p.subtype, p.default.as_deref()))
        .collect();
    assert_eq!(
        ports,
        [
            ("clk", Mode::In, "std_logic", None),
            ("rst_n", Mode::In, "std_logic", None),
            ("en", Mode::In, "std_logic", Some("'1'")),
            ("q", Mode::Out, "unsigned(WIDTH - 1 downto 0)", None),
        ]
    );
    assert_eq!(
        e.context,
        [
            "library ieee;",
            "use ieee.std_logic_1164.all;",
            "use ieee.numeric_std.all;"
        ]
    );
}

#[test]
fn instance_follows_the_format_config() {
    let e = entity(COUNTER);
    let config = legacy();
    assert_eq!(
        instance(&e, &config).unwrap(),
        "\
u_counter : entity work.counter
  generic map (
    WIDTH => WIDTH,
    STEP  => STEP
  )
  port map (
    clk   => clk,
    rst_n => rst_n,
    en    => en,
    q     => q
  );
"
    );
    let mut config = legacy();
    config.format.keyword_case = vfl_config::Case::Upper;
    config.format.indent = 4;
    config.generate.instance_label = "i_{entity}".into();
    let out = component_instance(&e, &config).unwrap();
    assert!(
        out.starts_with("i_counter : counter\n    GENERIC MAP (\n        WIDTH => WIDTH,"),
        "{out}"
    );
}

#[test]
fn component_matches_the_entity() {
    let e = entity(COUNTER);
    assert_eq!(
        component(&e, &legacy()).unwrap(),
        "\
component counter is
  generic (
    WIDTH : natural := 8;
    STEP  : positive
  );
  port (
    clk   : in  std_logic;
    rst_n : in  std_logic;
    en    : in  std_logic := '1';
    q     : out unsigned(WIDTH - 1 downto 0)
  );
end component counter;
"
    );
}

#[test]
fn testbench_drives_clock_and_reset() {
    let e = entity(COUNTER);
    let out = testbench(&e, &legacy()).unwrap();
    insta_like(
        &out,
        "\
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity counter_tb is
end entity counter_tb;

architecture sim of counter_tb is
  constant WIDTH : natural  := 8;
  constant STEP  : positive := 1; -- TODO: choose a value

  constant CLK_PERIOD : time := 10 ns;

  component counter is
    generic (
      WIDTH : natural := 8;
      STEP  : positive
    );
    port (
      clk   : in  std_logic;
      rst_n : in  std_logic;
      en    : in  std_logic := '1';
      q     : out unsigned(WIDTH - 1 downto 0)
    );
  end component counter;

  signal clk   : std_logic := '0';
  signal rst_n : std_logic := '0';
  signal en    : std_logic := '1';
  signal q     : unsigned(WIDTH - 1 downto 0);

  signal done : boolean := false;
begin
  dut : counter
    generic map (
      WIDTH => WIDTH,
      STEP  => STEP
    )
    port map (
      clk   => clk,   -- in
      rst_n => rst_n, -- in
      en    => en,    -- in
      q     => q      -- out
    );

  clk <= not clk after CLK_PERIOD / 2 when not done else '0';

  reset_gen : process
  begin
    rst_n <= '0';
    for i in 1 to 5 loop
      wait until rising_edge(clk);
    end loop;
    rst_n <= '1';
    wait;
  end process reset_gen;

  stimulus : process
  begin
    wait until rst_n = '1';

    -- TODO: drive the inputs and check the outputs.
    en <= '1';
    for i in 1 to 100 loop
      wait until rising_edge(clk);
    end loop;

    report \"counter_tb: done\";
    done <= true;
    std.env.stop;
    wait;
  end process stimulus;
end architecture sim;
",
    );
    // The testbench is valid VHDL.
    assert!(parse(&out, Standard::Vhdl2008).errors().is_empty());
}

#[test]
fn testbench_dut_as_entity_or_from_another_library() {
    let mut e = entity(COUNTER);
    let mut config = legacy();
    config.generate.testbench_dut = vfl_config::TestbenchDut::Entity;
    let out = testbench(&e, &config).unwrap();
    assert!(!out.contains("component"), "{out}");
    assert!(out.contains("dut : entity work.counter"), "{out}");
    assert!(out.contains("q     => q      -- out"), "{out}");

    e.library = "lib_a".into();
    let out = testbench(&e, &legacy()).unwrap();
    assert!(
        out.contains("for dut : counter use entity lib_a.counter;"),
        "{out}"
    );
    assert!(parse(&out, Standard::Vhdl2008).errors().is_empty(), "{out}");
}

#[test]
fn reset_level_from_prefix_or_suffix() {
    let e = entity(
        "entity e is port (clk, nreset, n_rst, nrst2, rst, rst_n, areset, rst_in : in bit); end;",
    );
    let levels: Vec<(String, bool)> = e
        .resets(&GenerateConfig::default())
        .unwrap()
        .into_iter()
        .map(|r| (r.name, r.active_low))
        .collect();
    let expected = [
        ("nreset", true),
        ("n_rst", true),
        ("nrst2", true),
        ("rst", false),
        ("rst_n", true),
        ("areset", false),
        ("rst_in", false),
    ];
    assert_eq!(levels, expected.map(|(n, l)| (n.to_owned(), l)).to_vec());
    let out = testbench(&e, &legacy()).unwrap();
    assert!(out.contains("wait until nreset = '1' and"), "{out}");
}

fn insta_like(actual: &str, expected: &str) {
    if actual != expected {
        panic!("expected:\n{expected}\nactual:\n{actual}");
    }
}

#[test]
fn names_alone_find_clocks_and_resets() {
    let e = entity(
        "entity e is port (sys_clk : in bit; clk_en : in bit; areset : in bit; rstn : in bit; d : in bit_vector); end;",
    );
    let config = GenerateConfig::default();
    let clocks: Vec<_> = e
        .clocks(&config)
        .unwrap()
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(clocks, ["sys_clk"]);
    let resets = e.resets(&config).unwrap();
    assert_eq!(
        resets,
        [
            Reset {
                name: "areset".into(),
                active_low: false
            },
            Reset {
                name: "rstn".into(),
                active_low: true
            },
        ]
    );
    let out = testbench(&e, &legacy()).unwrap();
    assert!(
        out.contains(
            "signal d       : bit_vector(7 downto 0) := (others => '0'); -- TODO: the width"
        ),
        "{out}"
    );
    assert!(parse(&out, Standard::Vhdl2008).errors().is_empty(), "{out}");
}

#[test]
fn vhdl93_testbench_stops_by_starving_events() {
    let e = entity("entity e is port (clk : in bit); end;");
    let mut config = legacy();
    config.project.standard = vfl_config::StandardSetting::Vhdl1993;
    let out = testbench(&e, &config).unwrap();
    assert!(!out.contains("std.env"), "{out}");
    assert!(out.contains("done <= true;"));
    assert!(parse(&out, Standard::Vhdl1993).errors().is_empty(), "{out}");
}

#[test]
fn entity_without_ports_or_clock() {
    let e = entity("entity top is generic (type T; function f return T is <>); end;");
    let out = testbench(&e, &legacy()).unwrap();
    assert!(parse(&out, Standard::Vhdl2008).errors().is_empty(), "{out}");
    assert!(out.contains("subtype T is integer;"), "{out}");
    let inst = instance(&e, &legacy()).unwrap();
    assert_eq!(
        inst,
        "u_top : entity work.top\n  generic map (\n    T => T\n  );\n"
    );
    let comp = component(&e, &legacy()).unwrap();
    assert!(comp.contains("function f return T is <>"), "{comp}");
}

#[test]
fn invalid_patterns_are_reported() {
    let e = entity(COUNTER);
    let mut config = legacy();
    config.generate.clock_pattern = "(".into();
    let err = testbench(&e, &config).unwrap_err();
    assert!(
        err.to_string()
            .starts_with("invalid generate.clock_pattern"),
        "{err}"
    );
}

#[test]
fn placeholder_replaces_guessed_values() {
    let e = entity(COUNTER);
    let mut config = legacy();
    config.generate.placeholder = "TODO".into();
    let inst = instance(&e, &config).unwrap();
    assert!(
        inst.contains("WIDTH => TODO,") && inst.contains("q     => TODO"),
        "{inst}"
    );
    let tb = testbench(&e, &config).unwrap();
    // A generic without default and the data inputs; the DUT keeps its signals.
    assert!(tb.contains("STEP  : positive := TODO; -- TODO"), "{tb}");
    assert!(tb.contains("en <= TODO;"), "{tb}");
    assert!(tb.contains("q     => q"), "{tb}");
    assert!(tb.contains("constant WIDTH : natural  := 8;"), "{tb}");
}

const PACKAGE: &str = "\
library ieee;
use ieee.std_logic_1164.all;
package p is
  constant c : integer;
  type pt is protected
    procedure inc(n : natural := 1);
    impure function get return integer;
  end protected pt;
  function f(a : std_logic_vector; b : integer) return std_logic_vector;
  procedure q(signal s : out std_logic);
  function g return boolean;
end package p;
package body p is
  function g return boolean is
  begin
    return true;
  end function;
end package body p;
";

fn package_units(text: &str) -> (SyntaxNode, SyntaxNode) {
    let root = parse(text, Standard::Vhdl2008).syntax();
    let find = |kind| root.descendants().find(|n| n.kind() == kind).unwrap();
    let (decl, body) = (
        find(SyntaxKind::PACKAGE_DECL),
        find(SyntaxKind::PACKAGE_BODY),
    );
    (decl, body)
}

#[test]
fn body_stubs_complete_what_the_body_lacks() {
    let (decl, body) = package_units(PACKAGE);
    let defined = body_defines([&body]);
    assert_eq!(defined, ["s:g"]);
    let stubs = body_stubs(&decl, &defined, &legacy()).unwrap();
    assert_eq!(
        stubs,
        "  constant c : integer := 0;

  type pt is protected body
    procedure inc(n : natural := 1) is
    begin
      -- TODO: implement inc
      null;
    end procedure inc;
    impure function get return integer is
    begin
      -- TODO: implement get
      return 0;
    end function get;
  end protected body pt;

  function f(a : std_logic_vector; b : integer) return std_logic_vector is
  begin
    -- TODO: implement f
    return (others => '0');
  end function f;

  procedure q(signal s : out std_logic) is
  begin
    -- TODO: implement q
    null;
  end procedure q;
"
    );
    // A complete body needs nothing.
    let all = ["s:f", "s:q", "s:g", "c:c", "p:pt"].map(String::from);
    assert_eq!(body_stubs(&decl, &all, &legacy()).unwrap(), "");
    assert!(needs_body(&decl));
}

#[test]
fn package_body_has_a_stub_for_everything() {
    let (decl, _) = package_units(PACKAGE);
    let body = package_body(&decl, &legacy()).unwrap();
    assert!(body.starts_with("package body p is\n"), "{body}");
    assert!(body.ends_with("end package body p;\n"), "{body}");
    assert!(body.contains("function g return boolean is"), "{body}");
    // What it generates parses.
    assert!(
        parse(&body, Standard::Vhdl2008).errors().is_empty(),
        "{body}"
    );
}

#[test]
fn component_package_declares_every_entity_with_ports() {
    let tb = "entity counter_tb is end;";
    let other = "library ieee;\nuse ieee.std_logic_1164.all;\nentity adder is port (a, b : in std_logic; s : out std_logic); end;";
    let roots: Vec<SyntaxNode> = [COUNTER, tb, other]
        .iter()
        .map(|t| parse(t, Standard::Vhdl2008).syntax())
        .collect();
    let path = std::path::Path::new("x.vhd");
    let sources: Vec<Source> = roots
        .iter()
        .map(|root| Source {
            path,
            root: root.clone(),
            libraries: vec!["lib".into()],
        })
        .collect();
    let text = component_package("lib_components", "lib", &sources, &legacy()).unwrap();
    assert!(
        text.starts_with(
            "library ieee;\nuse ieee.std_logic_1164.all;\nuse ieee.numeric_std.all;\n\npackage lib_components is\n"
        ),
        "{text}"
    );
    let adder = text.find("component adder").unwrap();
    let counter = text.find("component counter").unwrap();
    assert!(adder < counter, "{text}");
    assert!(!text.contains("counter_tb"), "{text}");
    assert!(
        parse(&text, Standard::Vhdl2008).errors().is_empty(),
        "{text}"
    );
    assert!(component_package("x", "other", &sources, &legacy()).is_err());
}
