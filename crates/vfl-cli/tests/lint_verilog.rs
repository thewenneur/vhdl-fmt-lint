//! End-to-end checks of `vfl lint` on Verilog and SystemVerilog files.
//!
//! The files in `tests/verilog` mark the problems they must have with a
//! `// expect: rule-a, rule-b` comment on the line reported; every
//! problem reported must be marked and every mark reported.

use std::collections::BTreeSet;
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

/// (file, line, rule)
type Problem = (String, usize, String);

fn expected(dir: &Path) -> BTreeSet<Problem> {
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !matches!(path.extension().and_then(|e| e.to_str()), Some("v" | "sv")) {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        for (i, line) in text.lines().enumerate() {
            if let Some((_, rules)) = line.split_once("// expect: ") {
                for rule in rules.split(',') {
                    out.insert((name.clone(), i + 1, rule.trim().to_owned()));
                }
            }
        }
    }
    out
}

/// `file:line:col: level[rule] message`
fn reported(stdout: &str) -> BTreeSet<Problem> {
    stdout
        .lines()
        .map(|line| {
            let mut parts = line.splitn(4, ':');
            let file = parts.next().unwrap().to_owned();
            let line_number = parts.next().unwrap().parse().unwrap();
            let rest = parts.nth(1).unwrap();
            let rule = rest.split_once('[').unwrap().1.split_once(']').unwrap().0;
            (file, line_number, rule.to_owned())
        })
        .collect()
}

#[test]
fn reports_what_the_files_expect() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/verilog");
    let (ok, stdout, stderr) = vfl(&dir, &["lint", "--output-format", "concise"]);
    assert!(!ok, "{stderr}");
    assert!(!stderr.contains("warning:"), "{stderr}");
    let expected = expected(&dir);
    let reported = reported(&stdout);
    let missing: Vec<_> = expected.difference(&reported).collect();
    let unexpected: Vec<_> = reported.difference(&expected).collect();
    assert!(
        missing.is_empty() && unexpected.is_empty(),
        "missing: {missing:#?}\nunexpected: {unexpected:#?}\n{stdout}"
    );
}

#[test]
fn fixes_assignments_and_connections() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[lint]\npreset = \"strict\"\n[verilog]\nmode = \"full\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("fix.sv"),
        "`default_nettype none\n\
         module leaf (input wire a, output wire y);\n  assign y = a;\nendmodule\n\
         module fix (input wire clk, input wire d, output reg q, output reg r, output wire y);\n\
         \x20 always @(posedge clk) q = d;\n\
         \x20 always @* r <= d;\n\
         \x20 leaf u (d, y);\n\
         endmodule\n",
    )
    .unwrap();
    let (_, stdout, stderr) = vfl(dir.path(), &["lint", "--fix", "--unsafe-fixes"]);
    let fixed = std::fs::read_to_string(dir.path().join("fix.sv")).unwrap();
    assert!(
        fixed.contains("always @(posedge clk) q <= d;"),
        "{fixed}{stdout}{stderr}"
    );
    // `style/process-all` of the strict preset then writes `always_comb`.
    assert!(fixed.contains("always_comb r = d;"), "{fixed}");
    assert!(fixed.contains("leaf u (.a(d), .y(y));"), "{fixed}");
}

#[test]
fn lints_only_the_requested_verilog_files() {
    let dir = tempfile::tempdir().unwrap();
    let bad = "module bad (output wire y);\n  assign y = missing;\nendmodule\n";
    std::fs::write(dir.path().join("a.v"), bad).unwrap();
    std::fs::write(dir.path().join("b.v"), bad.replace("bad", "other")).unwrap();
    // Names only (the default), and off: nothing in Verilog is reported.
    for config in ["", "[verilog]\nmode = \"off\"\n"] {
        std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
        let (ok, stdout, stderr) = vfl(dir.path(), &["lint", "--output-format", "concise"]);
        assert!(ok && stdout.is_empty(), "{stdout}{stderr}");
        let (ok, stdout, stderr) = vfl(dir.path(), &["lint", "a.v"]);
        assert!(ok && stdout.is_empty(), "{stdout}{stderr}");
        assert!(stderr.contains("mode = \"full\""), "{stderr}");
    }
    std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    let (_, stdout, _) = vfl(dir.path(), &["lint", "--output-format", "concise", "a.v"]);
    assert!(stdout.contains("a.v:2:14"), "{stdout}");
    assert!(!stdout.contains("b.v"), "{stdout}");
}

