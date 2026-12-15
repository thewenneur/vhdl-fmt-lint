//! The rules of the file as a whole: file names, `` `default_nettype ``,
//! block labels, lines, and files that do not parse.

use super::{check, check_files, lint_with, messages};

#[test]
fn file_names_match_their_unit() {
    check_files(
        &[
            ("counter.sv", "module counter;\nendmodule\n"),
            // One of the units matches.
            (
                "pair.sv",
                "module helper;\nendmodule\nmodule pair;\nendmodule\n",
            ),
            (
                "pkg.sv",
                "package other_pkg; // expect: style/file-name\nendpackage\n",
            ),
            // Nested units do not count.
            (
                "outer.sv",
                "module outer;\n    module inner;\n    endmodule\nendmodule\n",
            ),
            // Nothing declared, nothing to match.
            ("defs.svh", "localparam int N = 4;\n"),
        ],
        &["style/file-name"],
    );
    let found = lint_with(
        &[("wrong.v", "module right;\nendmodule\n")],
        &["style/file-name"],
        "",
    );
    assert_eq!(
        found[0].0.message,
        "file name does not match the unit it declares; expected `right.v`"
    );
}

#[test]
fn default_nettype_none_before_each_module() {
    check(
        "module before_directive; // expect: verilog/default-nettype
endmodule
`default_nettype none
module after_directive;
endmodule
`resetall
module after_reset; // expect: verilog/default-nettype
endmodule
`default_nettype wire
module after_wire; // expect: verilog/default-nettype
endmodule
`default_nettype none
package p;
endpackage
",
        &["verilog/default-nettype"],
    );
}

#[test]
fn always_blocks_have_labels() {
    check(
        "module m (input logic clk, input logic d, output logic q, output logic y);
    always_ff @(posedge clk) begin : regs
        q <= d;
    end
    always_ff @(posedge clk) begin // expect: style/process-label
        q <= d;
    end
    always_comb y = d; // expect: style/process-label
    always @* begin : comb
        y = d;
    end
    // Only `always` blocks.
    initial begin
        q = 0;
    end
endmodule
",
        &["style/process-label"],
    );
    assert_eq!(
        messages(
            "module m;\n    always_latch begin\n    end\nendmodule\n",
            &["style/process-label"]
        ),
        ["`always_latch` block without a label"]
    );
}

#[test]
fn line_rules_apply_to_verilog() {
    let long = format!(
        "module m;\n    // {} // expect: style/line-length\nendmodule // expect: style/trailing-whitespace \n",
        "x".repeat(70)
    );
    check(&long, &["style/line-length", "style/trailing-whitespace"]);
    check(
        "module m;\n\tlogic a; // expect: style/tabs\nendmodule\n",
        &["style/tabs"],
    );
}

#[test]
fn block_comments_keep_their_trailing_blanks() {
    check(
        "module m;\n/* one  \n   two\t\n*/ // expect: style/trailing-whitespace \nendmodule\n",
        &["style/trailing-whitespace"],
    );
}

#[test]
fn rules_of_meaning_wait_for_the_file_to_parse() {
    let text = "module m (input logic a, output logic y);
    assign y = missing
    always_ff @(posedge a) begin
    end
endmodule
";
    let found = super::lint(
        text,
        &[
            "sema/unresolved-name",
            "style/process-label",
            "sema/unused-port",
        ],
    );
    let rules: Vec<&str> = found.iter().map(|(f, _)| f.rule.as_str()).collect();
    // Labels are still checked: they need no meaning.
    assert_eq!(rules, ["style/process-label"]);
}

/// An end label that names another block is reported by the parser, and
/// leaves the code its meaning.
#[test]
fn a_mismatched_end_label_does_not_stop_the_rules_of_meaning() {
    let text = "module m (input logic a, output logic y);
    always_comb begin : first
        y = missing;
    end : second
endmodule : m
";
    let found = super::lint(text, &["sema/unresolved-name", "sema/unused-port"]);
    let rules: Vec<&str> = found.iter().map(|(f, _)| f.rule.as_str()).collect();
    assert_eq!(rules, ["sema/unused-port", "sema/unresolved-name"]);
}

