//! Widths of assignments.

use super::{check, messages};

const RULES: &[&str] = &["sema/width-mismatch"];

#[test]
fn truncation_and_extension() {
    check(
        "module m (input logic [7:0] a, input logic [3:0] n, input logic [15:0] w, input logic f, output logic [7:0] y, output logic [7:0] z, output logic [7:0] v, output logic [7:0] u);
    assign y = w; // expect: sema/width-mismatch
    assign z = n; // expect: sema/width-mismatch
    assign v = a;
    // A one-bit flag extended with zeros.
    assign u = f;
    always_comb begin
        y = {n, n};
        z = {n, n, n}; // expect: sema/width-mismatch
        v = {2{n}};
        u = a[3:0]; // expect: sema/width-mismatch
    end
endmodule
",
        RULES,
    );
}

#[test]
fn arithmetic_may_grow_or_be_cut() {
    check(
        "module m (input logic [7:0] a, input logic [7:0] b, input logic [3:0] n, output logic [8:0] sum, output logic [7:0] y, output logic [7:0] z, output logic [7:0] s, output logic [15:0] e);
    assign sum = a + b;
    assign y = a * b;
    assign z = n << 2;
    assign s = $signed(n);
    assign e = -a;
    // Bitwise operators do not grow: `&` of 4 bits is 4 bits.
    assign y = n & n; // expect: sema/width-mismatch
endmodule
",
        RULES,
    );
}

#[test]
fn comparisons_and_reductions_are_one_bit() {
    check(
        "module m (input logic [7:0] a, input logic [7:0] b, output logic f, output logic [1:0] g);
    assign f = a == b;
    assign f = &a;
    assign f = a < b && b != 0;
    assign g = a > b; // a flag made wider
    assign f = a; // expect: sema/width-mismatch
endmodule
",
        RULES,
    );
}

#[test]
fn constants_are_reported_only_when_they_do_not_fit() {
    check(
        "module m (output logic [3:0] y, output logic [3:0] z, output logic [3:0] v, output logic [3:0] u, output logic [63:0] l);
    assign y = 8'd15;
    assign z = 8'd16; // expect: sema/width-mismatch
    assign v = 0;
    assign u = '1;
    assign l = 64'hffff_ffff_ffff_ffff;
endmodule
",
        RULES,
    );
}

