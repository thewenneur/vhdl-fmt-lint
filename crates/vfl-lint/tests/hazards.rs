//! The hazard rules (`sema/integer-overflow` and the others of
//! `vfl-sema`'s `code/hazards`, `vendor/inference`, `sema/logic-depth`,
//! `project/*`, `doc/stale-reference`): what each reports and what it
//! leaves alone.

use std::path::PathBuf;
use std::sync::Arc;

use vfl_config::Config;
use vfl_lint::{FileSettings, Target, apply_fixes, lint};
use vfl_sema::{Analysis, FileInput};
use vfl_syntax::{Standard, parse};

/// The findings of `files` with `config`, as `file:line: rule: message`,
/// and the fixes of each.
fn run_with(
    files: &[(&str, &str)],
    config: &str,
    target: Option<&Target>,
) -> Vec<(String, Option<vfl_lint::Fix>)> {
    run_also(files, config, target)
        .into_iter()
        .map(|(m, fix, _)| (m, fix))
        .collect()
}

/// [`run_with`], with each finding's other fixes.
fn run_also(
    files: &[(&str, &str)],
    config: &str,
    target: Option<&Target>,
) -> Vec<(String, Option<vfl_lint::Fix>, Vec<vfl_lint::Fix>)> {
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
            root: Some(std::path::Path::new("/p")),
            library_conflicts: &[],
            target,
        })
        .collect();
    let result = lint(&analysis, &settings);
    assert!(
        result.config_errors.is_empty(),
        "{:?}",
        result.config_errors
    );
    result
        .diagnostics
        .iter()
        .map(|d| {
            let file = &analysis.files()[d.file as usize];
            let at = file.line_index.line_col(&file.text, d.range.start());
            (
                format!(
                    "{}:{}: {}: {}",
                    file.path.display(),
                    at.line + 1,
                    d.rule,
                    d.message
                ),
                d.fix.clone(),
                d.also.clone(),
            )
        })
        .collect()
}

/// A config with the `none` preset and `rule` at `warn`, with `options`.
fn only(rule: &str, options: &str) -> String {
    if options.is_empty() {
        format!("[lint]\npreset = \"none\"\n[lint.rules]\n\"{rule}\" = \"warn\"\n")
    } else {
        format!(
            "[lint]\npreset = \"none\"\n[lint.rules]\n\"{rule}\" = {{ level = \"warn\", {options} }}\n"
        )
    }
}

/// The findings of `rule` in one file, `test.vhd`.
fn findings(text: &str, rule: &str) -> Vec<String> {
    run_with(&[("/p/test.vhd", text)], &only(rule, ""), None)
        .into_iter()
        .map(|(l, _)| l)
        .collect()
}

/// The lines the findings of `rule` are on.
#[track_caller]
fn lines(text: &str, rule: &str) -> Vec<u32> {
    findings(text, rule)
        .iter()
        .map(|l| l.split(':').nth(1).unwrap().parse().unwrap())
        .collect()
}

/// `text` with the fix of its only finding of `rule` applied.
#[track_caller]
fn fixed(text: &str, rule: &str) -> String {
    let found = run_with(&[("/p/test.vhd", text)], &only(rule, ""), None);
    let [(_, fix)] = found.as_slice() else {
        panic!("expected one finding: {found:#?}");
    };
    apply_fixes(text, fix.as_ref()).0
}

/// An architecture `rtl` of an entity with ports, with `decls` and
/// `body`.
fn rtl(ports: &str, decls: &str, body: &str) -> String {
    format!(
        "library ieee;\nuse ieee.std_logic_1164.all;\nuse ieee.numeric_std.all;\n\
         entity test is\n  port (\n{ports}\n  );\nend entity;\n\
         architecture rtl of test is\n{decls}\nbegin\n{body}\nend architecture;\n"
    )
}

const CLK: &str = "    clk : in std_logic;\n    rst : in std_logic";

// ---- N18 vendor/inference ------------------------------------------------------

const RAM: &str = "  type mem_t is array (0 to 1023) of std_logic_vector(15 downto 0);
  signal mem : mem_t;
  signal sr : std_logic_vector(15 downto 0);
  signal p : unsigned(31 downto 0);";

fn ram_body(reset_memory: bool) -> String {
    format!(
        "  process (clk) begin
    if rising_edge(clk) then
      if rst = '1' then
        {}
        sr <= (others => '0');
      else
        mem(to_integer(addr)) <= d;
        sr <= sr(14 downto 0) & d(0);
        p <= a * b;
      end if;
    end if;
  end process;
  q <= mem(to_integer(addr));",
        if reset_memory {
            "mem <= (others => (others => '0'));"
        } else {
            "null;"
        }
    )
}