#[test]
fn one_unit_in_a_file() {
    check_files(
        &[
            (
                "pair.sv",
                "package pair_pkg;
endpackage
module pair; // expect: style/one-unit-per-file
    module inner;
    endmodule
endmodule
interface pair_if; // expect: style/one-unit-per-file
endinterface
",
            ),
            ("one.sv", "module one;\nendmodule\n"),
        ],
        &["style/one-unit-per-file"],
    );
    assert_eq!(
        messages(
            "module a;\nendmodule\nmodule b;\nendmodule\n",
            &["style/one-unit-per-file"]
        ),
        ["`b` is not the first unit of this file; give it its own file"]
    );
}

#[test]
fn file_headers_follow_the_pattern() {
    let lint = "[rules]\n\"style/file-header\" = { pattern = 'Copyright \\(c\\) 20[0-9]{2}' }";
    let rules = &["style/file-header"];
    let good = "// Copyright (c) 2024 Example\n`timescale 1ns / 1ps\nmodule m;\nendmodule\n";
    assert!(lint_with(&[("m.sv", good)], rules, lint).is_empty());
    // The comments before the code, not one in it.
    let bad = "// A module.\nmodule m;\n    // Copyright (c) 2024 Example\nendmodule\n";
    let found = lint_with(&[("m.sv", bad)], rules, lint);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].0.line, found[0].0.message.as_str()),
        (1, "the file header does not match the configured pattern")
    );
}

#[test]
fn prohibited_constructs() {
    let lint = "[rules]\n\"style/prohibited\" = { keywords = [\"casex\", \"wait\"], operators = [\"===\", \"<<<\"], attributes = [\"keep\"], pragmas = [\"full_case\"] }";
    let text = "module m (input logic [1:0] s, input logic a, output logic y, output logic z);
    (* mark_debug = \"true\", keep *) logic k;
    always_comb begin
        casex (s) // synopsys full_case
            2'b1x: y = a;
            default: y = 1'b0;
        endcase
        k = a === 1'b1;
    end
    // Not the words in a name or a comment: casex, wait.
    wire casex_wait = a;
    assign z = casex_wait == k;
endmodule
";
    let found = lint_with(&[("m.sv", text)], &["style/prohibited"], lint);
    let found: Vec<(usize, &str)> = found
        .iter()
        .map(|(f, _)| (f.line, f.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (2, "the attribute `keep` is prohibited in this project"),
            (4, "the keyword `casex` is prohibited in this project"),
            (4, "the pragma `full_case` is prohibited in this project"),
            (8, "the operator `===` is prohibited in this project"),
        ]
    );
    // Nothing is prohibited until the options list it.
    assert!(lint_with(&[("m.sv", text)], &["style/prohibited"], "").is_empty());
}

#[test]
fn block_comments_do_not_nest() {
    check(
        "module m;
    /* a comment
       /* with another in it */ // expect: style/nested-comment
    // A line comment may hold one: /* this */
    /* and one after the other */ /* is fine */
endmodule
",
        &["style/nested-comment"],
    );
}

#[test]
fn generate_blocks_have_labels() {
    let text = "module m #(parameter int N = 2) (input logic [1:0] a, output logic [1:0] y, output logic z);
    for (genvar i = 0; i < N; i++) begin // expect: style/missing-label
        assign y[i] = a[i];
    end
    for (genvar i = 0; i < N; i++) begin : g_named
        wire w = a[i];
    end
    if (N > 1) begin
        assign z = a[1];
    end else begin : g_one
        assign z = a[0];
    end
    // A block of statements is not one of a generate.
    always_comb begin
        for (int i = 0; i < 2; i++) begin
        end
    end
endmodule
";
    check(text, &["style/missing-label"]);
    let found = lint_with(
        &[("m.sv", text)],
        &["style/missing-label"],
        "[rules]\n\"style/missing-label\" = { statements = [\"if\"] }",
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].0.line, found[0].0.message.as_str()),
        (
            8,
            "the block of this `if` generate has no label: tools make up the name of its scope (`genblk1`)"
        )
    );
}