#[test]
fn a_piece_of_code_another_file_includes_is_checked_as_that_piece() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    // A list of ports is not a file of modules, and has no error as a
    // list of ports. Its macros may come from the file that includes it.
    std::fs::write(
        dir.path().join("ports.svh"),
        "input logic [`W-1:0] a,\noutput logic y\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("top.sv"),
        "`define W 2\n`define DRIVE(q, d) assign q = d;\n\
         module top (\n`include \"ports.svh\"\n);\n  `DRIVE(y, ^a)\nendmodule\n",
    )
    .unwrap();
    for command in ["check", "lint"] {
        let (ok, stdout, stderr) = vfl(dir.path(), &[command]);
        assert!(ok && stdout.is_empty(), "{command}: {stdout}{stderr}");
    }
    // An error in it is reported, in a complete file that is included too.
    std::fs::write(dir.path().join("ports.svh"), "input logic a,\noutput 3\n").unwrap();
    let header = "package defs;\n  localparam int A = ;\nendpackage\n";
    std::fs::write(dir.path().join("defs.sv"), header).unwrap();
    std::fs::write(
        dir.path().join("use.sv"),
        "`include \"defs.sv\"\nmodule use_defs;\nendmodule\n",
    )
    .unwrap();
    for command in ["check", "lint"] {
        let args = [command, "--output-format", "concise"];
        let (ok, stdout, stderr) = vfl(dir.path(), &args[..if command == "lint" { 3 } else { 1 }]);
        assert!(!ok, "{command}: {stdout}{stderr}");
        assert!(stdout.contains("ports.svh:"), "{command}: {stdout}{stderr}");
        assert!(
            stdout.contains("defs.sv:2:21"),
            "{command}: {stdout}{stderr}"
        );
    }
}

#[test]
fn names_that_are_not_checked_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    std::fs::write(
        dir.path().join("m.sv"),
        "module m (input logic d);\n  `ASSERT(a_chk, d)\nendmodule\n\
         module n (input logic d);\n  `ASSERT(a_chk, d)\nendmodule\n",
    )
    .unwrap();
    let (_, _, stderr) = vfl(dir.path(), &["lint"]);
    assert!(
        stderr.contains("names not checked in 2 Verilog modules (verilog/unchecked-names)"),
        "{stderr}"
    );
    std::fs::write(dir.path().join("m.sv"), "module m;\nendmodule\n").unwrap();
    let (_, _, stderr) = vfl(dir.path(), &["lint"]);
    assert!(!stderr.contains("names not checked"), "{stderr}");
}

#[test]
fn a_define_file_that_is_not_there_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let config = "[verilog]\nmode = \"full\"\ndefine_files = [\"defs.vh\", \"gone.vh\"]\n";
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    std::fs::write(dir.path().join("defs.vh"), "`define W 8\n").unwrap();
    std::fs::write(
        dir.path().join("m.v"),
        "module m (input [`W-1:0] a);\nendmodule\n",
    )
    .unwrap();
    let (ok, stdout, stderr) = vfl(dir.path(), &["lint"]);
    assert!(ok && stdout.is_empty(), "{stdout}{stderr}");
    assert!(
        stderr.contains("warning: `define_files` of `[verilog]`: there is no file `gone.vh`"),
        "{stderr}"
    );
    assert!(!stderr.contains("`defs.vh`"), "{stderr}");
}

/// A VHDL testbench verifies a requirement that a Verilog module defines, in
/// a `//` comment or in a `/* */` one.
#[test]
fn a_requirement_of_a_verilog_module_is_known_to_vhdl() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("fifo.sv"),
        "// @req FIFO-1: Words keep their order.\n/*\n * @req FIFO-2 Never overflows.\n */\n\
         module fifo;\nendmodule\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("tb.vhd"),
        "entity tb is\nend entity tb;\n\narchitecture sim of tb is\nbegin\n\
         \x20   -- @verifies FIFO-1, FIFO-2, FIFO-9: all of it\n\
         \x20   dut : entity work.fifo;\nend architecture sim;\n",
    )
    .unwrap();
    let (_, stdout, stderr) = vfl(dir.path(), &["lint", "--output-format", "concise"]);
    assert_eq!(
        stdout,
        "tb.vhd:6:5: info[doc/stale-reference] no `@req` comment of the project defines \
         requirement `FIFO-9`\n",
        "{stderr}"
    );
}