const RAM_PORTS: &str = "    clk : in std_logic;\n    rst : in std_logic;
    addr : in unsigned(9 downto 0);
    d : in std_logic_vector(15 downto 0);
    a, b : in unsigned(31 downto 0);
    q : out std_logic_vector(15 downto 0)";

#[test]
fn inference_on_amd() {
    let text = rtl(RAM_PORTS, RAM, &ram_body(true));
    let found = run_with(
        &[("/p/test.vhd", &text)],
        &only("vendor/inference", "family = \"artix7\""),
        None,
    );
    let found: Vec<&str> = found.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(found.len(), 4, "{found:#?}");
    assert!(
        found[0].contains("`mem` (1024 x 16 bits) is reset: block RAM"),
        "{found:#?}"
    );
    assert!(
        found[1].contains("`sr` is a shift register with a reset: AMD 7 series"),
        "{found:#?}"
    );
    assert!(
        found[2].contains("32 x 32-bit multiplication is wider than one AMD 7 series DSP"),
        "{found:#?}"
    );
    assert!(
        found[3].contains("`mem` (1024 x 16 bits) is read without a clock"),
        "{found:#?}"
    );
}

#[test]
fn inference_family_from_vendor_files() {
    let text = rtl(RAM_PORTS, RAM, &ram_body(false));
    let target = Target::parse(&["set_global_assignment -name FAMILY \"Cyclone V\"\n"]);
    let found = run_with(
        &[("/p/test.vhd", &text)],
        &only("vendor/inference", ""),
        Some(&target),
    );
    let found: Vec<&str> = found.iter().map(|(l, _)| l.as_str()).collect();
    // Intel has 27 x 27 DSPs and no SRL; the read without a clock stays.
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].contains("Intel Cyclone V/Arria V DSP"),
        "{found:#?}"
    );
    assert!(found[1].contains("read without a clock"), "{found:#?}");
}

#[test]
fn inference_without_device_only_checks_memory_resets() {
    let text = rtl(RAM_PORTS, RAM, &ram_body(true));
    let found = findings(&text, "vendor/inference");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains(
        "is reset: block RAM contents cannot be reset, so it is built from 16384 flip-flops"
    ));
}

// ---- N1 sema/integer-overflow --------------------------------------------------

#[test]
fn integer_overflow() {
    let text = rtl(
        CLK,
        "  signal cnt : integer range 0 to 9;\n  signal ok : integer range 0 to 9;\n  signal n : natural;",
        "  process (clk) begin
    if rising_edge(clk) then
      cnt <= cnt + 1;
      if ok = 9 then ok <= 0; else ok <= ok + 1; end if;
      n <= n + 1;
    end if;
  end process;",
    );
    let found = findings(&text, "sema/integer-overflow");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains(
            "`cnt` is counted up by 1 with no test of its value around it: past 9 (0 to 9)"
        ),
        "{found:#?}"
    );
}

/// The counters `sema/integer-overflow` reports in `text`.
fn overflowing(text: &str) -> Vec<String> {
    findings(text, "sema/integer-overflow")
        .iter()
        .map(|f| f.split('`').nth(1).unwrap().to_string())
        .collect()
}

#[test]
fn integer_overflow_stopped_by_a_test_elsewhere() {
    let text = rtl(
        CLK,
        "  type state_t is (idle, run, done);
  signal state, next_state, s2 : state_t;
  signal fsm1, fsm2, rel, cond, late, idle_test : integer range 0 to 9;
  signal led : std_logic;",
        "  -- One process: the state changes when the counter reaches 9.
  process (clk) begin
    if rising_edge(clk) then
      case s2 is
        when run =>
          fsm1 <= fsm1 + 1;
          if fsm1 = 9 then s2 <= done; end if;
        when others => s2 <= run;
      end case;
    end if;
  end process;
  -- Two processes: the next state is worked out elsewhere.
  process (clk) begin
    if rising_edge(clk) then
      state <= next_state;
      if state = run then fsm2 <= fsm2 + 1; end if;
      -- Reloaded after the count, in the same process.
      rel <= rel + 1;
      if rel = 9 then rel <= 0; end if;
      -- Tested too late: 12 is past 9.
      late <= late + 1;
      if late = 12 then late <= 0; end if;
      -- Tested in time, but nothing stops the count.
      idle_test <= idle_test + 1;
      if idle_test = 5 then led <= '1'; end if;
    end if;
  end process;
  process (all) begin
    next_state <= state;
    if fsm2 = 9 then next_state <= done; end if;
  end process;
  -- A conditional assignment stops it too.
  process (clk) begin
    if rising_edge(clk) then
      if s2 = idle then cond <= cond + 1; end if;
    end if;
  end process;
  s2 <= done when cond = 9 else s2;",
    );
    assert_eq!(overflowing(&text), ["late", "idle_test"]);
}