#[test]
fn widths_of_parameters() {
    check(
        "module m #(parameter int W = 8, localparam int H = W / 2) (input logic [W-1:0] a, input logic [W:0] b, input logic [2*W-1:0] d, output logic [W-1:0] y, output logic [W-1:0] z, output logic [H-1:0] h);
    assign y = a;
    assign y = b; // expect: sema/width-mismatch
    assign z = d[W-1:0];
    assign z = {a[W-2:0], 1'b0};
    // Not linear: unknown.
    assign h = a;
endmodule
",
        RULES,
    );
}

#[test]
fn localparams_are_replaced_by_their_values() {
    check(
        "module m (input logic [7:0] a, output logic [3:0] y, output logic [7:0] z);
    localparam int N = 4;
    localparam int M = N * 2;
    logic [N-1:0] q;
    logic [M-1:0] r;
    assign y = q;
    assign z = r;
    assign y = r; // expect: sema/width-mismatch
    assign q = a[N-1:0];
endmodule
",
        RULES,
    );
}

#[test]
fn clog2_of_a_constant_and_of_a_parameter() {
    check(
        "module m #(parameter int DEPTH = 16) (input logic [3:0] a, input logic [4:0] b, output logic [$clog2(16)-1:0] y, output logic [$clog2(DEPTH)-1:0] z);
    assign y = a;
    assign y = b; // expect: sema/width-mismatch
    // The same expression, whatever DEPTH is.
    logic [$clog2(DEPTH)-1:0] p;
    assign z = p;
endmodule
",
        RULES,
    );
}

#[test]
fn types_and_part_selects() {
    check(
        "module m (input logic [31:0] a, input byte b, input int i, output logic [7:0] y, output logic [15:0] z, output logic [7:0] v);
    typedef logic [3:0] nibble_t;
    typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;
    nibble_t n;
    pair_t p;
    assign y = b;
    assign z = b; // expect: sema/width-mismatch
    assign y = a[15:8];
    assign y = a[8 +: 8];
    assign y = a[15 -: 4]; // expect: sema/width-mismatch
    assign y = n; // expect: sema/width-mismatch
    assign v = p;
    // An integer loop index or counter fits.
    assign y = i;
endmodule
",
        RULES,
    );
}

#[test]
fn shift_registers_and_macros_are_not_reported() {
    check(
        "module m (input logic clk, input logic d, input logic [7:0] a, output logic [3:0] q, output logic [7:0] y);
    always_ff @(posedge clk) q <= {q, d};
    always_ff @(posedge clk) q[3:1] <= q;
    assign y = `WIDE_VALUE;
    assign y = 4'(a); // expect: sema/width-mismatch
endmodule
",
        RULES,
    );
}

#[test]
fn memories_have_the_width_of_their_elements() {
    check(
        "module m (input logic [1:0] i, output logic [7:0] y, output logic [3:0] z);
    logic [7:0] mem [0:3];
    assign y = mem[i];
    assign z = mem[i]; // expect: sema/width-mismatch
endmodule
",
        RULES,
    );
}

#[test]
fn width_messages() {
    let text = "module m #(parameter int W = 8) (input logic [W:0] a, input logic [3:0] n, output logic [W-1:0] y, output logic z);
    assign y = a;
    assign z = n;
endmodule
";
    assert_eq!(
        messages(text, RULES),
        [
            "`y` has W bits but the value has W+1",
            "`z` has 1 bit but the value has 4"
        ]
    );
}

#[test]
fn comparisons_of_two_widths() {
    check(
        "module m #(parameter int W = 8) (input logic [7:0] a, input logic [3:0] b, input logic [W-1:0] p, input logic [W:0] q, input logic f, output logic [5:0] y);
    assign y[0] = a == b; // expect: sema/comparison-width
    assign y[1] = p != q; // expect: sema/comparison-width
    assign y[2] = a < {b, b};
    // A constant that fits is extended; one that does not never matches.
    assign y[3] = a == 4'd3 || a == 0 || b == 8'd3;
    assign y[4] = a == 9'd300; // expect: sema/comparison-width
    // Arithmetic may be meant to grow.
    assign y[5] = (a + 8'd1) > {1'b0, a} || a[3:0] === b || a > W;
    wire g = a == f; // expect: sema/comparison-width
endmodule
",
        &["sema/comparison-width"],
    );
    assert_eq!(
        messages(
            "module m (input logic [7:0] a, input logic [3:0] b, output logic y);\n    assign y = a >= b;\nendmodule\n",
            &["sema/comparison-width"]
        ),
        ["`>=` compares 8 bits with 4 bits: `b` is extended to the wider side"]
    );
}

#[test]
fn indexes_outside_the_declared_range() {
    check(
        "module m #(parameter int W = 8) (input logic [7:0] a, input logic [0:7] up, input logic [W-1:0] p, input logic [2:0] i, output logic [15:0] y);
    localparam int TOP = 7;
    logic [7:0] mem [0:3];
    logic [3:0] ram [4];
    logic [3:0][7:0] words;
    typedef logic [7:0] byte_t;
    byte_t named;
    assign y[0] = a[7] ^ a[TOP] ^ a[i];
    assign y[1] = a[8]; // expect: sema/index-range
    assign y[2] = a[TOP + 2]; // expect: sema/index-range
    assign y[3] = p[W - 1] ^ p[0];
    assign y[4] = p[W]; // expect: sema/index-range
    assign y[5] = ^a[7:4] ^ ^a[8:1]; // expect: sema/index-range
    assign y[6] = ^a[0:3]; // expect: sema/index-range
    assign y[7] = ^up[0:3] ^ up[7];
    assign y[8] = ^a[4 +: 4] ^ ^a[7 -: 8];
    assign y[9] = ^a[6 +: 4]; // expect: sema/index-range
    // The memory, then the bits of its elements.
    assign y[10] = mem[3][7] ^ ram[3][0];
    assign y[11] = mem[5][6]; // expect: sema/index-range
    assign y[12] = mem[0][8] ^ ram[4][0]; // expect: sema/index-range, sema/index-range
    assign y[13] = words[3][7] ^ words[4][0]; // expect: sema/index-range
    // A type the module names is not looked into.
    assign y[14] = named[9];
    // An `if` generate may leave the select out.
    if (W > 8) begin : g_wide
        assign y[15] = a[9];
    end else begin : g_narrow
        assign y[15] = a[0];
    end
    wire over = y[16]; // expect: sema/index-range
endmodule
",
        &["sema/index-range"],
    );
    assert_eq!(
        messages(
            "module m (input logic [7:0] a, output logic [2:0] y);
    assign y[0] = a[9];
    assign y[1] = ^a[9:8];
    assign y[2] = ^a[0:3];
endmodule
",
            &["sema/index-range"]
        ),
        [
            "index 9 is outside the range of `a` (`[7:0]`)",
            "the part select `[9:8]` is outside the range of `a` (`[7:0]`)",
            "the part select `[0:3]` goes the other way than `a` is declared (`[7:0]`)"
        ]
    );
}

#[test]
fn literals_too_big_for_their_size() {
    check(
        "module m (output logic [7:0] y, output logic [3:0] z);
    wire [3:0] lit = 4'hFF; // expect: sema/value-range
    assign y = 8'd256; // expect: sema/value-range
    assign z = 4'b1_0000; // expect: sema/value-range
    wire [2:0] o = 3'o17; // expect: sema/value-range
    wire [7:0] ok = 8'hFF ^ 8'd255 ^ 8'b0000_1111 ^ 8'h0FF ^ 8'sd127 ^ 8'hx ^ 8'bz;
    wire [3:0] wild = 4'b1???? ^ 4'hzz; // expect: sema/value-range, sema/value-range
    wire [31:0] wide = 'hFFFF_FFFF ^ 32'd4294967295 ^ 0;
endmodule
",
        &["sema/value-range"],
    );
    assert_eq!(
        messages(
            "module m (output logic [3:0] y);\n    assign y = 4'hFF;\nendmodule\n",
            &["sema/value-range"]
        ),
        ["`4'hFF` needs 8 bits but its size is 4: the bits above are dropped"]
    );
}

#[test]
fn conditions_that_are_constant() {
    let text = "`define DEBUG 0
module m #(parameter bit P = 0) (input logic [7:0] u, input logic signed [7:0] s, input logic a, output logic [7:0] y);
    localparam bit TRACE = 0;
    integer i;
    int unsigned n;
    logic signed [7:0] mem [4];
    typedef logic signed [7:0] word_t;
    word_t w;
    always_comb begin
        y = 8'd0;
        if (1'b0) y = u; // expect: sema/constant-condition
        if (!(1)) y = u; // expect: sema/constant-condition
        if (u >= 0) y = u; // expect: sema/constant-condition
        if (0 > u[3:0]) y = u; // expect: sema/constant-condition
        if (n < 0) y = u; // expect: sema/constant-condition
        // A signed value may be negative, and a macro, a parameter or a
        // `localparam` is a switch.
        if (s >= 0 || i < 0 || mem[0] < 0 || w < 0) y = u;
        if (`DEBUG) y = u;
        if (P) y = u;
        if (TRACE) y = u;
        if (u > 0 || u <= 0) y = u;
        for (i = 7; i >= 0; i = i - 1) y[i] = u[i];
    end
    wire t = 1 ? a : u[0]; // expect: sema/constant-condition
    if (1) begin : g_always
        wire x = a;
    end
endmodule
";
    check(text, &["sema/constant-condition"]);
    let marked = text.replace(
        "if (TRACE) y = u;",
        "if (TRACE) y = u; // expect: sema/constant-condition",
    );
    let found = super::lint_with(
        &[("test.sv", &marked)],
        &["sema/constant-condition"],
        "[rules]\n\"sema/constant-condition\" = { constants = true }",
    );
    let lines: Vec<usize> = found.iter().map(|(f, _)| f.line).collect();
    assert_eq!(lines, [11, 12, 13, 14, 15, 21, 25]);
    assert_eq!(
        found[0].0.message,
        "this condition is always false: its branch never runs"
    );
    assert_eq!(
        found[2].0.message,
        "`u >= 0` is always true: `u` is unsigned"
    );
}
