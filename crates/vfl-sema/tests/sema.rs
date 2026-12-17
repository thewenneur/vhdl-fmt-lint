//! Snapshot tests: each `tests/data/*.vhd` holds several files separated by
//! `-- file: path` lines. Libraries are inferred as in a real project, and
//! the snapshot lists each file's libraries and every diagnostic.

use std::fmt::Write;
use std::path::PathBuf;
use std::sync::Arc;

use vfl_project::{infer_libraries, summarize};
use vfl_sema::{Analysis, CodeChecks, DriverChecks, FileInput, ResolvedDrivers};
use vfl_syntax::{Standard, parse};

fn split(text: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("-- file: ") {
            files.push((name.trim().to_owned(), String::new()));
        } else if let Some((_, body)) = files.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    files
}

/// Every on-demand check of the code, with every option.
const ALL_CODE_CHECKS: CodeChecks = CodeChecks {
    index_range: true,
    range_generics: true,
    value_range: true,
    unreachable_code: true,
    constant_condition: true,
    condition_constants: true,
    unused_subprogram: true,
    public_subprograms: true,
    comparison_width: true,
    comparison_generics: true,
    width_mismatch: true,
    width_generics: true,
    synthesis_delay: true,
    synthesis_file_io: true,
    synthesis_loop: true,
    synthesis_initial_value: true,
    synthesis_real_port: true,
    identifier_case: true,
    case_libraries: false,
};

pub fn analyze(text: &str) -> String {
    let files = split(text);
    let parses: Vec<_> = files
        .iter()
        .map(|(_, body)| parse(body, Standard::Vhdl2008))
        .collect();
    let paths: Vec<PathBuf> = files.iter().map(|(p, _)| PathBuf::from(p)).collect();
    let summaries: Vec<_> = parses.iter().map(|p| summarize(&p.syntax())).collect();
    let inference = infer_libraries(&paths, &summaries, &vec![None; files.len()], &[]);
    let inputs: Vec<FileInput> = files
        .iter()
        .zip(&parses)
        .zip(&inference.libraries)
        .map(|(((path, body), parse), libs)| FileInput {
            path: PathBuf::from(path),
            text: Arc::from(body.as_str()),
            green: parse.green().clone(),
            libraries: libs.iter().map(|(l, _)| l.clone()).collect(),
        })
        .collect();
    let analysis = Analysis::new(inputs);
    let mut out = String::new();
    for file in analysis.user_files() {
        writeln!(
            out,
            "{}: {}",
            file.path.display(),
            file.libraries.join(", ")
        )
        .unwrap();
    }
    // On demand: with clocked processes, and the driver checks.
    let branches: Vec<_> = (0..analysis.user_files().len() as u32)
        .flat_map(|file| {
            let mut found = analysis
                .missing_branch_assignments(file, true, None)
                .diagnostics;
            let checks = DriverChecks {
                multiple: Some(ResolvedDrivers::Rtl),
                loops: true,
            };
            found.extend(analysis.driver_checks(file, checks));
            found.extend(analysis.code_checks(file, &ALL_CODE_CHECKS));
            found
        })
        .collect();
    for d in analysis.diagnostics().iter().chain(&branches) {
        let file = &analysis.files()[d.file as usize];
        let at = file.line_index.line_col(&file.text, d.range.start());
        write!(
            out,
            "{}:{}:{}: {}: {}",
            file.path.display(),
            at.line + 1,
            at.col + 1,
            d.code,
            d.message
        )
        .unwrap();
        if let Some(fix) = &d.fix {
            write!(out, " [fix: {}]", fix.title).unwrap();
        }
        for fix in &d.also {
            write!(out, " [also: {}]", fix.title).unwrap();
        }
        out.push('\n');
    }
    out
}

#[test]
fn snapshots() {
    insta::glob!("data/*.vhd", |path| {
        let text = std::fs::read_to_string(path).unwrap();
        insta::assert_snapshot!(analyze(&text));
    });
}

#[test]
fn bundled_libraries_have_no_errors() {
    let analysis = Analysis::new(Vec::new());
    assert!(analysis.diagnostics().is_empty());
    assert!(analysis.units().len() > 20);
}