#[test]
fn integer_overflow_bounded_by_a_loop() {
    let text = rtl(
        "    v : in std_logic_vector(7 downto 0);\n    y, z : out natural",
        "",
        "  process (v)
    variable ones : integer range 0 to 8;
    variable short : integer range 0 to 7;
  begin
    ones := 0;
    short := 0;
    for i in v'range loop
      if v(i) = '1' then
        ones := ones + 1;
        short := short + 1;
      end if;
    end loop;
    y <= ones;
    z <= short;
  end process;",
    );
    // 8 bits fit `0 to 8`, not `0 to 7`.
    assert_eq!(overflowing(&text), ["short"]);
}

// ---- N2 sema/dont-care-compare -------------------------------------------------

#[test]
fn dont_care_compare() {
    let text = rtl(
        "    op : in std_logic_vector(3 downto 0);\n    y : out std_logic",
        "",
        "  y <= '1' when op = \"1--0\" else '0';
  process (op) begin
    case op is
      when \"1-11\" => null;
      when others => null;
    end case;
    case? op is
      when \"1-11\" => null;
      when others => null;
    end case?;
  end process;",
    );
    assert_eq!(lines(&text, "sema/dont-care-compare"), [13, 16]);
    let fixed = fixed(
        &rtl(
            "    op : in std_logic_vector(3 downto 0);\n    y : out std_logic",
            "",
            "  y <= '1' when op /= \"1--0\" else '0';",
        ),
        "sema/dont-care-compare",
    );
    assert!(
        fixed.contains("when not std_match(op, \"1--0\") else"),
        "{fixed}"
    );
}

// ---- N3 sema/latency-mismatch, N4 sema/handshake ---------------------------------

#[test]
fn latency_mismatch() {
    let ports = "    clk : in std_logic;
    s_data : in std_logic_vector(7 downto 0);
    s_valid : in std_logic;
    m_data : out std_logic_vector(7 downto 0);
    m_valid : out std_logic";
    let decls = "  signal d1, d2 : std_logic_vector(7 downto 0);\n  signal v1 : std_logic;";
    let body = |data: &str| {
        format!(
            "  process (clk) begin
    if rising_edge(clk) then
      v1 <= s_valid;
      d1 <= s_data;
      d2 <= d1;
      m_valid <= v1;
      m_data <= {data};
    end if;
  end process;"
        )
    };
    let found = findings(&rtl(ports, decls, &body("d2")), "sema/latency-mismatch");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("`m_data` is 3 registers after the inputs but `m_valid` is 2"),
        "{found:#?}"
    );
    assert!(findings(&rtl(ports, decls, &body("d1")), "sema/latency-mismatch").is_empty());
}

#[test]
fn handshake() {
    let ports = "    clk : in std_logic;
    m_ready : in std_logic;
    full : in std_logic;
    m_valid : out std_logic";
    let decls = "  signal ok : std_logic;";
    let bad = rtl(
        ports,
        decls,
        "  ok <= m_ready and not full;\n  m_valid <= ok;",
    );
    let found = findings(&bad, "sema/handshake");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("`m_valid` depends on `m_ready` through combinational logic"));
    let good = rtl(
        ports,
        decls,
        "  process (clk) begin\n    if rising_edge(clk) then\n      m_valid <= m_ready;\n    end if;\n  end process;",
    );
    assert!(findings(&good, "sema/handshake").is_empty());
}

// ---- N5 sema/power-of-two-wrap ----------------------------------------------------

#[test]
fn power_of_two_wrap() {
    let text = |assert: &str| {
        format!(
            "library ieee;\nuse ieee.std_logic_1164.all;\nuse ieee.numeric_std.all;\n\
             use ieee.math_real.all;\n\
             entity fifo is\n  generic (DEPTH : positive := 12);\n  port (clk : in std_logic);\nend entity;\n\
             architecture rtl of fifo is\n\
             function clog2(n : positive) return natural is begin return integer(ceil(log2(real(n)))); end;\n\
             signal wr_ptr : unsigned(clog2(DEPTH) - 1 downto 0);\nbegin\n{assert}\
             process (clk) begin\n  if rising_edge(clk) then\n    wr_ptr <= wr_ptr + 1;\n  end if;\nend process;\n\
             end architecture;\n"
        )
    };
    let found = findings(&text(""), "sema/power-of-two-wrap");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("with `DEPTH` = 12, `wr_ptr` reaches 15 past the last entry 11"),
        "{found:#?}"
    );
    let checked = text("assert DEPTH = 2 ** clog2(DEPTH) report \"DEPTH\" severity failure;\n");
    assert!(findings(&checked, "sema/power-of-two-wrap").is_empty());
}

