//! End-to-end checks of `vfl doc` and `vfl schema`.

use std::path::Path;
use std::process::Command;

fn vfl(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_vfl"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

const BLINK: &str = "\
--! Blinks a LED.
entity blink is
  port (clk : in bit; led : out bit);
end;

architecture rtl of blink is
  type state_t is (OFF, ON_);
  signal state : state_t := OFF;
begin
  process (clk) begin
    if clk'event and clk = '1' then
      case state is
        when OFF => state <= ON_;
        when ON_ => state <= OFF;
      end case;
    end if;
  end process;
end;

entity top is
end;

architecture str of top is
begin
  u_blink : entity work.blink port map (clk => '0', led => open);
end;
";

#[test]
fn doc_writes_the_configured_format_under_the_root() {
    let dir = project(&[
        (
            "vfl.toml",
            "[doc]\nformat = \"markdown\"\nout_dir = \"site\"\ntitle = \"Blinky\"\n",
        ),
        ("src/blink.vhd", BLINK),
    ]);
    let (ok, stdout, stderr) = vfl(&dir.path().join("src"), &["doc"]);
    assert!(ok, "{stdout}{stderr}");
    assert!(stderr.contains("2 entities, 0 packages"), "{stderr}");
    let site = dir.path().join("site");
    let index = std::fs::read_to_string(site.join("index.md")).unwrap();
    assert!(index.starts_with("# Blinky\n"), "{index}");
    assert!(site.join("work.blink.symbol.svg").exists());
    assert!(site.join("work.blink.rtl.fsm-state.svg").exists());

    // Flags override the config.
    let (ok, stdout, stderr) = vfl(
        dir.path(),
        &["doc", "--format", "html", "-o", "html", "--title", "T"],
    );
    assert!(ok, "{stdout}{stderr}");
    let index = std::fs::read_to_string(dir.path().join("html/index.html")).unwrap();
    assert!(index.contains("<title>T - T</title>"), "{index}");
}

#[test]
fn doc_page_for_prints_the_page_of_a_file() {
    let dir = project(&[
        ("vfl.toml", "[doc]\nformat = \"markdown\"\n"),
        ("src/blink.vhd", BLINK),
        (
            "src/pkg.vhd",
            "package util is\n  constant W : natural := 8;\nend package;\n",
        ),
        ("src/empty.vhd", "-- nothing\n"),
    ]);
    let out = dir.path().join("out");
    let page_for = |file: &str| {
        let (ok, stdout, stderr) = vfl(
            &dir.path().join("src"),
            &[
                "doc",
                "..",
                "--format",
                "html",
                "-o",
                out.to_str().unwrap(),
                "--page-for",
                file,
            ],
        );
        assert!(ok, "{stdout}{stderr}");
        let page = std::path::PathBuf::from(stdout.trim_end());
        assert!(page.is_absolute() && page.exists(), "{stdout}");
        page.file_name().unwrap().to_string_lossy().into_owned()
    };
    // The first entity of the file, relative to the working directory.
    assert_eq!(page_for("blink.vhd"), "work.blink.html");
    // Absolute paths work too; a file with only a package gives its page.
    let pkg = dir.path().join("src/pkg.vhd");
    assert_eq!(page_for(pkg.to_str().unwrap()), "work.util.html");
    // Nothing declared: the index.
    assert_eq!(page_for("empty.vhd"), "index.html");
    assert!(out.join("index.html").exists());
}

#[test]
fn schema_draws_one_diagram() {
    let dir = project(&[("vfl.toml", ""), ("blink.vhd", BLINK)]);
    let (ok, stdout, stderr) = vfl(dir.path(), &["schema", "symbol", "blink"]);
    assert!(ok, "{stderr}");
    assert!(
        stdout.starts_with("<svg") && stdout.contains(">led</text>"),
        "{stdout}"
    );

    let (ok, stdout, stderr) = vfl(
        dir.path(),
        &["schema", "fsm", "work.blink", "-f", "mermaid"],
    );
    assert!(ok, "{stderr}");
    assert_eq!(
        stdout,
        "stateDiagram-v2\n  [*] --> OFF\n  OFF --> ON_\n  ON_ --> OFF\n"
    );

    let (ok, stdout, stderr) = vfl(dir.path(), &["schema", "hierarchy", "-f", "dot"]);
    assert!(ok, "{stderr}");
    assert!(stdout.contains("n0 -> n1 [label=\"u_blink\"];"), "{stdout}");

    let (ok, _, stderr) = vfl(dir.path(), &["schema", "symbol", "nope"]);
    assert!(!ok);
    assert!(stderr.contains("no entity named `nope`"), "{stderr}");
    let (ok, _, stderr) = vfl(dir.path(), &["schema", "symbol", "blink", "-f", "dot"]);
    assert!(!ok);
    assert!(stderr.contains("SVG only"), "{stderr}");
}

/// The generated documentation committed in `examples/uart/doc` and
/// `examples/mixed/doc` matches what `vfl doc` writes now. To update it:
/// `cd examples/uart && vfl doc .`.
#[test]
fn example_doc_is_up_to_date() {
    for name in ["uart", "mixed"] {
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name);
        let out = tempfile::tempdir().unwrap();
        let (ok, _, err) = vfl(&example, &["doc", ".", "-o", out.path().to_str().unwrap()]);
        assert!(ok, "{err}");
        let committed = example.join("doc");
        let mut names: Vec<_> = std::fs::read_dir(out.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        let mut stale = Vec::new();
        for name in &names {
            let fresh = std::fs::read_to_string(out.path().join(name)).unwrap();
            let old = std::fs::read_to_string(committed.join(name)).unwrap_or_default();
            // Git may check the files out with CRLF line ends.
            if fresh != old.replace("\r\n", "\n") {
                stale.push(name.to_string_lossy().into_owned());
            }
        }
        assert!(
            stale.is_empty(),
            "examples/{name}/doc is out of date ({stale:?}): run `vfl doc .` in examples/{name}"
        );
    }
}

#[test]
fn doc_and_schema_use_the_configured_theme() {
    let dir = project(&[
        (
            "vfl.toml",
            "[doc.theme]\nmono_font = \"'Fira Code', monospace\"\n\
             [doc.theme.light]\naccent = \"#8250df\"\n[doc.theme.dark]\nbackground = \"#000000\"\n",
        ),
        ("blink.vhd", BLINK),
    ]);
    let (ok, _, err) = vfl(dir.path(), &["doc", "."]);
    assert!(ok, "{err}");
    let page = std::fs::read_to_string(dir.path().join("doc/work.blink.html")).unwrap();
    assert!(page.contains("--link:#8250df"), "{page}");
    assert!(page.contains(":root{--bg:#000000;"), "{page}");
    assert!(page.contains(".vfl-wire{stroke:#8250df;"), "{page}");
    assert!(
        page.contains("font-family:'Fira Code', monospace;"),
        "{page}"
    );
    assert!(page.contains("prefers-color-scheme:dark"), "{page}");

    // --theme fixes one mode, for this run only.
    let (ok, svg, err) = vfl(
        dir.path(),
        &["schema", "symbol", "blink", "--theme", "dark"],
    );
    assert!(ok, "{err}");
    assert!(!svg.contains("prefers-color-scheme"), "{svg}");
    assert!(svg.contains(".vfl-label-bg{fill:#000000}"), "{svg}");
    assert!(!svg.contains("#8250df"), "{svg}");

    std::fs::write(
        dir.path().join("vfl.toml"),
        "[doc.theme.light]\naccent = \"red;}\"\n",
    )
    .unwrap();
    let (ok, _, err) = vfl(dir.path(), &["doc", "."]);
    assert!(!ok);
    assert!(err.contains("not allowed in a CSS value"), "{err}");
}

const COUNTER_V: &str = "\
// A counter.
// @req CNT-1: Counts up by one in each cycle `en` is high.
module counter #(parameter WIDTH = 8) (
  input  wire             clk,   // clock
  input  wire             rst_n, // @req CNT-2: `q` is zero after a reset.
  input  wire             en,
  output reg  [WIDTH-1:0] q
);
  localparam IDLE = 2'd0, RUN = 2'd1;
  reg [1:0] state;
  wire [WIDTH-1:0] nxt;
  assign nxt = q + 1'b1;
  // @spec Asynchronous reset, active low.
  always @(posedge clk or negedge rst_n) begin : tick
    if (!rst_n) begin q <= 0; state <= IDLE; end
    else begin
      case (state)
        IDLE: if (en) state <= RUN;
        RUN: begin q <= nxt; state <= IDLE; end
        default: state <= IDLE;
      endcase
    end
  end