/// Found by fuzzing: an unterminated string ending in a multi-byte
/// character panicked the type checker.
#[test]
fn unterminated_string_ending_in_a_multi_byte_character() {
    let text = "package n constant:=\"qê";
    for std in [Standard::Vhdl1993, Standard::Vhdl2008, Standard::Vhdl2019] {
        let input = FileInput {
            path: PathBuf::from("p.vhd"),
            text: Arc::from(text),
            green: parse(text, std).green().clone(),
            libraries: vec!["work".into()],
        };
        Analysis::new(vec![input]);
    }
}

fn input(path: &str, library: &str, text: &str) -> FileInput {
    FileInput {
        path: PathBuf::from(path),
        text: Arc::from(text),
        green: parse(text, Standard::Vhdl2008).green().clone(),
        libraries: vec![library.into()],
    }
}

#[test]
fn vendor_stubs_check_cleanly() {
    for (library, name, text) in vfl_sema::VENDOR {
        let analysis = Analysis::new(vec![input(name, library, text)]);
        assert!(
            analysis.diagnostics().is_empty(),
            "{library}/{name}: {:?}",
            analysis.diagnostics()
        );
    }
}

#[test]
fn vendor_stubs_resolve_primitives() {
    let text = "\
library ieee;
use ieee.std_logic_1164.all;
library unisim;
use unisim.vcomponents.all;
library xpm;

entity top is
  port (clk_in, d : in std_logic; v : in std_logic_vector(3 downto 0); q : out std_logic);
end entity;

architecture rtl of top is
  signal clk : std_logic;
begin
  u0 : BUFG port map (I => clk_in, O => clk);
  u1 : FDRE generic map (INIT => '0') port map (C => clk, CE => '1', R => '0', D => d, Q => q);
  -- Not in the stubs: not reported.
  u2 : BUFGCE_DIV generic map (BUFGCE_DIVIDE => 2) port map (I => clk_in, O => open);
  u3 : entity unisim.MMCME4_ADV port map (CLKIN1 => clk_in);
  u4 : IBUFDS generic map (DIFF_TERM => FALSE, NEW_GENERIC => 1) port map (I => d, IB => d, O => open);
  -- Entities too.
  u5 : entity unisim.IBUF port map (I => d, O => open);
  u6 : entity xpm.xpm_cdc_single generic map (DEST_SYNC_FF => 2)
    port map (src_clk => clk, src_in => d, dest_clk => clk, dest_out => open);
  -- What they declare is checked.
  u7 : BUFG port map (I => v, O => open);
end architecture;
";
    let messages = |analysis: &Analysis| -> Vec<String> {
        analysis
            .diagnostics()
            .iter()
            .map(|d| format!("{}: {}", d.code, d.message))
            .collect()
    };
    let analysis = Analysis::with_stubs(
        vec![input("top.vhd", "work", text)],
        Vec::new(),
        &["unisim", "xpm"],
    );
    assert_eq!(
        messages(&analysis),
        ["sema/type-mismatch: expected `STD_ULOGIC`, found `STD_LOGIC_VECTOR`"]
    );
    let bufg = analysis
        .units()
        .iter()
        .filter(|u| u.library == "unisim" && u.name == "bufg")
        .count();
    assert_eq!(bufg, 1, "the BUFG entity");

    // Without them, the libraries are unknown and nothing is checked.
    let analysis = Analysis::new(vec![input("top.vhd", "work", text)]);
    assert_eq!(
        messages(&analysis),
        [
            "sema/unknown-library: library `unisim` is not part of the project; names from it are not checked",
            "sema/unknown-library: library `xpm` is not part of the project; names from it are not checked",
        ]
    );
}

