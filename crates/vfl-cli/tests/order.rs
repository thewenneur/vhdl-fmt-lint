//! End-to-end checks of `vfl order`.

use std::process::Command;

fn vfl(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vfl"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("vfl.toml"), "[project]\nstandard = \"2008\"\n").unwrap();
    std::fs::create_dir_all(root.join("rtl")).unwrap();
    std::fs::create_dir_all(root.join("my lib")).unwrap();
    std::fs::write(root.join("my lib/pkg.vhd"), "package pkg is end;").unwrap();
    std::fs::write(
        root.join("rtl/core.vhd"),
        "library util; use util.pkg.all;\nentity core is end;\narchitecture rtl of core is begin end;",
    )
    .unwrap();
    std::fs::write(
        root.join("rtl/a_tb.vhd"),
        "entity a_tb is end;\narchitecture sim of a_tb is begin\n  dut : entity work.core;\nend;",
    )
    .unwrap();
    std::fs::write(root.join("rtl/other.vhd"), "entity other is end;").unwrap();
    dir
}

#[test]
fn formats() {
    let dir = project();
    let out = vfl(dir.path(), &["order"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "util my lib/pkg.vhd\nwork rtl/core.vhd\nwork rtl/a_tb.vhd\nwork rtl/other.vhd\n"
    );

    let out = vfl(dir.path(), &["order", "--top", "a_tb", "-f", "ghdl"]);
    let script = String::from_utf8_lossy(&out.stdout);
    assert!(script.starts_with("#!/bin/sh\n"), "{script}");
    assert!(
        script.ends_with(
            "set -e\n\
             ghdl -a --std=08 --work=util 'my lib/pkg.vhd'\n\
             ghdl -a --std=08 --work=work rtl/core.vhd\n\
             ghdl -a --std=08 --work=work rtl/a_tb.vhd\n"
        ),
        "{script}"
    );

    let out = vfl(dir.path(), &["order", "--top", "core", "-f", "questa"]);
    let script = String::from_utf8_lossy(&out.stdout);
    assert!(
        script.ends_with(
            "vlib util\nvmap util util\nvlib work\nvmap work work\n\
             vcom -2008 -work util {my lib/pkg.vhd}\n\
             vcom -2008 -work work rtl/core.vhd\n"
        ),
        "{script}"
    );

    let out = vfl(dir.path(), &["order", "--top", "work.core", "-f", "vivado"]);
    let script = String::from_utf8_lossy(&out.stdout);
    assert!(
        script.ends_with(
            "read_vhdl -library util -vhdl2008 {my lib/pkg.vhd}\n\
             read_vhdl -library work -vhdl2008 rtl/core.vhd\n"
        ),
        "{script}"
    );

    let out = vfl(dir.path(), &["order", "-f", "json", "--top", "core"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["standard"], "2008");
    assert_eq!(json["libraries"], serde_json::json!(["util", "work"]));
    assert_eq!(json["files"][1]["path"], "rtl/core.vhd");
    assert_eq!(json["files"][1]["language"], "vhdl");

    let out = vfl(dir.path(), &["order", "--top", "missing"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no entity or configuration `missing`"));
}

#[test]
fn cycles_fail() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "").unwrap();
    std::fs::write(
        dir.path().join("a.vhd"),
        "use work.b.all; package a is end;",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("b.vhd"),
        "use work.a.all; package b is end;",
    )
    .unwrap();
    let out_file = dir.path().join("order.txt");
    let out = vfl(dir.path(), &["order", "-o", out_file.to_str().unwrap()]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("a.vhd (work), b.vhd (work)"), "{stderr}");
    assert_eq!(
        std::fs::read_to_string(&out_file).unwrap(),
        "work a.vhd\nwork b.vhd\n"
    );
}

/// SystemVerilog: packages before what imports them, headers left out,
/// and the include directories and macros in the scripts.
#[test]
fn systemverilog_packages_headers_and_options() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "vfl.toml",
        "[verilog]\nmode = \"full\"\ninclude_dirs = [\"inc\"]\ndefines = [\"SYNTH\", \"W=8\"]\n",
    );
    // A tool file adds its own, for the files it lists.
    write(
        "sim/files.f",
        "\"+incdir+../more inc\"\n+define+SIM=1+W=4\n../rtl/z_leaf.sv\n-work common\n../rtl/z_pkg.sv\n",
    );
    write("inc/z_defs.svh", "`define Z 1\n");
    write(
        "rtl/a_top.sv",
        "`include \"z_defs.svh\"\nmodule a_top import z_pkg::*; (bus_if.slave bus);\n  \
         z_leaf u ();\nendmodule\n",
    );
    write(
        "rtl/bus_if.sv",
        "interface bus_if;\n  logic a;\n  modport slave (input a);\nendinterface\n",
    );
    write("rtl/unused.v", "module unused;\nendmodule\n");
    // A header named from the directory of the file.
    write("inc/up.svh", "`define UP 1\n");
    write(
        "rtl/z_leaf.sv",
        "`include \"../inc/up.svh\"\nmodule z_leaf;\nendmodule\n",
    );
    write(
        "rtl/z_pkg.sv",
        "package z_pkg;\n  localparam W = 2;\nendpackage\n",
    );

    let out = vfl(root, &["order"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "work rtl/bus_if.sv\nwork rtl/unused.v\nwork rtl/z_leaf.sv\ncommon rtl/z_pkg.sv\n\
         work rtl/a_top.sv\n"
    );
    let out = vfl(root, &["order", "--top", "a_top"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "work rtl/bus_if.sv\nwork rtl/z_leaf.sv\ncommon rtl/z_pkg.sv\nwork rtl/a_top.sv\n"
    );
    // A file the tool file does not list has the options of vfl.toml
    // alone, and the library of the package it imports is searched.
    let out = vfl(root, &["order", "--top", "a_top", "-f", "questa"]);
    let script = String::from_utf8_lossy(&out.stdout);
    assert!(
        script.ends_with(
            "vlog -sv -work work -L common +incdir+inc +define+SYNTH +define+W=8 rtl/a_top.sv\n"
        ),
        "{script}"
    );

    let out = vfl(root, &["order", "--top", "z_leaf", "-f", "questa"]);
    let script = String::from_utf8_lossy(&out.stdout);
    assert!(
        script.ends_with(
            "vlog -sv -work work +incdir+inc {+incdir+more inc} +define+SIM=1 +define+SYNTH \
             +define+W=8 rtl/z_leaf.sv\n"
        ),
        "{script}"
    );
    let out = vfl(root, &["order", "--top", "z_leaf", "-f", "vivado"]);
    let script = String::from_utf8_lossy(&out.stdout);
    assert!(
        script.ends_with(
            "set_property include_dirs [list inc {more inc}] [current_fileset]\n\
             set_property verilog_define [list SIM=1 SYNTH W=8] [current_fileset]\n\
             read_verilog -library work -sv rtl/z_leaf.sv\n"
        ),
        "{script}"
    );
    let out = vfl(root, &["order", "-f", "json"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // Those of every file together, and each file's own.
    assert_eq!(json["include_dirs"], serde_json::json!(["inc", "more inc"]));
    assert_eq!(
        json["defines"],
        serde_json::json!(["SYNTH", "W=8", "SIM=1"])
    );
    assert_eq!(json["files"][3]["path"], "rtl/z_pkg.sv");
    assert_eq!(json["files"][3]["language"], "systemverilog");
    assert_eq!(json["files"][3]["library"], "common");
    assert_eq!(
        json["files"][2]["defines"],
        serde_json::json!(["SIM=1", "SYNTH", "W=8"])
    );
    assert_eq!(
        json["files"][4]["defines"],
        serde_json::json!(["SYNTH", "W=8"])
    );
    assert_eq!(json["files"][4]["include_dirs"], serde_json::json!(["inc"]));

    // `vfl project` and `vfl config show` say what the tool file gives.
    let out = vfl(root, &["project"]);
    let shown = String::from_utf8_lossy(&out.stdout);
    assert!(
        shown.contains(
            "verilog include directory: more inc (sim/files.f)\n\
             verilog define: SIM=1 (sim/files.f)\nverilog define: W=4 (sim/files.f)\n"
        ),
        "{shown}"
    );
    let out = vfl(root, &["config", "show"]);
    let shown = String::from_utf8_lossy(&out.stdout);
    assert!(
        shown.contains("# from tool files: verilog define: SIM=1 ("),
        "{shown}"
    );
}

/// A project without Verilog files has none of this in its output.
#[test]
fn vhdl_only_json_has_no_verilog_options() {
    let dir = project();
    let out = vfl(dir.path(), &["order", "-f", "json"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["include_dirs"], serde_json::json!([]));
    assert_eq!(json["defines"], serde_json::json!([]));
}