// ---- N6 sema/init-reset-mismatch ---------------------------------------------------

#[test]
fn init_reset_mismatch() {
    let text = rtl(
        CLK,
        "  type state_t is (IDLE, WAIT_CFG, RUN);
  signal state : state_t := IDLE;
  signal count : std_logic_vector(7 downto 0) := x\"00\";",
        "  process (clk) begin
    if rising_edge(clk) then
      if rst = '1' then
        state <= WAIT_CFG;
        count <= (others => '0');
      else
        state <= RUN;
        count <= x\"01\";
      end if;
    end if;
  end process;",
    );
    let found = findings(&text, "sema/init-reset-mismatch");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("`state` starts as `IDLE` (its initial value) but resets to `WAIT_CFG`")
    );
    assert_eq!(
        fixed(&text, "sema/init-reset-mismatch"),
        text.replace("state_t := IDLE", "state_t := WAIT_CFG")
    );
}

// ---- N7 sema/broken-sequence --------------------------------------------------------

#[test]
fn broken_sequence() {
    let text = rtl(
        "    d : in std_logic_vector(3 downto 0);\n    q : out std_logic_vector(3 downto 0)",
        "",
        "  q(0) <= d(0);\n  q(1) <= d(1);\n  q(2) <= d(1);\n  q(3) <= d(3);
  u0 : entity work.test port map (d(0) => d(0), d(1) => d(1), d(2) => d(2), d(3) => d(2), q => open);",
    );
    let found = findings(&text, "sema/broken-sequence");
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].contains("`q(2) <= d(1)` breaks the pattern of its 3 neighbors"),
        "{found:#?}"
    );
    assert!(found[0].contains("`d(2)` expected"), "{found:#?}");
    assert!(found[1].contains("`d(3) => d(2)`"), "{found:#?}");
}

#[test]
fn broken_sequence_in_generates() {
    let ports =
        "    d : in std_logic_vector(3 downto 0);\n    q : out std_logic_vector(3 downto 0)";
    let seq = "    q(0) <= d(0);\n    q(1) <= d(1);\n    q(2) <= d(1);\n    q(3) <= d(3);\n";
    for (open, close) in [
        ("  g : for i in 0 to 0 generate\n", "  end generate;"),
        ("  g : if true generate\n", "  end generate;"),
        (
            "  g : if false generate\n  elsif true generate\n",
            "  end generate;",
        ),
        (
            "  g : if false generate\n  else generate\n",
            "  end generate;",
        ),
        ("  g : case 1 generate\n  when 1 =>\n", "  end generate;"),
    ] {
        let text = rtl(ports, "", &format!("{open}{seq}{close}"));
        let found = findings(&text, "sema/broken-sequence");
        assert_eq!(found.len(), 1, "{open}{found:#?}");
    }
}

// ---- N8 sema/branch-clone, sema/unreachable-branch --------------------------------------------------------------

#[test]
fn branch_clone() {
    let text = rtl(
        "    sel : in std_logic_vector(1 downto 0);\n    a, b, c : in std_logic;\n    y, z : out std_logic",
        "",
        "  process (all) begin
    if sel = \"00\" then y <= a;
    elsif sel = \"01\" then y <= b;
    elsif sel = \"00\" then y <= c;
    end if;
    if a = '1' then z <= b; else z <= b; end if;
    case sel is
      when \"00\" => y <= a;
      when \"01\" => y <= a;
      when others => y <= c;
    end case;
  end process;",
    );
    let unreachable = findings(&text, "sema/unreachable-branch");
    assert_eq!(unreachable.len(), 1, "{unreachable:#?}");
    assert!(
        unreachable[0].contains("same as the one on line"),
        "{unreachable:#?}"
    );
    let found = findings(&text, "sema/branch-clone");
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].contains("every branch of this `if` does the same thing"),
        "{found:#?}"
    );
    assert!(found[1].contains("merge them"), "{found:#?}");
}

// ---- N9, N10, N11, N17: numeric_std ------------------------------------------------------