#[test]
fn altera_mf_stubs_resolve_megafunctions() {
    let text = "\
library ieee;
use ieee.std_logic_1164.all;
library altera_mf;
use altera_mf.altera_mf_components.all;

entity top is
  port (clk, d : in std_logic; v : in std_logic_vector(7 downto 0); q : out std_logic);
end entity;

architecture rtl of top is
begin
  u0 : altshift_taps generic map (number_of_taps => 1, tap_distance => 4, width => 8)
    port map (clock => clk, shiftin => v, shiftout => open, taps => open);
  u1 : altera_std_synchronizer generic map (depth => 2)
    port map (clk => clk, reset_n => '1', din => d, dout => q);
  u2 : dcfifo_mixed_widths generic map (lpm_width => 8, lpm_width_r => 4)
    port map (data => v, rdclk => clk, rdreq => '0', wrclk => clk, wrreq => '0', q => open);
  -- What they declare is checked.
  u3 : altsqrt generic map (width => 8) port map (radical => v, clk => v);
end architecture;
";
    let analysis = Analysis::with_stubs(
        vec![input("top.vhd", "work", text)],
        Vec::new(),
        &["altera_mf"],
    );
    let messages: Vec<String> = (analysis.diagnostics().iter())
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    assert_eq!(
        messages,
        ["sema/type-mismatch: expected `STD_LOGIC`, found `STD_LOGIC_VECTOR`"]
    );
}

