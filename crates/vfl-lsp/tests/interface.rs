//! Refactors that carry a changed interface across the project, and
//! removing a signal everywhere.

use std::path::Path;

use vfl_lsp::World;
use vfl_lsp::editor::{FileEdits, Refactor, refactor, refactors};

/// The project's files after the refactor titled `title` at the first
/// `at` of file `name`.
fn run(
    files: &[(&str, &str)],
    name: &str,
    at: &str,
    title: &str,
) -> Result<Vec<(String, String)>, String> {
    let dir = tempfile::tempdir().unwrap();
    for (file, text) in files {
        std::fs::write(dir.path().join(file), text).unwrap();
    }
    let mut world = World::new(dir.path());
    let path = dir.path().join(name);
    let text = files.iter().find(|(f, _)| *f == name).unwrap().1;
    let offset = text.find(at).unwrap_or_else(|| panic!("no `{at}`"));
    let offered = refactors(&mut world, &path, offset..offset);
    let chosen: &Refactor = offered
        .iter()
        .find(|r| r.title == title)
        .unwrap_or_else(|| panic!("no `{title}` in {offered:?}"));
    let edits = refactor(&mut world, &path, chosen)?;
    Ok(files
        .iter()
        .map(|(file, text)| {
            let edited = edits
                .iter()
                .find(|e: &&FileEdits| e.path == dir.path().join(file))
                .map_or_else(|| text.to_string(), apply);
            (file.to_string(), edited)
        })
        .collect())
}

fn apply(edits: &FileEdits) -> String {
    let mut text = edits.text.clone();
    for (range, new) in edits.edits.iter().rev() {
        text.replace_range(range.clone(), new);
    }
    text
}

fn file<'a>(files: &'a [(String, String)], name: &str) -> &'a str {
    &files.iter().find(|(f, _)| f == name).unwrap().1
}

const SUB: &str = "\
entity sub is
  generic (N : natural; W : natural := 8);
  port (
    a : in bit;
    d : in bit_vector(W - 1 downto 0);
    y : out bit
  );
end entity;
architecture rtl of sub is
begin
end architecture;
";

const TOP: &str = "\
entity top is
end entity;
architecture rtl of top is
  component sub is
    generic (N : natural);
    port (
      a : in bit;
      b : in bit;
      y : out bit
    );
  end component;
  signal a, b, y : bit;
  signal d : bit_vector(7 downto 0);
begin
  u1 : entity work.sub generic map (N => 1) port map (a => a, b => b, y => y);
  u2 : sub generic map (2) port map (a, b, y);
end architecture;
";

#[test]
fn entity_ports_reach_components_and_instances() {
    let files = run(
        &[("sub.vhd", SUB), ("top.vhd", TOP)],
        "sub.vhd",
        "d : in",
        "Update the components and instances of `sub` to its interface",
    )
    .unwrap();
    let top = file(&files, "top.vhd");
    println!("{top}");
    assert!(
        top.contains(
            "  component sub is
    generic (N : natural; W : natural := 8);
    port (
      a : in bit;
      d : in bit_vector(W - 1 downto 0);
      y : out bit
    );
  end component;"
        ),
        "{top}"
    );
    assert!(top.contains("port map (a => a, y => y, d => d);"), "{top}");
    // Positional associations are named once the formals before them change.
    assert!(
        top.contains("u2 : sub generic map (2) port map (a => a, y => y, d => d);"),
        "{top}"
    );
    assert_eq!(file(&files, "sub.vhd"), SUB);
}

#[test]
fn nothing_to_update() {
    let top = TOP
        .replace(
            "generic (N : natural);",
            "generic (N : natural; W : natural := 8);",
        )
        .replace(
            "      b : in bit;\n",
            "      d : in bit_vector(W - 1 downto 0);\n",
        )
        .replace("b => b, y => y", "y => y, d => d")
        .replace("(a, b, y)", "(a, d, y)");
    let err = run(
        &[("sub.vhd", SUB), ("top.vhd", &top)],
        "sub.vhd",
        "entity sub",
        "Update the components and instances of `sub` to its interface",
    )
    .unwrap_err();
    assert_eq!(err, "everything already follows this interface");
}

#[test]
fn wired_signals_take_the_new_type() {
    let sub = "\
entity leaf is
  generic (W : natural := 4);
  port (p : in bit_vector(W - 1 downto 0));
end entity;
";
    let top = "\
entity top is
end entity;
architecture rtl of top is
  component leaf is
    generic (W : natural := 4);
    port (p : in bit);
  end component;
  signal s : bit;
begin
  u : leaf generic map (W => 16) port map (p => s);
end architecture;
";
    let files = run(
        &[("leaf.vhd", sub), ("top.vhd", top)],
        "leaf.vhd",
        "port (p",
        "Update the components and instances of `leaf` to its interface",
    )
    .unwrap();
    let top = file(&files, "top.vhd");
    assert!(
        top.contains("signal s : bit_vector(16 - 1 downto 0);"),
        "{top}"
    );
    assert!(
        top.contains("port (p : in bit_vector(W - 1 downto 0));"),
        "{top}"
    );
}