/// `vfl fmt` leaves a piece of code another file includes as it is, as
/// `vfl check` and `vfl lint` accept it.
#[test]
fn a_piece_of_code_another_file_includes_is_not_formatted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    let names = "// names\nIDLE,\n   BUSY,\n";
    std::fs::write(dir.path().join("state_names.svh"), names).unwrap();
    std::fs::write(
        dir.path().join("frag.sv"),
        "module frag (\n    input  logic a_i,\n    output logic q_o\n);\n    typedef enum logic \
         [1:0] {\n        `include \"state_names.svh\"\n        DONE\n    } state_e;\n    \
         state_e s;\n    assign s   = a_i ? BUSY : IDLE;\n    assign q_o = (s == \
         DONE);\nendmodule\n",
    )
    .unwrap();
    for args in [&["check"][..], &["lint"], &["fmt"], &["fmt", "--check"]] {
        let (ok, stdout, stderr) = vfl(dir.path(), args);
        assert!(ok, "{args:?}: {stdout}{stderr}");
    }
    let kept = std::fs::read_to_string(dir.path().join("state_names.svh")).unwrap();
    assert_eq!(kept, names);
    // A file with an error is still refused.
    std::fs::write(dir.path().join("state_names.svh"), "IDLE,\nBUSY 3\n").unwrap();
    let (ok, _, stderr) = vfl(dir.path(), &["fmt", "--check"]);
    assert!(
        !ok && stderr.contains("state_names.svh:1:1: error"),
        "{stderr}"
    );
}

/// `vfl lint --fix` leaves no more errors than it found: the `default`
/// that `style/case-others` adds to a `case` that lists every value is
/// not a path that leaves a latch.
#[test]
fn fixing_a_full_case_infers_no_latch() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[verilog]\nmode = \"full\"\n[lint]\npreset = \"strict\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("full.sv"),
        "module full (input logic [1:0] sel_i, output logic q_o);\n  always_comb begin : p_sel\n    \
         case (sel_i)\n      2'd0: q_o = 1'b0;\n      2'd1: q_o = 1'b1;\n      2'd2: q_o = \
         1'b0;\n      2'd3: q_o = 1'b1;\n    endcase\n  end\nendmodule\n",
    )
    .unwrap();
    let args = ["lint", "--fix", "--output-format", "concise"];
    let (ok, stdout, stderr) = vfl(dir.path(), &args);
    let fixed = std::fs::read_to_string(dir.path().join("full.sv")).unwrap();
    assert!(fixed.contains("default: ;"), "{fixed}");
    assert!(ok && !stdout.contains("inferred-latch"), "{stdout}{stderr}");
}

/// A chain of more `else if` than statements may nest (a generated
/// address decoder) is checked, formatted and linted with every rule.
#[test]
fn a_long_else_if_chain_is_not_nesting() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[verilog]\nmode = \"full\"\n[lint]\npreset = \"strict\"\n",
    )
    .unwrap();
    let n = 1000;
    let branches: String = (1..n)
        .map(|i| format!("            else if (a_i == {i}) b_o = {i};\n"))
        .collect();
    let conditions: String = (1..n)
        .map(|i| format!("(a_i == {i}) ? 16'd{i} :\n"))
        .collect();
    let items: String = (1..n)
        .map(|i| format!("    else if (P == {i}) assign d_o = {i};\n"))
        .collect();
    std::fs::write(
        dir.path().join("chain.sv"),
        format!(
            "module chain #(parameter int P = 0) (\n    input  logic [15:0] a_i,\n    output logic \
             [15:0] b_o,\n    output logic [15:0] c_o,\n    output logic [15:0] d_o\n);\n    \
             always_comb begin : p_decode\n            if (a_i == 0) b_o = 0;\n{branches}            \
             else b_o = 1;\n    end\n    assign c_o = {conditions}16'd0;\n    if (P == 0) assign \
             d_o = 0;\n{items}    else assign d_o = 1;\nendmodule\n"
        ),
    )
    .unwrap();
    let (ok, stdout, stderr) = vfl(dir.path(), &["check"]);
    assert!(ok, "{stdout}{stderr}");
    let (_, stdout, stderr) = vfl(dir.path(), &["lint", "--output-format", "concise"]);
    assert!(stderr.contains("0 errors"), "{stdout}{stderr}");
    let (ok, stdout, stderr) = vfl(dir.path(), &["fmt"]);
    assert!(ok, "{stdout}{stderr}");
    let (ok, stdout, stderr) = vfl(dir.path(), &["fmt", "--check"]);
    assert!(ok, "{stdout}{stderr}");
}
