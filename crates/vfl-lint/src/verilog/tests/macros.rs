//! Macros, included files and what they switch off.

use super::{check, lint, lint_with, messages};

const RULES: &[&str] = &[
    "sema/unresolved-name",
    "verilog/missing-include",
    "verilog/undefined-macro",
    "verilog/unchecked-names",
    "verilog/blocking-in-clocked",
];

#[test]
fn code_a_macro_makes_is_checked_where_the_macro_is_used() {
    check(
        "`default_nettype none
`define W 8
`define FF(q, d) always_ff @(posedge clk) q <= d;
`define BAD(q, d) always_ff @(posedge clk) q = d;
module m (input logic clk, input logic [`W-1:0] a, output logic [`W-1:0] y);
    logic [`W-1:0] r;
    `FF(r, a)
    `FF(y, missing) // expect: sema/unresolved-name
    `BAD(r, a) // expect: verilog/blocking-in-clocked
    initial void'(randomize(r));
endmodule
",
        RULES,
    );
}

#[test]
fn a_finding_in_a_macro_has_no_fix() {
    let text = "`define BAD(q, d) always_ff @(posedge clk) q = d;
module m (input logic clk, input logic a, output logic y);
    `BAD(y, a)
endmodule
";
    let found = lint(text, &["verilog/blocking-in-clocked"]);
    assert_eq!(found.len(), 1);
    assert!(found[0].1.fix.is_none());
}

#[test]
fn a_macro_nothing_defines() {
    // In an expression it hides one name; where a declaration goes it may
    // declare any name, so the names of the module are not checked.
    check(
        "`default_nettype none
module m (input logic a, output logic y);
    assign y = a & `MASK; // expect: verilog/undefined-macro
    assign y = other; // expect: sema/unresolved-name
endmodule
module n (input logic a, output logic y);
    `DECLARATIONS // expect: verilog/undefined-macro, verilog/unchecked-names
    assign y = a & other;
endmodule
",
        RULES,
    );
    assert_eq!(
        messages("module m; `DECLS endmodule\n", &["verilog/unchecked-names"]),
        [
            "the names of `m` are not checked: the macro `DECLS` is not defined, and it may \
             declare names"
        ],
    );
}

#[test]
fn a_file_included_and_not_found() {
    check(
        "`default_nettype none
`include \"missing.svh\" // expect: verilog/missing-include, verilog/unchecked-names
module m (input logic a, output logic y);
    assign y = a & FROM_THE_FILE;
endmodule
",
        RULES,
    );
}

#[test]
fn a_macro_nothing_defines_in_a_macro() {
    assert_eq!(
        messages(
            "`define A (1 + `TYPO)\nmodule m; localparam int P = `A + `A; endmodule\n",
            &["verilog/undefined-macro"]
        ),
        [
            "the macro `TYPO`, used in the expansion of `A`, is not defined: no `` `define `` \
             before it in the file or in a file it includes, and none in `defines` or \
             `define_files` of `[verilog]`"
        ],
    );
}

#[test]
fn a_macro_another_file_defines() {
    // The macros of a file that another includes may come from that
    // file; a file that is not included says which file has the macro.
    let files = [
        ("top.sv", "`include \"body.svh\"\nmodule top; endmodule\n"),
        ("body.svh", "localparam int A = `FROM_TOP;\n"),
        ("defs.vh", "`define WIDTH 8\n"),
        (
            "legacy.v",
            "module legacy (input [`WIDTH-1:0] a);\nendmodule\n",
        ),
        // A file that defines the macro after its use is not the one to
        // include: the next file that defines it is.
        (
            "early.v",
            "module early (input [`LATE-1:0] a);\nendmodule\n`define LATE 4\n",
        ),
        ("late.vh", "`define LATE 2\n"),
    ];
    let found = lint_with(&files, &["verilog/undefined-macro"], "");
    let mut found: Vec<_> = (found.iter())
        .map(|(f, _)| (f.file.as_str(), f.message.as_str()))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            (
                "early.v",
                "the macro `LATE` is not defined: `late.vh` defines it: include that file, or \
                 list it in `define_files` of `[verilog]`"
            ),
            (
                "legacy.v",
                "the macro `WIDTH` is not defined: `defs.vh` defines it: include that file, or \
                 list it in `define_files` of `[verilog]`"
            )
        ],
    );
}
