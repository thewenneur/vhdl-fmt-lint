//! End-to-end checks of `vfl fmt`.

use std::process::Command;

fn vfl(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vfl"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn fmt_check_then_rewrite() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "[format]\nindent = 4\n").unwrap();
    let file = dir.path().join("e.vhd");
    std::fs::write(&file, "ENTITY e IS END;\n").unwrap();

    let check = vfl(dir.path(), &["fmt", "--check"]);
    assert!(!check.status.success());
    assert!(String::from_utf8_lossy(&check.stdout).contains("would reformat"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "ENTITY e IS END;\n"
    );

    assert!(vfl(dir.path(), &["fmt"]).status.success());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "entity e is\nend;\n"
    );

    assert!(vfl(dir.path(), &["fmt", "--check"]).status.success());
}

#[test]
fn fmt_reports_syntax_errors_and_leaves_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bad.vhd");
    std::fs::write(&file, "entity e is port (a : in bit) end;\n").unwrap();
    let out = vfl(dir.path(), &["fmt", "bad.vhd"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("syntax error"));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "entity e is port (a : in bit) end;\n"
    );
}

#[test]
fn fmt_keeps_latin1_files_latin1() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("l.vhd");
    std::fs::write(&file, b"-- caf\xe9\nENTITY e IS END;\n").unwrap();
    assert!(vfl(dir.path(), &["fmt", "l.vhd"]).status.success());
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"-- caf\xe9\nentity e is\nend;\n"
    );
}

#[test]
fn fmt_lines_formats_only_those_lines() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.vhd");
    let text = "ENTITY e IS END;\n\nARCHITECTURE a OF e IS\nBEGIN\nEND;\n";
    std::fs::write(&file, text).unwrap();

    let check = vfl(dir.path(), &["fmt", "--check", "--lines", "3:4", "a.vhd"]);
    assert!(!check.status.success());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

    assert!(
        vfl(dir.path(), &["fmt", "--lines", "3:4", "a.vhd"])
            .status
            .success()
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "ENTITY e IS END;\n\narchitecture a of e is\nbegin\nEND;\n"
    );

    let bad = vfl(dir.path(), &["fmt", "--lines", "4:3", "a.vhd"]);
    assert!(!bad.status.success());
    let many = vfl(dir.path(), &["fmt", "--lines", "1", "."]);
    assert!(!many.status.success());
}

#[test]
fn fmt_formats_verilog_by_extension() {
    let dir = tempfile::tempdir().unwrap();
    let sv = dir.path().join("top.sv");
    std::fs::write(&sv, "module top;assign a=b;endmodule\n").unwrap();
    // A VHDL file of the same project, formatted in the same run.
    std::fs::write(dir.path().join("e.vhd"), "ENTITY e IS END;\n").unwrap();
    // Names only by default: left as it is, even when named.
    assert!(vfl(dir.path(), &["fmt", "top.sv"]).status.success());
    assert!(vfl(dir.path(), &["fmt"]).status.success());
    assert_eq!(
        std::fs::read_to_string(&sv).unwrap(),
        "module top;assign a=b;endmodule\n"
    );
    std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    assert!(vfl(dir.path(), &["fmt"]).status.success());
    assert_eq!(
        std::fs::read_to_string(&sv).unwrap(),
        "module top;\n    assign a = b;\nendmodule\n"
    );

    // Standard input, named so that it is read as SystemVerilog.
    let mut child = Command::new(env!("CARGO_BIN_EXE_vfl"))
        .args(["fmt", "-", "--stdin-filename", "x.sv"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"module m;wire  a;endmodule\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "module m;\n    wire a;\nendmodule\n"
    );
}

/// Standard input without a file name is VHDL: Verilog is told how to say so.
#[test]
fn fmt_stdin_says_how_to_format_verilog() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    let run = |input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vfl"))
            .args(["fmt", "-"])
            .current_dir(dir.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let out = run("module m(input a,output b);assign b=a;endmodule\n");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--stdin-filename top.sv"), "{stderr}");
    // Broken VHDL is still a syntax error.
    let out = run("entity e is\n");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("syntax error"), "{stderr}");
    assert!(!stderr.contains("--stdin-filename"), "{stderr}");
}