#[test]
fn statements_nested_too_deep() {
    let text = "module m (input logic [3:0] a, output logic y, output logic z);
    always_comb begin
        y = 1'b0;
        if (a[0]) begin
            if (a[1]) y = 1'b1;
            else if (a[2]) y = 1'b0;
            else if (a[3]) begin
                case (a)
                    4'd1: y = 1'b1;
                    default: y = 1'b0;
                endcase
            end
        end
    end
    function automatic logic f(input logic [3:0] x);
        for (int i = 0; i < 4; i++) begin
            if (x[i]) begin
                if (x[0]) return 1'b1;
            end
        end
        return 1'b0;
    endfunction
    assign z = f(a);
endmodule
";
    let lint = "[rules]\n\"style/nesting-depth\" = { max = 2 }";
    let found = lint_with(&[("m.sv", text)], &["style/nesting-depth"], lint);
    let found: Vec<(usize, &str)> = found
        .iter()
        .map(|(f, _)| (f.line, f.message.as_str()))
        .collect();
    // An `else if` is at the depth of its `if`; one finding for a block.
    assert_eq!(
        found,
        [
            (
                8,
                "statements nested 3 deep (more than 2): move the inner part to a function or flatten the conditions"
            ),
            (
                18,
                "statements nested 3 deep (more than 2): move the inner part to a function or flatten the conditions"
            ),
        ]
    );
    assert!(lint_with(&[("m.sv", text)], &["style/nesting-depth"], "").is_empty());
}

#[test]
fn declarations_of_several_names() {
    check(
        "module m (a, b, y);
    input a, b; // expect: style/multiple-declarations
    output y;
    wire c, d; // expect: style/multiple-declarations
    reg [7:0] e, f, g; // expect: style/multiple-declarations
    localparam X = 1, Y = 2; // expect: style/multiple-declarations
    genvar i, j; // expect: style/multiple-declarations
    wire h;
    reg k;
endmodule
",
        &["style/multiple-declarations"],
    );
    assert_eq!(
        messages(
            "module m;\n    logic a, b, c;\nendmodule\n",
            &["style/multiple-declarations"]
        ),
        ["3 objects in one declaration: declare one per line"]
    );
}

#[test]
fn declarations_that_hide_another() {
    check(
        "module m #(parameter int N = 2) (input logic clk, input logic [7:0] a, output logic [7:0] y);
    logic [7:0] cnt;
    integer i;
    function automatic logic [7:0] f(input logic [7:0] a); // expect: sema/hidden-declaration
        logic [7:0] y; // expect: sema/hidden-declaration
        logic [7:0] own;
        own = a;
        y = own;
        return y;
    endfunction
    always_ff @(posedge clk) cnt <= cnt + f(a);
    always_comb begin
        for (int i = 0; i < 8; i++) begin // expect: sema/hidden-declaration
            automatic logic cnt; // expect: sema/hidden-declaration
            cnt = a[i];
            y[i] = cnt;
        end
    end
    // Two loops next to each other hide nothing.
    for (genvar g = 0; g < N; g++) begin : g_a
        wire w = a[g];
    end
    for (genvar g = 0; g < N; g++) begin : g_b
        wire w = a[g];
    end
    initial i = 0;
endmodule
",
        &["sema/hidden-declaration"],
    );
    assert_eq!(
        messages(
            "module m (input logic a, output logic y);
    logic t;
    always_comb begin
        automatic logic t;
        t = a;
        y = t;
    end
endmodule
",
            &["sema/hidden-declaration"]
        ),
        ["`t` hides the variable `t` declared at line 2"]
    );
}