#[test]
fn numeric_std_traps() {
    let text = rtl(
        "    x : in signed(7 downto 0);\n    u : in unsigned(39 downto 0);\n    w : in unsigned(7 downto 0);\n    y : out signed(3 downto 0);\n    n : out integer",
        "  signal v, v2 : unsigned(7 downto 0);\n  signal s : signed(7 downto 0);\n  signal k : unsigned(7 downto 0);",
        "  y <= resize(x, 4);
  s <= x srl 2;
  n <= to_integer(u);
  v <= to_unsigned(300, 8);
  v2 <= unsigned(w);
  k <= to_unsigned(to_integer(w), 8);",
    );
    let first = |rule| findings(&text, rule);
    let resize = first("sema/signed-resize");
    assert_eq!(resize.len(), 1, "{resize:#?}");
    assert!(resize[0].contains("from 8 to 4 bits keeps the sign bit and the 3 low bits"));
    assert_eq!(lines(&text, "sema/signed-logical-shift"), [19]);
    let overflow = first("sema/conversion-overflow");
    assert_eq!(overflow.len(), 2, "{overflow:#?}");
    assert!(overflow[0].contains("`to_integer` of a 40-bit unsigned value"));
    assert!(overflow[1].contains("300 does not fit in 8 bits (0 to 255)"));
    let redundant = first("sema/redundant-conversion");
    assert_eq!(redundant.len(), 2, "{redundant:#?}");
    assert!(
        redundant[0].contains("`w` is already of type `unsigned`"),
        "{redundant:#?}"
    );
    assert!(
        redundant[1].contains("`resize(w, 8)` does the same"),
        "{redundant:#?}"
    );
    let shift = rtl(
        "    x : in signed(7 downto 0);\n    s : out signed(7 downto 0)",
        "",
        "  s <= x srl 2;",
    );
    assert!(fixed(&shift, "sema/signed-logical-shift").contains("s <= shift_right(x, 2);"));
    let conversion = rtl(
        "    w : in unsigned(7 downto 0);\n    v : out unsigned(7 downto 0)",
        "",
        "  v <= unsigned(w);",
    );
    assert!(fixed(&conversion, "sema/redundant-conversion").contains("v <= w;"));
}

// ---- N12 sema/unused-bits ---------------------------------------------------------------

#[test]
fn unused_bits() {
    let text = rtl(
        "    a, b : in unsigned(15 downto 0);\n    r : out unsigned(15 downto 0)",
        "  signal sum : unsigned(16 downto 0);\n  signal half : unsigned(7 downto 0);\n  signal whole : unsigned(7 downto 0);",
        "  sum <= resize(a, 17) + b;\n  r <= sum(15 downto 0) + half + whole;\n  half(3 downto 0) <= a(3 downto 0);\n  whole <= a(7 downto 0);",
    );
    let found = findings(&text, "sema/unused-bits");
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].contains("bit 16 of `sum` is never read"),
        "{found:#?}"
    );
    assert!(
        found[1].contains("bits 7 downto 4 of `half` are never assigned"),
        "{found:#?}"
    );
    // A generic index reads any bit: only its default is known here.
    let generic = "library ieee;\nuse ieee.std_logic_1164.all;\n\
        entity t is\n  generic (num_module : natural := 0);\n\
        port (d : in std_logic_vector(31 downto 0); o : out std_logic);\nend entity;\n\
        architecture rtl of t is\n  signal c_field : std_logic_vector(31 downto 0);\nbegin\n\
        c_field <= d;\n\
        o <= '1' when c_field(num_module) = '1' or c_field(31) = '1' else '0';\n\
        end architecture;\n";
    let found = findings(generic, "sema/unused-bits");
    assert!(found.is_empty(), "{found:#?}");
}

// ---- N13 sema/process-restarts, N14 sema/unbounded-wait -----------------------------------

#[test]
fn testbench_processes() {
    let text = "library ieee;\nuse ieee.std_logic_1164.all;\n\
        entity tb is\nend entity;\n\
        architecture sim of tb is\n  signal clk, rst, done : std_logic := '0';\nbegin\n\
        clk <= not clk after 5 ns;\n\
        gen : process begin\n  clk <= '1'; wait for 5 ns; clk <= '0'; wait for 5 ns;\nend process;\n\
        stim : process begin\n  rst <= '1';\n  wait for 100 ns;\n  rst <= '0';\n  wait until done = '1';\nend process;\n\
        ok : process begin\n  wait for 10 ns;\n  wait until done = '1' for 1 ms;\n  std.env.stop;\nend process;\n\
        end architecture;\n";
    assert_eq!(lines(text, "sema/process-restarts"), [12]);
    assert_eq!(lines(text, "sema/unbounded-wait"), [16]);
}