#[test]
fn subprogram_parameters_reach_the_body_and_calls() {
    let pkg = "\
package pkg is
  procedure pr(a : in integer; c : in integer; b : out bit);
end package;
package body pkg is
  procedure pr(a : in integer; b : out bit) is
  begin
    b := '0';
  end procedure;
end package body;
";
    let user = "\
use work.pkg.all;
entity top is
end entity;
architecture rtl of top is
begin
  process
    variable q : bit;
    variable c : integer;
  begin
    pr(1, q);
    pr(a => 2, b => q);
    wait;
  end process;
end architecture;
";
    let files = run(
        &[("pkg.vhd", pkg), ("top.vhd", user)],
        "pkg.vhd",
        "c : in",
        "Update the calls of `pr` to its parameters",
    )
    .unwrap();
    let pkg = file(&files, "pkg.vhd");
    assert!(
        pkg.contains("  procedure pr(a : in integer; c : in integer; b : out bit) is\n"),
        "{pkg}"
    );
    let top = file(&files, "top.vhd");
    assert!(top.contains("    pr(a => 1, b => q, c => c);\n"), "{top}");
    assert!(top.contains("    pr(a => 2, b => q, c => c);\n"), "{top}");
}

const SIGNAL: &str = "\
entity sub is
  port (a : in bit; y : out bit);
end entity;
entity top is
  port (clk, x : in bit);
end entity;
architecture rtl of top is
  signal s : bit;
  signal t : bit;
begin
  s <= x;
  u : entity work.sub port map (a => s, y => t);
  process (clk, s)
  begin
  end process;
end architecture;
";

#[test]
fn removing_a_signal_everywhere() {
    let files = run(
        &[("top.vhd", SIGNAL)],
        "top.vhd",
        "s : bit",
        "Remove signal `s` everywhere",
    )
    .unwrap();
    let top = file(&files, "top.vhd");
    assert_eq!(
        top,
        SIGNAL
            .replace("  signal s : bit;\n", "")
            .replace("  s <= x;\n", "")
            .replace("a => s", "a => open")
            .replace("(clk, s)", "(clk)")
    );
}

#[test]
fn a_signal_read_in_an_expression_stays() {
    let text = SIGNAL.replace("  s <= x;\n", "  s <= x;\n  t <= s and x;\n");
    let err = run(
        &[("top.vhd", &text)],
        "top.vhd",
        "s : bit",
        "Remove signal `s` everywhere",
    )
    .unwrap_err();
    assert!(err.contains("is read on line 12"), "{err}");
}

#[test]
fn offered_where_the_interface_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("top.vhd");
    std::fs::write(&path, TOP).unwrap();
    let mut world = World::new(dir.path());
    let titles = |world: &mut World, at: &str| -> Vec<String> {
        refactors(world, Path::new(&path), {
            let o = TOP.find(at).unwrap();
            o..o
        })
        .into_iter()
        .map(|r| r.title)
        .collect()
    };
    assert_eq!(
        titles(&mut world, "b : in"),
        ["Update the instances of `sub` to its interface"]
    );
    assert_eq!(
        titles(&mut world, "signal d"),
        ["Remove signal `d` everywhere"]
    );
    assert!(titles(&mut world, "u1 :").is_empty());
}

#[test]
fn new_clauses_and_maps_and_arguments() {
    let leaf = "\
entity leaf is
  port (clk : in bit; q : out bit);
end entity;
package pkg is
  procedure tick(n : in natural);
end package;
";
    let top = "\
use work.pkg.all;
entity top is
end entity;
architecture rtl of top is
  component leaf
  end component;
  signal clk : bit;
begin
  u1 : leaf;
  u2 : entity work.leaf generic map (old => 1);
  process
  begin
    tick;
    wait;
  end process;
end architecture;
";
    let files = run(
        &[
            ("vfl.toml", "[format]\nindent = 2\n"),
            ("leaf.vhd", leaf),
            ("top.vhd", top),
        ],
        "leaf.vhd",
        "entity leaf",
        "Update the components and instances of `leaf` to its interface",
    )
    .unwrap();
    let out = file(&files, "top.vhd");
    assert!(
        out.contains("  component leaf\n    port (clk : in bit; q : out bit);\n  end component;"),
        "{out}"
    );
    assert!(
        out.contains("  u1 : leaf\n    port map (\n      clk => clk\n    );"),
        "{out}"
    );
    // The generic map of a generic that is gone goes.
    assert!(
        out.contains("  u2 : entity work.leaf\n    port map (\n      clk => clk\n    );"),
        "{out}"
    );

    let files = run(
        &[
            ("vfl.toml", "[format]\nindent = 2\n"),
            ("leaf.vhd", leaf),
            ("top.vhd", top),
        ],
        "leaf.vhd",
        "n : in",
        "Update the calls of `tick` to its parameters",
    )
    .unwrap();
    // A call without arguments gets them: the parameter's name, to fill in.
    assert!(
        file(&files, "top.vhd").contains("    tick(n => n);\n"),
        "{files:?}"
    );
}