#[test]
fn ranges_follow_the_direction_of_the_project() {
    let text = "module m #(parameter int W = 8) (input logic [7:0] a, input logic [0:7] b, input logic [W-1:0] c, input logic [0:W-1] d, output logic y);
    logic [7:0] mem [0:3];
    logic [0:0] one;
    logic [1:0][0:3] packed_up;
endmodule
";
    let lines = |lint: &str| -> Vec<(usize, String)> {
        lint_with(&[("m.sv", text)], &["style/range-direction"], lint)
            .into_iter()
            .map(|(f, _)| (f.line, f.message))
            .collect()
    };
    // The unpacked dimension of a memory is not a vector.
    assert_eq!(
        lines(""),
        [
            (
                1,
                "`[0:7]` counts up: vectors in this project count down (`[7:0]`)".to_owned()
            ),
            (
                1,
                "`[0:W-1]` counts up: vectors in this project count down (`[7:0]`)".to_owned()
            ),
            (
                4,
                "`[0:3]` counts up: vectors in this project count down (`[7:0]`)".to_owned()
            ),
        ]
    );
    let up = lines("[rules]\n\"style/range-direction\" = { direction = \"to\" }");
    let up: Vec<usize> = up.iter().map(|(line, _)| *line).collect();
    assert_eq!(up, [1, 1, 2, 4]);
}

#[test]
fn magic_numbers_in_statements() {
    let text = "module sub #(parameter int W = 1) (input logic [W-1:0] a);
endmodule
module m #(parameter int N = 12) (input logic clk, input logic [7:0] a, output logic [7:0] y);
    localparam int LIMIT = 37;
    logic [7:0] cnt = 8'd99;
    always_ff @(posedge clk) begin
        cnt <= cnt + 8'd7;
        if (cnt == LIMIT) cnt <= 8'h00;
        if (cnt == 42) cnt <= #3 8'd1;
    end
    assign y = cnt ^ a ^ 8'hxx ^ '1;
    sub #(.W(16)) u_sub (.a(16'd5));
endmodule
";
    let found = |lint: &str| -> Vec<(usize, String)> {
        lint_with(&[("m.sv", text)], &["style/magic-number"], lint)
            .into_iter()
            .map(|(f, _)| (f.line, f.message))
            .collect()
    };
    assert_eq!(
        found(""),
        [
            (
                7,
                "magic number `8'd7`; give it a name with a `localparam`".to_owned()
            ),
            (
                9,
                "magic number `42`; give it a name with a `localparam`".to_owned()
            ),
            (
                12,
                "magic number `16'd5`; give it a name with a `localparam`".to_owned()
            ),
        ]
    );
    let allowed = found("[rules]\n\"style/magic-number\" = { allow = [0, 1, 5, 7] }");
    let allowed: Vec<usize> = allowed.iter().map(|(line, _)| *line).collect();
    assert_eq!(allowed, [9]);
}