/// A relative path in a repository nested in the project (a clone, a
/// vendored IP with its `.git`) still gets the project's vfl.toml.
#[test]
fn a_relative_path_in_a_nested_repository_uses_the_config_above() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sub = root.join("ip");
    std::fs::create_dir_all(sub.join(".git")).unwrap();
    std::fs::create_dir_all(sub.join("rtl")).unwrap();
    std::fs::write(
        root.join("vfl.toml"),
        "[format]\nindent = 3\n[verilog]\nmode = \"full\"\n",
    )
    .unwrap();
    let sv = sub.join("rtl/m.sv");
    std::fs::write(&sv, "module m;assign a=b;endmodule\n").unwrap();
    std::fs::write(sub.join("rtl/bad.sv"), "module bad\n").unwrap();

    let out = vfl(&sub, &["check", "rtl"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("in 2 files"), "{stderr}");
    std::fs::remove_file(sub.join("rtl/bad.sv")).unwrap();
    for args in [&["check", "rtl"][..], &["check", "rtl/m.sv"], &["check"]] {
        let out = vfl(&sub, args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("1 files checked"), "{args:?}: {stderr}");
    }

    let out = vfl(&sub, &["fmt", "--check", "rtl"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("would reformat"));
    assert!(vfl(&sub, &["fmt", "rtl/m.sv"]).status.success());
    assert_eq!(
        std::fs::read_to_string(&sv).unwrap(),
        "module m;\n   assign a = b;\nendmodule\n"
    );
    let out = vfl(&sub, &["config", "show", "rtl"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("indent = 3"));
}

/// `vfl check` and `vfl fmt` read the include directories and macros of
/// the tool files, as loading the project does.
#[test]
fn check_reads_the_include_directories_of_tool_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("rtl")).unwrap();
    std::fs::create_dir_all(root.join("outside")).unwrap();
    std::fs::write(root.join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    // The header is not a source of the project: only the tool file says
    // where it is.
    std::fs::write(root.join("outside/defs.inc"), "`define WITH_BUG\n").unwrap();
    std::fs::write(
        root.join("rtl/m.v"),
        "`include \"defs.inc\"\nmodule m;\n`ifdef WITH_BUG\n  oops\n`endif\nendmodule\n",
    )
    .unwrap();
    let out = vfl(root, &["check", "rtl/m.v"]);
    assert!(out.status.success(), "{out:?}");
    std::fs::write(root.join("files.f"), "+incdir+outside\nrtl/m.v\n").unwrap();
    let out = vfl(root, &["check", "rtl/m.v"]);
    assert!(!out.status.success(), "{out:?}");
    let out = vfl(root, &["fmt", "--check", "rtl/m.v"]);
    assert!(!out.status.success(), "{out:?}");
    // A macro of the tool file.
    std::fs::write(root.join("files.f"), "+define+OTHER\nrtl/m.v\n").unwrap();
    let out = vfl(root, &["check", "rtl/m.v"]);
    assert!(out.status.success(), "{out:?}");
    // Not for a file it does not list.
    std::fs::write(root.join("files.f"), "+define+OTHER+WITH_BUG\nrtl/n.v\n").unwrap();
    let out = vfl(root, &["check", "rtl/m.v"]);
    assert!(out.status.success(), "{out:?}");
    std::fs::write(root.join("files.f"), "+define+OTHER+WITH_BUG\nrtl/m.v\n").unwrap();
    let out = vfl(root, &["check", "rtl/m.v"]);
    assert!(!out.status.success(), "{out:?}");
}
