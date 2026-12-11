//! End-to-end checks of `vfl new`.

use std::process::Command;

fn vfl(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vfl"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

const ALU: &str = "\
library ieee;
use ieee.std_logic_1164.all;

entity alu is
  port (
    clk : in  std_logic;
    rst : in  std_logic;
    y   : out std_logic
  );
end entity;
";

#[test]
fn testbench_and_templates() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[format]\nkeyword_case = \"upper\"\n[generate]\ntestbench_name = \"tb_{entity}\"\n",
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("rtl")).unwrap();
    std::fs::write(dir.path().join("rtl/alu.vhd"), ALU).unwrap();

    let out = vfl(dir.path(), &["new", "tb", "alu"]);
    assert!(out.status.success(), "{out:?}");
    let tb = std::fs::read_to_string(dir.path().join("rtl/tb_alu.vhd")).unwrap();
    assert!(tb.contains("ENTITY tb_alu IS"), "{tb}");
    assert!(tb.contains("COMPONENT alu IS"), "{tb}");
    assert!(tb.contains("dut : alu"), "{tb}");
    assert!(
        tb.contains("SIGNAL rst          : std_logic := '1'  ;"),
        "{tb}"
    );

    // An existing file is kept unless forced.
    let again = vfl(dir.path(), &["new", "tb", "alu"]);
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("--force"));
    assert!(
        vfl(dir.path(), &["new", "tb", "alu", "--force"])
            .status
            .success()
    );

    let instance = vfl(dir.path(), &["new", "instance", "work.alu"]);
    assert!(instance.status.success(), "{instance:?}");
    assert!(String::from_utf8_lossy(&instance.stdout).starts_with("u_alu : ENTITY work.alu\n"));

    let component = vfl(dir.path(), &["new", "component", "ALU"]);
    assert!(String::from_utf8_lossy(&component.stdout).starts_with("COMPONENT alu IS\n"));

    let missing = vfl(dir.path(), &["new", "tb", "nope"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no entity `nope`"));
}

const COUNTER: &str = "\
module counter #(
  parameter WIDTH = 8
) (
  input  logic             clk,
  input  logic             rst_n,
  output logic [WIDTH-1:0] q
);
  always_ff @(posedge clk or negedge rst_n)
    if (!rst_n) q <= '0;
    else q <= q + 1'b1;
endmodule
";

#[test]
fn verilog_modules_and_languages() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("rtl")).unwrap();
    std::fs::write(dir.path().join("rtl/alu.vhd"), ALU).unwrap();
    std::fs::write(dir.path().join("rtl/counter.sv"), COUNTER).unwrap();
    let stdout = |args: &[&str]| {
        let out = vfl(dir.path(), args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };

    // A module is found as an entity is, with the default `[verilog]`
    // mode too; its instantiation is in its language.
    let instance = stdout(&["new", "instance", "counter"]);
    assert!(
        instance.starts_with("counter #(\n    .WIDTH(WIDTH)\n) u_counter (\n    .clk  (clk),"),
        "{instance}"
    );
    // What a VHDL architecture needs to instantiate it.
    let component = stdout(&["new", "component", "work.counter"]);
    assert!(
        component.starts_with("component counter is\n"),
        "{component}"
    );
    assert!(
        component.contains("q     : out std_logic_vector(WIDTH - 1 downto 0)"),
        "{component}"
    );
    let instance = stdout(&["new", "component-instance", "counter"]);
    assert!(instance.starts_with("u_counter : counter\n"), "{instance}");
    let instance = stdout(&["new", "instance", "counter", "--lang", "vhdl"]);
    assert!(
        instance.starts_with("u_counter : entity work.counter\n"),
        "{instance}"
    );

    // The testbench of a module is written next to it, in its language.
    let out = vfl(dir.path(), &["new", "tb", "counter"]);
    assert!(out.status.success(), "{out:?}");
    let tb = std::fs::read_to_string(dir.path().join("rtl/counter_tb.sv")).unwrap();
    assert!(tb.contains("module counter_tb;"), "{tb}");
    assert!(tb.contains("logic [WIDTH-1:0] q"), "{tb}");
    assert!(tb.contains("repeat (5) @(posedge clk);"), "{tb}");
    let out = vfl(dir.path(), &["new", "tb", "counter", "--lang", "vhdl"]);
    assert!(out.status.success(), "{out:?}");
    let tb = std::fs::read_to_string(dir.path().join("rtl/counter_tb.vhd")).unwrap();
    assert!(tb.contains("entity counter_tb is"), "{tb}");
    assert!(tb.contains("dut : counter"), "{tb}");

    // An entity in Verilog, for a module that instantiates it.
    let instance = stdout(&["new", "instance", "alu", "--lang", "verilog"]);
    assert!(
        instance.starts_with("alu u_alu (\n    .clk(clk),"),
        "{instance}"
    );
    let out = vfl(dir.path(), &["new", "tb", "alu", "--lang", "sv"]);
    assert!(out.status.success(), "{out:?}");
    let tb = std::fs::read_to_string(dir.path().join("rtl/alu_tb.sv")).unwrap();
    assert!(tb.contains("logic rst = 1'b1"), "{tb}");
    let tb = stdout(&["new", "tb", "alu", "--lang", "verilog", "-o", "-"]);
    assert!(tb.contains("reg  rst = 1'b1"), "{tb}");

    // A SystemVerilog module in Verilog: the testbench is a `.v` file a
    // Verilog compiler reads, with a TODO for what it cannot say.
    std::fs::write(
        dir.path().join("rtl/typed.sv"),
        "module typed import p::*; #(parameter int W = 8, parameter type T = logic)\n  \
         (input logic clk, input T d, output logic [W-1:0] q);\nendmodule\n",
    )
    .unwrap();
    let out = vfl(dir.path(), &["new", "tb", "typed", "--lang", "verilog"]);
    assert!(out.status.success(), "{out:?}");
    let tb = std::fs::read_to_string(dir.path().join("rtl/typed_tb.v")).unwrap();
    assert!(tb.contains("localparam integer W"), "{tb}");
    assert!(
        tb.contains("// TODO: the type parameter T has no Verilog form."),
        "{tb}"
    );
    assert!(tb.contains("// TODO: the type (SystemVerilog `T`)"), "{tb}");
    assert!(
        !tb.contains("logic") && !tb.contains("import p::*;\n"),
        "{tb}"
    );
    // An escaped name stays one.
    std::fs::write(
        dir.path().join("rtl/esc.v"),
        "module esc (input a, output \\out[0] );\nendmodule\n",
    )
    .unwrap();
    let instance = stdout(&["new", "instance", "esc"]);
    assert!(instance.contains(".\\out[0] (\\out[0] )\n"), "{instance}");

    // A component is VHDL.
    let component = vfl(dir.path(), &["new", "component", "counter", "--lang", "sv"]);
    assert!(!component.status.success());
    assert!(
        String::from_utf8_lossy(&component.stderr).contains("a component declaration is VHDL code"),
        "{component:?}"
    );
    let missing = vfl(dir.path(), &["new", "tb", "nope"]);
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no entity or module `nope`"));
}