#[test]
fn unbounded_wait_fix() {
    let tb = |body: &str| {
        format!(
            "entity tb is\nend entity;\narchitecture sim of tb is\n  signal done, a, b : bit;\n\
             begin\n  stim : process begin\n{body}\n    wait;\n  end process;\nend architecture;\n"
        )
    };
    let rule = "sema/unbounded-wait";
    assert_eq!(
        fixed(&tb("    wait until done = '1';"), rule),
        tb("    wait until done = '1' for 5 us;\n    \
            assert done = '1' report \"timeout waiting for done = '1'\" severity error;")
    );
    assert_eq!(
        fixed(&tb("    wait on a, b;"), rule),
        tb("    wait on a, b for 5 us;\n    \
            assert a'event or b'event report \"timeout waiting for a'event or b'event\" severity error;")
    );
    // Both options; a quote in the message is doubled.
    let config = only(
        rule,
        "timeout = \"1 ms\", message = \"no \\\"done\\\": {condition}\"",
    );
    let text = tb("    wait until done = '1';");
    let found = run_with(&[("/p/test.vhd", &text)], &config, None);
    assert_eq!(
        vfl_lint::apply_fixes(&text, found[0].1.as_ref()).0,
        tb("    wait until done = '1' for 1 ms;\n    \
            assert done = '1' report \"no \"\"done\"\": done = '1'\" severity error;")
    );
}

// ---- N15 project/constant-port ------------------------------------------------------------

#[test]
fn constant_port() {
    let filt = "library ieee;\nuse ieee.std_logic_1164.all;\n\
        entity filt is\n  port (bypass : in std_logic; d : in std_logic; q : out std_logic);\nend entity;\n\
        architecture rtl of filt is\nbegin\n  q <= d when bypass = '1' else not d;\nend architecture;\n";
    let top = |second: &str| {
        format!(
            "library ieee;\nuse ieee.std_logic_1164.all;\n\
             entity top is\n  port (a, b : in std_logic; x, y : out std_logic);\nend entity;\n\
             architecture rtl of top is\nbegin\n\
             u0 : entity work.filt port map (bypass => '0', d => a, q => x);\n\
             u1 : entity work.filt port map (bypass => {second}, d => b, q => y);\n\
             end architecture;\n"
        )
    };
    let config = only("project/constant-port", "");
    let run = |second: &str| {
        run_with(
            &[("/p/filt.vhd", filt), ("/p/top.vhd", &top(second))],
            &config,
            None,
        )
        .into_iter()
        .map(|(l, _)| l)
        .collect::<Vec<_>>()
    };
    let found = run("'0'");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with(
            "/p/filt.vhd:4: project/constant-port: every instance (2) ties `bypass` to `'0'`"
        ),
        "{found:#?}"
    );
    assert!(run("a").is_empty());
}

// ---- N16 project/layering --------------------------------------------------------------------

#[test]
fn layering() {
    let tb =
        "entity helper is\nend entity;\narchitecture sim of helper is\nbegin\nend architecture;\n";
    let rtl_file = "library ieee;\nuse ieee.std_logic_1164.all;\nuse std.textio.all;\n\
        entity top is\nend entity;\narchitecture rtl of top is\nbegin\n\
        u0 : entity work.helper;\nend architecture;\n";
    let config = "[lint]\npreset = \"none\"\n[lint.rules]\n\
        \"project/layering\" = { level = \"error\", deny = { \"rtl/**\" = [\"std.textio\", \"tb/**\"] } }\n";
    let found: Vec<String> = run_with(
        &[("/p/rtl/top.vhd", rtl_file), ("/p/tb/helper.vhd", tb)],
        config,
        None,
    )
    .into_iter()
    .map(|(l, _)| l)
    .collect();
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(
        found[0].contains(":3: project/layering: files under `rtl/**` must not use `std.textio`"),
        "{found:#?}"
    );
    assert!(
        found[1].contains(
            ":8: project/layering: files under `rtl/**` must not instantiate `helper` (`tb/**`)"
        ),
        "{found:#?}"
    );
}

// ---- N19 sema/logic-depth --------------------------------------------------------------------

#[test]
fn logic_depth() {
    let text = rtl(
        "    clk, slow : in std_logic;\n    a, b, c, d : in unsigned(31 downto 0);\n    q, r : out unsigned(31 downto 0)",
        "  signal s1, s2 : unsigned(31 downto 0);",
        "  s1 <= a + b;\n  s2 <= s1 + c;
  process (clk) begin
    if rising_edge(clk) then
      q <= s2 + d;
      r <= a;
    end if;
  end process;",
    );
    let found = run_with(
        &[("/p/test.vhd", &text)],
        &only(
            "sema/logic-depth",
            "family = \"artix7\", clocks = { clk = 400 }",
        ),
        None,
    );
    let found: Vec<&str> = found.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("about 9 levels of logic before register `q` (through `s2`, `s1`): `clk` at 400 MHz allows about 5 (2.5 ns / 0.5 ns a level on AMD 7 series)"),
        "{found:#?}"
    );
    // A slower clock, a multicycle path, or no frequency at all: nothing.
    for options in [
        "family = \"artix7\", clocks = { clk = 100 }",
        "family = \"artix7\"",
    ] {
        assert!(
            run_with(
                &[("/p/test.vhd", &text)],
                &only("sema/logic-depth", options),
                None
            )
            .is_empty(),
            "{options}"
        );
    }
    let target = Target::parse(&[
        "create_clock -period 2.5 [get_ports clk]\nset_multicycle_path 2 -setup -to [get_cells q_reg*]\n",
        "set_property PART xc7a35tcpg236-1 [current_project]\n",
    ]);
    assert!(
        run_with(
            &[("/p/test.vhd", &text)],
            &only("sema/logic-depth", ""),
            Some(&target)
        )
        .is_empty()
    );
    let target = Target::parse(&["create_clock -period 2.5 [get_ports clk]\n"]);
    assert_eq!(
        run_with(
            &[("/p/test.vhd", &text)],
            &only("sema/logic-depth", ""),
            Some(&target)
        )
        .len(),
        1
    );
}