#[test]
fn intel_lpm_primitive_and_lnsim_stubs_resolve() {
    let text = "\
library ieee;
use ieee.std_logic_1164.all;
library lpm, altera, altera_lnsim;
use lpm.lpm_components.all;
use altera.altera_primitives_components.all;
use altera_lnsim.altera_lnsim_components.all;

entity top is
  port (clk, d : in std_logic; v : in std_logic_vector(7 downto 0); pad : inout std_logic);
end entity;

architecture rtl of top is
  constant mux_in : std_logic_2d(1 downto 0, 7 downto 0) := (others => (others => '0'));
begin
  u0 : lpm_counter generic map (lpm_width => 8) port map (clock => clk, q => open);
  u1 : lpm_mux generic map (lpm_size => 2, lpm_width => 8, lpm_widths => 1)
    port map (data => mux_in, sel => v(0 downto 0), result => open);
  u2 : ALT_IOBUF generic map (io_standard => \"3.3-V LVTTL\") port map (i => d, oe => '1', o => open, io => pad);
  u3 : altera_pll generic map (number_of_clocks => 2, output_clock_frequency0 => \"100 MHz\")
    port map (refclk => clk, rst => '0', outclk => open, locked => open);
  -- What they declare is checked.
  u4 : LCELL port map (a_in => v, a_out => open);
end architecture;
";
    let analysis = Analysis::with_stubs(
        vec![input("top.vhd", "work", text)],
        Vec::new(),
        &["lpm", "altera", "altera_lnsim"],
    );
    let messages: Vec<String> = (analysis.diagnostics().iter())
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    assert_eq!(
        messages,
        ["sema/type-mismatch: expected `STD_LOGIC`, found `STD_LOGIC_VECTOR`"]
    );
}

/// With a placeholder, the default-value fix assigns it instead of a guess.
#[test]
fn branch_default_fix_uses_the_placeholder() {
    let text = "\
library ieee;
use ieee.std_logic_1164.all;
entity e is
  port (a : in std_logic; q : out std_logic);
end entity;
architecture rtl of e is
begin
  process (all)
  begin
    if a = '1' then
      q <= '1';
    end if;
  end process;
end architecture;
";
    let analysis = Analysis::new(vec![input("e.vhd", "work", text)]);
    let file = analysis.user_files().len() as u32 - 1;
    let fix_text = |placeholder| {
        let found = analysis.missing_branch_assignments(file, false, placeholder);
        let fix = found.diagnostics[0].fix.clone().expect("a fix");
        fix.edits[0].text.clone()
    };
    assert_eq!(fix_text(None).trim(), "q <= '0';");
    assert_eq!(fix_text(Some("TODO")).trim(), "q <= TODO;");
}

/// What the names in the block configurations of a configuration declaration
/// refer to, as `text -> kind name`.
#[test]
fn block_configurations_resolve_component_names() {
    let design = "\
entity cell is generic (N : integer := 0); port (o : out integer); end entity;
architecture one of cell is begin o <= N; end architecture;
entity other is generic (M : integer := 0); port (q : out integer); end entity;
architecture a of other is
  component cell is generic (N : integer := 0); port (o : out integer); end component;
begin
  g : for i in 0 to 0 generate
    inner : cell port map (o => q);
  end generate;
end architecture;
entity top is end entity;
architecture rtl of top is
  component cell is generic (N : integer := 0); port (o : out integer); end component;
  signal s : integer;
begin
  u1 : cell generic map (N => 4) port map (o => s);
end architecture;
";
    // In a file of its own, before the design: the order of the files does
    // not decide what the configuration sees.
    let config = "\
configuration cfg of top is
  for rtl
    for u1 : cell use entity work.other(a) generic map (M => N + 1) port map (q => o);
      for a
        for g
          for inner : cell use entity work.cell(one) generic map (N => N); end for;
        end for;
      end for;
    end for;
    for all : missing use entity work.cell generic map (N => unknown); end for;
  end for;
end configuration;
";
    let analysis = Analysis::new(vec![
        input("cfg.vhd", "work", config),
        input("design.vhd", "work", design),
    ]);
    let file = analysis
        .user_files()
        .iter()
        .position(|f| f.path == *"cfg.vhd")
        .unwrap() as u32;
    // A component that the architecture does not declare is not reported.
    let reported: Vec<_> = (analysis.diagnostics().iter())
        .filter(|d| d.file == file)
        .collect();
    assert!(reported.is_empty(), "{reported:?}");
    let mut found: Vec<String> = analysis
        .references()
        .filter(|(f, _)| *f == file)
        .filter_map(|(_, r)| {
            let text = &config[std::ops::Range::<usize>::from(r.range)];
            let vfl_sema::Target::Decl(id) = r.targets.first()? else {
                return None;
            };
            let decl = analysis.decl(*id)?;
            let unit = &analysis.units()[id.unit as usize];
            Some(format!(
                "{text} -> {} {} of {}",
                decl.kind.describe(),
                decl.name,
                unit.name
            ))
        })
        .collect();
    found.dedup();
    assert_eq!(
        found,
        [
            "top -> entity top of top",
            "rtl -> architecture rtl of rtl",
            "cell -> component cell of rtl",
            "other -> entity other of other",
            "a -> architecture a of a",
            // The actuals of a binding: what the component declares.
            "N -> generic n of rtl",
            "o -> port o of rtl",
            "a -> architecture a of a",
            "cell -> component cell of a",
            "cell -> entity cell of cell",
            "one -> architecture one of one",
            "N -> generic n of a",
            "cell -> entity cell of cell",
        ]
    );
}

/// A method called on an object declared inside the body of another protected
/// type resolves to the methods of the object's type.
#[test]
fn a_later_method_is_a_candidate_inside_a_protected_body() {
    // `set (integer)` and the second `rand` have their bodies after the calls,
    // while an overload of each name is already defined above.
    let design = "\
package q is
  type t_rand is protected
    impure function rand (lo, hi : integer) return integer;
    impure function rand (len : positive; lo, hi : integer) return bit_vector;
    procedure set (v : integer);
    procedure set (v : bit);
  end protected;
end package;
package body q is
  type t_rand is protected body
    variable seed : integer := 1;
    procedure set (v : bit) is begin set(3); end procedure;
    impure function rand (lo, hi : integer) return integer is
      variable r : bit_vector(3 downto 0);
    begin
      r := rand(4, lo, hi);
      return lo + seed;
    end function;
    procedure set (v : integer) is begin seed := v; end procedure;
    impure function rand (len : positive; lo, hi : integer) return bit_vector is
      variable r : bit_vector(len - 1 downto 0);
    begin
      return r;
    end function;
  end protected body;
end package body;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    assert!(
        analysis.diagnostics().is_empty(),
        "{:?}",
        analysis.diagnostics()
    );
}

#[test]
fn methods_resolve_inside_protected_bodies() {
    let design = "\
package lists is
  type list is protected
    procedure add (a : integer);
    impure function count return integer;
  end protected;
end package;
package body lists is
  type list is protected body
    variable n : integer := 0;
    procedure add (a : integer) is begin n := n + a; end procedure;
    impure function count return integer is begin return n; end function;
  end protected body;
end package body;
use work.lists.all;
package pick is
  type picker is protected
    impure function pick (x : integer) return integer;
  end protected;
end package;
package body pick is
  type picker is protected body
    impure function pick (x : integer) return integer is
      variable l : list;
    begin
      l.add(x);
      return l.count;
    end function;
  end protected body;
end package body;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    assert!(
        analysis.diagnostics().is_empty(),
        "{:?}",
        analysis.diagnostics()
    );
    let named = |text: &str| {
        let at = design.rfind(text).unwrap() + text.find('.').unwrap() + 1;
        let found = analysis
            .references()
            .find(|(_, r)| usize::from(r.range.start()) == at);
        let (_, r) = found.unwrap_or_else(|| panic!("no reference for `{text}`"));
        let vfl_sema::Target::Decl(id) = r.targets[0] else {
            panic!("`{text}` is not a declaration");
        };
        analysis.decl(id).unwrap().kind
    };
    assert_eq!(named("l.add"), vfl_sema::DeclKind::Procedure);
    assert_eq!(named("l.count"), vfl_sema::DeclKind::Function);
}

/// Inside a protected body, a method sees every method of the type, those
/// whose body comes later included; a call to a name an unknown package may
/// overload is not reported.
#[test]
fn protected_body_sees_later_overloads() {
    let design = "\
library missing;
use std.textio.all;
use missing.pkg.all;
package p is
  type t is protected
    procedure clear (b : boolean);
    procedure clear (x : integer);
  end protected;
end package;
package body p is
  type t is protected body
    variable n : integer := 0;
    procedure clear (b : boolean) is
      variable buf : line;
    begin
      clear(0);
      writeline(buf);
    end procedure;
    procedure clear (x : integer) is begin n := x; end procedure;
  end protected body;
end package body;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    let errors: Vec<_> = analysis
        .diagnostics()
        .iter()
        .filter(|d| !d.code.ends_with("unknown-library"))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

/// `to_bool(q) => s`: the conversion on a formal is a name of the place where
/// the map is written, a function or a type.
#[test]
fn a_conversion_on_a_formal_resolves() {
    let design = "\
entity inner is
  port (q : out integer; r : out integer);
end entity;
architecture a of inner is
begin
  q <= 1;
  r <= 2;
end architecture;
entity top is
end entity;
architecture a of top is
  type small is range 0 to 7;
  function to_bool (v : integer) return boolean is
  begin
    return v /= 0;
  end function;
  signal s : boolean;
  signal t : small;
begin
  u : entity work.inner port map (to_bool(q) => s, small(r) => t);
end architecture;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    let errors: Vec<_> = analysis
        .diagnostics()
        .iter()
        .filter(|d| !d.code.ends_with("unread-signal"))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let kind = |text: &str| {
        let at = design.rfind(text).unwrap();
        let found = analysis
            .references()
            .find(|(_, r)| usize::from(r.range.start()) == at);
        let (_, r) = found.unwrap_or_else(|| panic!("no reference for `{text}`"));
        let vfl_sema::Target::Decl(id) = r.targets[0] else {
            panic!("`{text}` is not a declaration");
        };
        analysis.decl(id).unwrap().kind
    };
    assert_eq!(kind("to_bool(q)"), vfl_sema::DeclKind::Function);
    assert_eq!(kind("small(r)"), vfl_sema::DeclKind::Type);
}

/// `proc.c`, `arch.q`, `label.i`: an expanded name whose prefix is a construct
/// around the name resolves to what that construct declares.
#[test]
fn expanded_names_resolve() {
    let design = "\
entity e is
  port (p : in bit);
end entity;
architecture a of e is
  signal q : bit;
begin
  proc : process
    variable c : character;
  begin
    proc.c := 'a';
    a.q <= a.p;
    a.q <= e.p;
    l1 : for i in 0 to 3 loop
      if l1.i = 2 then
        null;
      end if;
    end loop;
    wait;
  end process;
end architecture;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    let errors: Vec<_> = analysis
        .diagnostics()
        .iter()
        .filter(|d| !d.code.contains("unread") && !d.code.contains("unused"))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let kind = |text: &str| {
        let at = design.rfind(text).unwrap() + text.find('.').unwrap() + 1;
        let found = analysis
            .references()
            .find(|(_, r)| usize::from(r.range.start()) == at);
        let (_, r) = found.unwrap_or_else(|| panic!("no reference for `{text}`"));
        let vfl_sema::Target::Decl(id) = r.targets[0] else {
            panic!("`{text}` is not a declaration");
        };
        analysis.decl(id).unwrap().kind
    };
    assert_eq!(kind("proc.c"), vfl_sema::DeclKind::Variable);
    assert_eq!(kind("a.q"), vfl_sema::DeclKind::Signal);
    assert!(matches!(kind("a.p"), vfl_sema::DeclKind::Port { .. }));
    assert!(matches!(kind("e.p"), vfl_sema::DeclKind::Port { .. }));
    assert_eq!(kind("l1.i"), vfl_sema::DeclKind::LoopParameter);
}

#[test]
fn a_conversion_on_a_formal_of_a_call_resolves() {
    let design = "\
entity top is
end entity;
architecture a of top is
  function to_real (v : integer) return real is
  begin
    return real(v);
  end function;
  procedure get (p : out integer) is
  begin
    p := 3;
  end procedure;
begin
  process
    variable x : real;
    type pair is array (1 to 2) of integer;
    variable y : pair;
    procedure both (q : out pair) is
    begin
      q := (1, 2);
    end procedure;
  begin
    get(to_real(p) => x);
    both(q(1) => y(2), q(2) => y(1));
    wait;
  end process;
end architecture;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    let errors: Vec<_> = analysis.diagnostics().iter().collect();
    assert!(errors.is_empty(), "{errors:?}");
    let at = design.rfind("to_real(p)").unwrap();
    let found = analysis
        .references()
        .find(|(_, r)| usize::from(r.range.start()) == at);
    let (_, r) = found.expect("no reference for the conversion");
    let vfl_sema::Target::Decl(id) = r.targets[0] else {
        panic!("the conversion is not a declaration");
    };
    assert_eq!(
        analysis.decl(id).unwrap().kind,
        vfl_sema::DeclKind::Function
    );
}

#[test]
fn a_disconnection_specification_resolves_its_names() {
    let design = "\
entity top is
end entity;
architecture a of top is
  function wired (s : bit_vector) return bit is
  begin
    return '0';
  end function;
  subtype wire is wired bit;
  constant hold : time := 2 ns;
  signal b, c : wire bus;
  disconnect b, c : wire after hold;
  signal en : boolean;
begin
  blk : block (en)
  begin
    b <= guarded '1';
    c <= guarded '0';
  end block;
end architecture;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    let errors: Vec<_> = analysis
        .diagnostics()
        .iter()
        .filter(|d| !d.code.ends_with("-signal"))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let kind = |text: &str| {
        let at = design.find("disconnect").unwrap();
        let at = at + design[at..].find(text).unwrap();
        let found = analysis
            .references()
            .find(|(_, r)| usize::from(r.range.start()) == at);
        let (_, r) = found.unwrap_or_else(|| panic!("no reference for `{text}`"));
        let vfl_sema::Target::Decl(id) = r.targets[0] else {
            panic!("`{text}` is not a declaration");
        };
        analysis.decl(id).unwrap().kind
    };
    assert_eq!(kind("b,"), vfl_sema::DeclKind::Signal);
    assert_eq!(kind("c :"), vfl_sema::DeclKind::Signal);
    assert_eq!(kind("wire"), vfl_sema::DeclKind::Subtype);
    assert_eq!(kind("hold"), vfl_sema::DeclKind::Constant);
}

/// `q(1) => y`: `q` is a part of a formal, never a local `q` of the caller.
#[test]
fn a_sliced_formal_of_a_call_is_not_a_local_name() {
    let design = "\
entity top is
end entity;
architecture a of top is
  type pair is array (1 to 2) of integer;
  procedure both (q : out pair) is
  begin
    q := (1, 2);
  end procedure;
begin
  process
    variable q : pair;
    variable y : pair;
  begin
    both(q(1) => y(2), q(2) => y(1));
    wait;
  end process;
end architecture;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    let at = design.find("both(q(1)").unwrap() + 5;
    assert!(
        analysis
            .references()
            .all(|(_, r)| usize::from(r.range.start()) != at),
        "the formal `q` matched the local variable `q`"
    );
    let codes: Vec<_> = analysis.diagnostics().iter().map(|d| &d.code).collect();
    assert!(
        codes.iter().any(|c| c.ends_with("unused-variable")),
        "{codes:?}"
    );
}

/// `generic map (size => size)` of a block: the actual is the constant outside the
/// block; a port map still sees the generics of the block.
#[test]
fn a_block_generic_map_actual_is_outside_the_block() {
    let design = "\
entity top is
end entity;
architecture a of top is
  constant size : integer := 3;
  signal s : string(1 to size);
begin
  b : block
    generic (size : integer);
    generic map (size => size);
    port (p : in string(1 to size));
    port map (p => s(1 to size));
  begin
  end block;
end architecture;
";
    let analysis = Analysis::new(vec![input("design.vhd", "work", design)]);
    let kind = |from: &str, text: &str| {
        let at = design.find(from).unwrap();
        let at = at + design[at..].find(text).unwrap();
        let found = analysis
            .references()
            .find(|(_, r)| usize::from(r.range.start()) == at);
        let (_, r) = found.unwrap_or_else(|| panic!("no reference for `{text}`"));
        let vfl_sema::Target::Decl(id) = r.targets[0] else {
            panic!("`{text}` is not a declaration");
        };
        analysis.decl(id).unwrap().kind
    };
    assert_eq!(kind("generic map", "size)"), vfl_sema::DeclKind::Constant);
    assert!(matches!(
        kind("port map", "size)"),
        vfl_sema::DeclKind::Generic { .. }
    ));
}

#[test]
fn an_undefined_name_comes_before_unused() {
    let text = "\
library ieee;
use ieee.std_logic_1164.all;
entity e is
  port (clk : in std_logic; q : out std_logic);
end entity;
architecture rtl of e is
  signal data_reg : std_logic;
  signal s2 : undefined_t;
  signal spare : std_logic;
begin
  process (clk) is
  begin
    if rising_edge(clk) then
      data_rg <= '1';
      q <= data_rg;
    end if;
  end process;
end architecture;
";
    let analysis = Analysis::new(vec![input("e.vhd", "work", text)]);
    let found: Vec<_> = (analysis.diagnostics().iter())
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    // `data_reg` (typo `data_rg`) and `s2` (undefined type) are not unused;
    // `spare` resembles no undefined name, so it still is.
    assert!(
        found
            .iter()
            .all(|d| !d.contains("data_reg") && !d.contains("`s2`")),
        "{found:#?}"
    );
    assert!(
        found.iter().any(|d| d.contains("`spare` is never used")),
        "{found:#?}"
    );
    assert_eq!(
        found
            .iter()
            .filter(|d| d.starts_with("sema/unresolved-name"))
            .count(),
        3
    );
}

/// A local component binds by default to the entity of that name that a
/// `use lib.all` makes visible, so the clause is used.
#[test]
fn local_component_uses_library_all_clause() {
    let top = |lib: &str, comp: &str| {
        format!(
            "\
library ieee;
use ieee.std_logic_1164.all;
library {lib};
use {lib}.all;

entity top is
  port (clk : in std_logic);
end entity;

architecture rtl of top is
  component {comp}
    port (clock0 : in std_logic);
  end component;
begin
  u : {comp} port map (clock0 => clk);
end architecture;
"
        )
    };
    let unused = |inputs, stubs: &[&'static str]| -> Vec<String> {
        let analysis = Analysis::with_stubs(inputs, Vec::new(), stubs);
        (analysis.diagnostics().iter())
            .filter(|d| d.code == "sema/unused-use")
            .map(|d| d.message.clone())
            .collect()
    };
    // A vendor library known from its stubs (components only).
    let stubbed = || vec![input("top.vhd", "work", &top("altera_mf", "altsyncram"))];
    assert_eq!(unused(stubbed(), &["altera_mf"]), Vec::<String>::new());
    // A library of the project holding the entity.
    let entity = "\
library ieee;
use ieee.std_logic_1164.all;
entity altsyncram is
  port (clock0 : in std_logic);
end entity;
";
    let with = |comp: &str| {
        vec![
            input("top.vhd", "work", &top("mylib", comp)),
            input("altsyncram.vhd", "mylib", entity),
        ]
    };
    assert_eq!(unused(with("altsyncram"), &[]), Vec::<String>::new());
    // No entity of the component's name: still unused.
    assert_eq!(
        unused(with("other"), &[]),
        ["nothing from `mylib.all` is used"]
    );
}