#[test]
fn case_statements_have_a_default() {
    let text = "module m (input logic clk, input logic [1:0] s, input logic a, output logic y, output logic z, output logic q);
    always_comb begin
        y = 1'b0;
        case (s) // expect: verilog/case-default
            2'd0: y = a;
        endcase
        case (s) // expect: style/case-others
            2'd0: z = a;
            2'd1: z = ~a;
            2'd2: z = 1'b0;
            2'd3: z = 1'b1;
        endcase
    end
    always_ff @(posedge clk) begin
        unique case (s) // expect: style/case-others
            2'd0: q <= a;
            2'd1: q <= ~a;
        endcase
        case (s)
            2'd0: q <= a;
            default: q <= 1'b0;
        endcase
    end
endmodule
";
    // What `verilog/case-default` reports is not reported twice.
    check(text, &["style/case-others", "verilog/case-default"]);
    let found = super::lint(text, &["style/case-others"]);
    let lines: Vec<usize> = found.iter().map(|(f, _)| f.line).collect();
    assert_eq!(lines, [4, 7, 15]);
    assert_eq!(found[0].0.message, "`case` without a `default`");
    // A `unique` case reports the values no item takes: no `default` is
    // added to it.
    assert!(found[2].1.fix.is_none());
    let fix = found[1].1.fix.as_ref().unwrap();
    assert!(fix.safe);
    assert_eq!(
        crate::apply_fixes(text, [fix]).0,
        text.replace(
            "            2'd3: z = 1'b1;\n",
            "            2'd3: z = 1'b1;\n            default: ;\n"
        )
    );
}

#[test]
fn always_comb_instead_of_a_list_of_signals() {
    let text = "module m (input logic clk, input logic a, input logic b, output logic x, output logic y, output logic z, output logic q);
    always @(a or b) x = a & b;
    always @* y = a | b;
    always @(*) begin
        z = a ^ b;
    end
    always_comb z = a;
    always @(posedge clk) q <= a;
endmodule
";
    let rule = "style/process-all";
    let found = lint_with(&[("m.sv", text)], &[rule], "");
    let found: Vec<(usize, &str)> = found
        .iter()
        .map(|(f, _)| (f.line, f.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                2,
                "this combinational `always` block lists its signals: `always_comb` cannot leave one out"
            ),
            (
                3,
                "`always @*` in SystemVerilog: `always_comb` also runs once at time zero, and tools check that it makes no latch and that nothing else drives what it assigns"
            ),
            (
                4,
                "`always @*` in SystemVerilog: `always_comb` also runs once at time zero, and tools check that it makes no latch and that nothing else drives what it assigns"
            ),
        ]
    );
    let fixes: Vec<crate::Fix> = lint_with(&[("m.sv", text)], &[rule], "")
        .into_iter()
        .filter_map(|(_, f)| f.fix)
        .collect();
    assert!(fixes.iter().all(|f| !f.safe));
    let fixed = crate::apply_fixes(text, fixes.iter()).0;
    assert!(fixed.contains(
        "    always_comb x = a & b;\n    always_comb y = a | b;\n    always_comb begin\n"
    ));
    // Verilog has no `always_comb`: `@*` is what it has.
    let found = lint_with(&[("m.v", text)], &[rule], "");
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].0.message,
        "this combinational `always` block lists its signals: `always @*` cannot leave one out"
    );
    let fix = found[0].1.fix.as_ref().unwrap();
    assert!(
        crate::apply_fixes(text, [fix])
            .0
            .contains("    always @* x = a & b;\n")
    );
}

#[test]
fn blocks_that_wait_or_make_a_latch_are_not_always_comb() {
    let text = "module m (input logic clk, input logic en, input logic d, input logic [7:0] leds, output logic o, output logic q, output logic r, output logic x);
    always @(d) begin
        o <= #1ns d;
    end
    always @(leds) begin
        #1 $display(\"%b\", leds);
    end
    always @(leds) #0 begin
        $display(\"%b\", leds);
    end
    always @(d) begin
        @(posedge clk);
        r = d;
    end
    always @(d) begin
        wait (en);
        r = d;
    end
    always @(en or d) begin
        if (en) q = d;
    end
    always @* begin
        if (en) q = d;
    end
    always @(en or d) x = en & d; // expect: style/process-all
endmodule
";
    check(text, &["style/process-all"]);
    // In Verilog `@*` is as good for a latch as the list is.
    let found = lint_with(&[("m.v", text)], &["style/process-all"], "");
    let lines: Vec<usize> = found.iter().map(|(f, _)| f.line).collect();
    assert_eq!(lines, [19, 25]);
}