// ---- N20 sema/swapped-association ---------------------------------------------------------------

#[test]
fn swapped_association() {
    let sub = "entity sub is\n  port (din_a, din_b : in bit);\nend entity;\narchitecture rtl of sub is\nbegin\nend architecture;\n";
    let top = "entity top is\n  port (s_din_a, s_din_b : in bit);\nend entity;\narchitecture rtl of top is\nbegin\n\
        u0 : entity work.sub port map (din_a => s_din_b, din_b => s_din_a);\n\
        u1 : entity work.sub port map (din_a => s_din_a, din_b => s_din_b);\nend architecture;\n";
    let found: Vec<String> = run_with(
        &[("/p/sub.vhd", sub), ("/p/test.vhd", top)],
        &only("sema/swapped-association", ""),
        None,
    )
    .into_iter()
    .map(|(l, _)| l)
    .collect();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("test.vhd:6:"), "{found:#?}");
}

// ---- N21 doc/stale-reference ----------------------------------------------------------------------

#[test]
fn stale_reference() {
    let text = "-- File: uart_rx.vhd\n-- Entity: uart_rx\n\
        entity test is\nend entity;\narchitecture sim of test is\nbegin\n\
        -- @verifies UART-1, UART-9\nend architecture;\n\
        -- @req UART-1 The line idles high.\n";
    let found = findings(text, "doc/stale-reference");
    assert_eq!(found.len(), 3, "{found:#?}");
    assert!(found[0].contains(":1: doc/stale-reference: the header names file `uart_rx.vhd`"));
    assert!(found[1].contains(":2: doc/stale-reference: the header names unit `uart_rx`"));
    assert!(found[2].contains(
        ":7: doc/stale-reference: no `@req` comment of the project defines requirement `UART-9`"
    ));
    assert!(
        findings(
            "-- File: test.vhd\nentity test is\nend entity;\n",
            "doc/stale-reference"
        )
        .is_empty()
    );
}

// ---- N22 sema/expensive-operator ------------------------------------------------------------------

#[test]
fn expensive_operator() {
    let text = rtl(
        "    a, b : in unsigned(15 downto 0);\n    q, r, s : out unsigned(15 downto 0)",
        "  constant N : natural := 16 / 4;",
        "  q <= a / b;\n  r <= a / 4;\n  s <= a mod 10;",
    );
    assert_eq!(lines(&text, "sema/expensive-operator"), [13, 15]);
}

// ---- sema/unread-signal fix --------------------------------------------------------------

#[test]
fn unread_signal_fix() {
    let unit = |decls: &str, body: &str| {
        format!(
            "entity sub is\n  port (i : in bit; o : out bit);\nend entity;\n\
             architecture rtl of sub is\nbegin\n  o <= i;\nend architecture;\n\
             entity top is\n  port (clk, a : in bit);\nend entity;\n\
             architecture rtl of top is\n{decls}  procedure p (signal s : out bit) is\n  begin\n    s <= '0';\n  end procedure;\n\
             begin\n{body}\nend architecture;\n"
        )
    };
    let rule = "sema/unread-signal";
    let body = "  dead <= a;\n  lbl : dead <= a when a = '1' else '0';\n  \
        with a select dead <= '1' when '1', '0' when others;\n  \
        process (clk) begin\n    if clk'event and clk = '1' then\n      dead <= not a;  -- kept\n    end if;\n  end process;\n  \
        u : entity work.sub port map (i => a, o => dead);";
    assert_eq!(
        fixed(&unit("  signal dead : bit;\n", body), rule),
        unit(
            "",
            "  process (clk) begin\n    if clk'event and clk = '1' then\n      -- kept\n    end if;\n  end process;\n  \
             u : entity work.sub port map (i => a, o => open);"
        )
    );
    // Writes the fix cannot remove without breaking the code: no fix.
    for body in [
        "  (dead(0), x) <= bit_vector'(\"00\");\n  x <= x;",
        "  u : entity work.sub port map (i => a, o => dead(1));",
    ] {
        let text = unit(
            "  signal dead : bit_vector(1 downto 0);\n  signal x : bit;\n",
            body,
        );
        let found = run_with(&[("/p/test.vhd", &text)], &only(rule, ""), None);
        assert!(
            matches!(found.as_slice(), [(_, None)]),
            "{body}: {found:#?}"
        );
    }
}

