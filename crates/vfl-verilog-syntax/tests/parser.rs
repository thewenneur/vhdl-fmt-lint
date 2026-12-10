//! Snapshot tests for the parser, plus robustness checks.
//!
//! - `data/ok/*` must parse without errors (`.v` files as Verilog-2005,
//!   `.sv` files as SystemVerilog-2017).
//! - `data/err/*` are broken on purpose; their trees and errors are snapshotted.
//!
//! Every file must round-trip, and so must every prefix of it.

use std::path::Path;

use vfl_verilog_syntax::{Parse, Standard, default_standard_for_extension, parse};

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn render(parse: &Parse) -> String {
    let mut out = parse.debug_tree();
    if !parse.errors().is_empty() {
        out.push_str("\nerrors:\n");
        for error in parse.errors() {
            out.push_str(&format!("  {error}\n"));
        }
    }
    out
}

fn standard_for(path: &Path) -> Standard {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(default_standard_for_extension)
        .unwrap()
}

fn check_round_trip(text: &str, std: Standard) -> Parse {
    let parsed = parse(text, std);
    assert_eq!(
        parsed.syntax().to_string(),
        text,
        "tree must reproduce the input"
    );
    parsed
}

#[test]
fn valid_files() {
    insta::glob!("data/ok/*", |path| {
        let text = read(path);
        let parsed = check_round_trip(&text, standard_for(path));
        assert!(
            parsed.errors().is_empty(),
            "{}: unexpected errors:\n{}",
            path.display(),
            render(&parsed)
        );
        insta::assert_snapshot!(render(&parsed));
    });
}

#[test]
fn invalid_files() {
    insta::glob!("data/err/*", |path| {
        let text = read(path);
        let parsed = check_round_trip(&text, standard_for(path));
        assert!(
            !parsed.errors().is_empty(),
            "{}: expected errors",
            path.display()
        );
        insta::assert_snapshot!(render(&parsed));
    });
}

#[test]
fn every_prefix_round_trips() {
    for dir in ["tests/data/ok", "tests/data/err"] {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let text = read(&path);
            let std = standard_for(&path);
            for (end, _) in text.char_indices() {
                check_round_trip(&text[..end], std);
            }
        }
    }
}

#[test]
fn verilog_2005_does_not_reserve_systemverilog_keywords() {
    let text = "module m; wire logic; reg bit; endmodule\n";
    assert!(parse(text, Standard::Verilog2005).errors().is_empty());
    assert!(!parse(text, Standard::Sv2017).errors().is_empty());
}

/// `else if` and `? :` nest one level a branch in the tree, but a long
/// chain of them (an address decoder, a priority mux) is not nesting.
#[test]
fn long_chains_are_not_too_deep() {
    let n = 600;
    let statements: String = (1..n)
        .map(|i| format!("    else if (a == {i}) b = {i};\n"))
        .collect();
    let conditions: String = (1..n).map(|i| format!("(a == {i}) ? {i} : ")).collect();
    let items: String = (1..n)
        .map(|i| format!("  else if (P == {i}) assign d = {i};\n"))
        .collect();
    let text = format!(
        "module m;\n  always_comb begin\n    if (a == 0) b = 0;\n{statements}    else b = 1;\n  \
         end\n  assign c = {conditions}0;\n  if (P == 0) assign d = 0;\n{items}  else assign d = \
         1;\nendmodule\n"
    );
    let parsed = check_round_trip(&text, Standard::Sv2017);
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    // The tree is the one a short chain has: each `else` holds the next `if`.
    let short = "module m; initial if (a) x = 1; else if (b) x = 2; else x = 3;\n\
                 assign c = a ? 1 : b ? 2 : 3; endmodule\n";
    let tree = check_round_trip(short, Standard::Sv2017).debug_tree();
    let line = |kind: &str| {
        tree.lines()
            .filter(|l| l.contains(kind))
            .collect::<Vec<_>>()
    };
    let indent = |l: &str| l.len() - l.trim_start().len();
    let ifs = line("IF_STMT");
    assert_eq!(ifs.len(), 2, "{tree}");
    assert!(indent(ifs[1]) > indent(line("ELSE_CLAUSE")[0]), "{tree}");
    let conditionals = line("CONDITIONAL_EXPR");
    assert_eq!(conditionals.len(), 2, "{tree}");
    assert!(indent(conditionals[1]) > indent(conditionals[0]), "{tree}");
}

/// Chains in the last branch of chains: the branches that are not nesting
/// are counted together, so that the tree stays shallow enough to walk.
#[test]
fn chains_in_chains_are_bounded() {
    let nest = |levels: usize| {
        let chain: String = (1..30)
            .map(|i| format!("else if (a == {i}) x = {i};\n"))
            .collect();
        let open = format!("if (a == 0) x = 0;\n{chain}else begin\n").repeat(levels);
        format!(
            "module m;\ninitial begin\n{open}{}end\nendmodule\n",
            "end\n".repeat(levels)
        )
    };
    let parsed = check_round_trip(&nest(30), Standard::Sv2017);
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    let parsed = check_round_trip(&nest(60), Standard::Sv2017);
    let too_deep = |e: &vfl_verilog_syntax::SyntaxError| e.message == "nesting too deep";
    assert!(parsed.errors().iter().any(too_deep));
}

/// `for (int i = 0, j = 7; ...)` declares two variables of one type.
#[test]
fn for_declares_several_variables() {
    let text = "module m; initial for (int i = 0, j = 7, byte k = 1; i < 8; i++, j--) x = j; \
                endmodule\n";
    let parsed = check_round_trip(text, Standard::Sv2017);
    assert!(parsed.errors().is_empty(), "{:?}", parsed.errors());
    let tree = parsed.debug_tree();
    let count = |kind: &str| tree.lines().filter(|l| l.contains(kind)).count();
    assert_eq!(count("LOCAL_DECL"), 2, "{tree}");
    assert_eq!(count("DECLARATOR"), 3, "{tree}");
}