endmodule

module top;
  wire [7:0] q;
  counter u_counter (.clk(1'b0), .rst_n(1'b1), .en(1'b1), .q(q));
endmodule
";

#[test]
fn doc_and_schema_read_verilog_modules() {
    let dir = project(&[
        ("vfl.toml", "[doc]\nformat = \"markdown\"\n"),
        ("src/counter.v", COUNTER_V),
    ]);
    let (ok, stdout, stderr) = vfl(dir.path(), &["doc"]);
    assert!(ok, "{stdout}{stderr}");
    assert!(stderr.contains("2 modules, 0 packages"), "{stderr}");
    let page = std::fs::read_to_string(dir.path().join("doc/work.counter.md")).unwrap();
    assert!(page.contains("# Module `counter`"), "{page}");
    assert!(
        page.contains("| `tick` | `posedge clk`, `negedge rst_n` | `clk` | `q`, `state` |"),
        "{page}"
    );
    assert!(page.contains("| `nxt` | `wire [WIDTH-1:0]` |"), "{page}");
    // The spec comments stay out of the documentation.
    assert!(
        page.contains("A counter.") && !page.contains("CNT-1"),
        "{page}"
    );

    let (ok, stdout, stderr) = vfl(dir.path(), &["schema", "fsm", "counter", "-f", "mermaid"]);
    assert!(ok, "{stderr}");
    assert_eq!(
        stdout,
        "stateDiagram-v2\n  [*] --> IDLE\n  IDLE --> RUN : en\n  RUN --> IDLE\n"
    );
    for (kind, text) in [
        ("dataflow", ">tick</text>"),
        ("resets", ">rst_n</text>"),
        ("combinational", ">nxt</text>"),
    ] {
        let (ok, stdout, stderr) = vfl(dir.path(), &["schema", kind, "counter"]);
        assert!(ok, "{kind}: {stderr}");
        assert!(
            stdout.starts_with("<svg") && stdout.contains(text),
            "{kind}: {stdout}"
        );
    }
}