#[test]
fn statement_fixes() {
    let ports =
        "    d : in std_logic_vector(3 downto 0);\n    q : out std_logic_vector(3 downto 0)";
    let body = "  q(0) <= d(0);\n  q(1) <= d(1);\n  q(2) <= d(1);\n  q(3) <= d(3);";
    assert_eq!(
        fixed(&rtl(ports, "", body), "sema/broken-sequence"),
        rtl(ports, "", &body.replace("q(2) <= d(1)", "q(2) <= d(2)"))
    );
    let ports = "    sel : in std_logic_vector(1 downto 0);\n    a, b, c : in std_logic;\n    y : out std_logic";
    let body = |branches: &str| {
        format!(
            "  process (all) begin\n    if sel = \"00\" then\n      y <= a;\n{branches}    end if;\n  end process;"
        )
    };
    assert_eq!(
        fixed(
            &rtl(
                ports,
                "",
                &body(
                    "    elsif sel = \"01\" then\n      y <= b;\n    elsif sel = \"00\" then\n      y <= c;\n    else\n      y <= '0';\n"
                )
            ),
            "sema/unreachable-branch"
        ),
        rtl(
            ports,
            "",
            &body("    elsif sel = \"01\" then\n      y <= b;\n    else\n      y <= '0';\n")
        )
    );
    let tb = |end: &str| {
        format!(
            "entity tb is\nend entity;\narchitecture sim of tb is\n  signal rst : bit;\nbegin\n  \
             stim : process begin\n    rst <= '1';\n    wait for 10 ns;\n    rst <= '0';{end}\n  end process;\nend architecture;\n"
        )
    };
    assert_eq!(fixed(&tb(""), "sema/process-restarts"), tb("\n    wait;"));
    // Second fix: wrap the body in an endless loop.
    let text = tb("").replace("10 ns;\n", "10 ns;\n\n    -- again\n");
    let found = run_also(
        &[("/p/test.vhd", &text)],
        &only("sema/process-restarts", ""),
        None,
    );
    let [(_, _, also)] = found.as_slice() else {
        panic!("{found:#?}")
    };
    let [wrap] = also.as_slice() else {
        panic!("{also:#?}")
    };
    assert_eq!(wrap.title, "Wrap it in a `loop`");
    assert!(!wrap.safe);
    let looped = apply_fixes(&text, Some(wrap)).0;
    assert_eq!(
        looped,
        "entity tb is\nend entity;\narchitecture sim of tb is\n  signal rst : bit;\nbegin\n  \
         stim : process begin\n    loop\n      rst <= '1';\n      wait for 10 ns;\n\n      -- again\n      \
         rst <= '0';\n    end loop;\n  end process;\nend architecture;\n"
    );
    assert!(lines(&looped, "sema/process-restarts").is_empty());
}

#[test]
fn swapped_association_fix() {
    let sub = "entity sub is\n  port (din_a, din_b : in bit);\nend entity;\narchitecture rtl of sub is\nbegin\nend architecture;\n";
    let top = "entity top is\n  port (s_din_a, s_din_b : in bit);\nend entity;\narchitecture rtl of top is\nbegin\n\
        u0 : entity work.sub port map (din_a => s_din_b, din_b => s_din_a);\nend architecture;\n";
    let found = run_with(
        &[("/p/sub.vhd", sub), ("/p/test.vhd", top)],
        &only("sema/swapped-association", ""),
        None,
    );
    let [(_, fix)] = found.as_slice() else {
        panic!("{found:#?}")
    };
    assert_eq!(
        apply_fixes(top, fix.as_ref()).0,
        top.replace(
            "din_a => s_din_b, din_b => s_din_a",
            "din_a => s_din_a, din_b => s_din_b"
        )
    );
}

#[test]
fn stale_reference_fix() {
    let text = "-- File: uart_rx.vhd\n-- Entity: uart_rx.\nentity test is\nend entity;\n";
    let found = run_with(
        &[("/p/test.vhd", text)],
        &only("doc/stale-reference", ""),
        None,
    );
    let fixed: Vec<String> = found
        .iter()
        .map(|(_, fix)| apply_fixes(text, fix.as_ref()).0)
        .collect();
    assert_eq!(
        fixed,
        [
            text.replace("uart_rx.vhd", "test.vhd"),
            text.replace("Entity: uart_rx.", "Entity: test.")
        ]
    );
}