/// The ports of a module with escaped names are extended identifiers in
/// VHDL: what `vfl new` writes for them is what `vfl lint` accepts, in
/// both languages, and `vfl doc` draws each port once.
#[test]
fn escaped_names_of_a_module() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write("vfl.toml", "[verilog]\nmode = \"full\"\n");
    write(
        "esc.v",
        "module esc (clk, \\d-in , \\q.out , \\bus$out );\n  input clk;\n  input \\d-in ;\n  \
         output reg \\q.out ;\n  output \\bus$out ;\n  always @(posedge clk) \\q.out <= \\d-in \
         ;\n  assign bus$out = clk;\nendmodule\n",
    );
    write(
        "top.v",
        "module top (input clk, input d, output q, output b);\n  esc u_esc (.clk(clk), .\\d-in \
         (d), .\\q.out (q), .bus$out(b));\nendmodule\n",
    );
    let instance = vfl(dir.path(), &["new", "instance", "esc", "--lang", "vhdl"]);
    let instance = String::from_utf8_lossy(&instance.stdout).into_owned();
    assert!(instance.contains("\\d-in\\ "), "{instance}");
    assert!(instance.contains("\\bus$out\\ "), "{instance}");
    write(
        "t.vhd",
        &format!(
            "library ieee;\nuse ieee.std_logic_1164.all;\n\nentity t is\n  port (clk : in \
             std_logic; q : out std_logic);\nend entity;\n\narchitecture rtl of t is\n  signal \
             \\d-in\\, \\q.out\\, \\bus$out\\ : std_logic;\nbegin\n  \\d-in\\ <= clk;\n  q <= \
             \\q.out\\ and \\bus$out\\;\n  {instance}end architecture;\n"
        ),
    );
    let out = vfl(dir.path(), &["new", "tb", "esc", "--lang", "vhdl"]);
    assert!(out.status.success(), "{out:?}");
    let out = vfl(dir.path(), &["lint", "--output-format", "concise"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && !stdout.contains("error["),
        "{stdout}"
    );
    // A port VHDL cannot name is still missing.
    let broken = std::fs::read_to_string(dir.path().join("t.vhd")).unwrap();
    write("t.vhd", &broken.replace("\\d-in\\    =>", "\\d_in\\    =>"));
    let out = vfl(dir.path(), &["lint", "--output-format", "concise"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("has no port `\\d_in\\`"), "{stdout}");
    let out = vfl(dir.path(), &["schema", "block", "top"]);
    let svg = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(svg.matches(">d-in<").count(), 1, "{svg}");
    assert_eq!(svg.matches(">q.out<").count(), 1, "{svg}");
    assert!(!svg.contains("=&gt;"), "{svg}");
}

#[test]
fn component_package_and_package_body() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "").unwrap();
    std::fs::write(dir.path().join("alu.vhd"), ALU).unwrap();
    std::fs::write(
        dir.path().join("util.vhd"),
        "package util is\n  procedure tick;\nend package;\n",
    )
    .unwrap();

    let out = vfl(dir.path(), &["new", "package", "work"]);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("package work_components is\n"), "{text}");
    assert!(text.contains("    component alu is\n"), "{text}");

    let named = vfl(dir.path(), &["new", "pkg", "work.parts", "-o", "parts.vhd"]);
    assert!(named.status.success(), "{named:?}");
    let parts = std::fs::read_to_string(dir.path().join("parts.vhd")).unwrap();
    assert!(parts.contains("package parts is\n"), "{parts}");

    let body = vfl(dir.path(), &["new", "body", "util"]);
    assert!(body.status.success(), "{body:?}");
    assert!(
        String::from_utf8_lossy(&body.stdout).contains("    procedure tick is\n"),
        "{body:?}"
    );
    assert!(!vfl(dir.path(), &["new", "body", "nope"]).status.success());

    // `[generate] components_package_name` names it.
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[generate]\ncomponents_package_name = \"{library}_comp_pkg\"\n",
    )
    .unwrap();
    let out = vfl(dir.path(), &["new", "package", "work"]);
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("package work_comp_pkg is\n"), "{text}");
}
