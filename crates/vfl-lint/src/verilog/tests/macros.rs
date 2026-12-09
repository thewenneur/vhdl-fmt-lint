//! Macros, included files and what they switch off.

use super::{check, lint, messages};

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
        ["the names of `m` are not checked: `DECLS may declare names"],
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
