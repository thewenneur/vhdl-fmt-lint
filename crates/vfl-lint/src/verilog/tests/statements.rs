//! `case` items, comparisons with `x`, `defparam`, delays, initial values,
//! loops and stray `;`.

use super::{check, check_files, fixed, lint_with, messages};

#[test]
fn case_items_written_twice() {
    check(
        "module m (input logic [1:0] sel, input logic [3:0] op, output logic [7:0] y, output logic z);
    localparam logic [1:0] IDLE = 2'd0;
    localparam logic [1:0] BUSY = 2'd1;
    always_comb begin
        case (sel)
            2'b00: y = 8'd1;
            2'd0: y = 8'd2; // expect: sema/duplicate-choice
            2'b01, 2'b10: y = 8'd3;
            2'b10: y = 8'd4; // expect: sema/duplicate-choice
            default: y = 8'd0;
        endcase
        case (sel)
            IDLE: z = 1'b0;
            BUSY: z = 1'b1;
            IDLE: z = 1'b1; // expect: sema/duplicate-choice
            default: z = 1'b0;
        endcase
        casez (op)
            4'b1???: z = 1'b1;
            4'b1???: z = 1'b0; // expect: sema/duplicate-choice
            default: z = 1'b0;
        endcase
        // Ranges are not compared.
        case (op) inside
            [4'd0:4'd3]: z = 1'b0;
            4'd2: z = 1'b1;
            default: z = 1'b0;
        endcase
    end
endmodule
",
        &["sema/duplicate-choice"],
    );
}

#[test]
fn case_patterns_that_are_never_taken_or_overlap() {
    check(
        "module m (input logic [3:0] op, input logic [7:0] w, output logic z, output logic [1:0] g);
    always_comb begin
        // A priority encoder: each pattern leaves values to the next.
        casez (op)
            4'b???1: g = 2'd0;
            4'b??1?: g = 2'd1;
            4'b?1??: g = 2'd2;
            4'b1???: g = 2'd3;
            default: g = 2'd0;
        endcase
        // A pattern that one before it covers.
        casez (op)
            4'b1???: z = 1'b1;
            4'b10??: z = 1'b0; // expect: sema/duplicate-choice
            4'hc: z = 1'b0; // expect: sema/duplicate-choice
            4'b0zz1: z = 1'b1;
            4'd3: z = 1'b0; // expect: sema/duplicate-choice
            4'd2: z = 1'b0;
            default: z = 1'b0;
        endcase
        // A pattern that those before it cover together.
        casez (op)
            4'b0???: z = 1'b1;
            4'b10??: z = 1'b0;
            4'b11??: z = 1'b0;
            4'b?1?1: z = 1'b1; // expect: sema/duplicate-choice
            4'b????: z = 1'b1; // expect: sema/duplicate-choice
        endcase
        // `x` is a wildcard in a `casex` and in a set, not in a `casez`.
        casex (op)
            4'b1xxx: z = 1'b1;
            4'b1x0z: z = 1'b0; // expect: sema/duplicate-choice
            default: z = 1'b0;
        endcase
        casez (op)
            4'b1xxx: z = 1'b1;
            4'b1x0?: z = 1'b0;
            default: z = 1'b0;
        endcase
        case (op) inside
            4'b1???: z = 1'b1;
            4'b1x1x: z = 1'b0; // expect: sema/duplicate-choice
            4'd9: z = 1'b0; // expect: sema/duplicate-choice
            4'd1, 4'd1: z = 1'b0; // expect: sema/duplicate-choice
            default: z = 1'b0;
        endcase
        // Other sizes and names are not compared; a short literal is
        // extended.
        casez (w)
            8'b1: z = 1'b1;
            8'b0000_0001: z = 1'b0; // expect: sema/duplicate-choice
            8'b?1: z = 1'b1;
            8'b1111_1111: z = 1'b0; // expect: sema/duplicate-choice
            4'b1???: z = 1'b0;
            default: z = 1'b0;
        endcase
        // The items of a `unique` case may not share a value.
        unique casez (op)
            4'b1??0: z = 1'b1;
            4'b?1?0: z = 1'b0; // expect: sema/duplicate-choice
            4'b0001: z = 1'b0;
            default: z = 1'b0;
        endcase
        priority casez (op)
            4'b1??0: z = 1'b1;
            4'b?1?0: z = 1'b0;
            default: z = 1'b0;
        endcase
    end
endmodule
",
        &["sema/duplicate-choice"],
    );
    assert_eq!(
        messages(
            "module m (input logic [3:0] op, output logic z);
    always_comb begin
        casez (op)
            4'b1???: z = 1'b1;
            4'b0???: z = 1'b1;
            4'b10??: z = 1'b0;
            4'b?11?: z = 1'b0;
            default: z = 1'b0;
        endcase
        unique case (op) inside
            4'b1??0: z = 1'b1;
            4'b?1?0: z = 1'b0;
            default: z = 1'b0;
        endcase
    end
endmodule
",
            &["sema/duplicate-choice"]
        ),
        [
            "`4'b10??` is never taken: `4'b1???` at line 4 matches every value it does",
            "`4'b?11?` is never taken: the items before it match every value it does",
            "`4'b?1?0` and `4'b1??0` at line 11 both match `4'hc`: no two items of a `unique` case may match one value"
        ]
    );
    assert_eq!(
        messages(
            "module m (input logic s, output logic y);
    always_comb
        case (s)
            1'b0: y = 1'b1;
            1'b0: y = 1'b0;
            default: y = 1'b0;
        endcase
endmodule
",
            &["sema/duplicate-choice"]
        ),
        [
            "`1'b0` is already an item of this `case`, at line 4: the first one is taken and this one never is"
        ]
    );
}

#[test]
fn casex_and_unknown_digits() {
    check(
        "module m (input logic [1:0] sel, input logic [7:0] a, output logic [7:0] y, output logic f);
    always_comb begin
        casex (sel) // expect: verilog/casex
            2'b1x: y = a;
            default: y = 8'h03;
        endcase
        case (sel)
            2'b1x: y = a; // expect: sema/dont-care-compare
            2'b0?: y = a; // expect: sema/dont-care-compare
            default: y = 8'h00;
        endcase
        casez (sel)
            2'b1?: y = a;
            2'bz1: y = a;
            2'b0x: y = a; // expect: sema/dont-care-compare
            default: y = 8'h00;
        endcase
        case (sel) inside
            2'b1?: y = a;
            default: y = 8'h00;
        endcase
    end
    assign f = (a == 8'bxxxx_0000); // expect: sema/dont-care-compare
    wire g = a != 8'hzz; // expect: sema/dont-care-compare
    // `===` compares `x` as a value, `==?` as a wildcard.
    wire h = a === 8'hxx;
    wire i = a ==? 8'b1???_????;
    wire j = a == 8'h10;
endmodule
",
        &["verilog/casex", "sema/dont-care-compare"],
    );
    let text = "module m (input logic [3:0] a, output logic f);
    assign f = a == 4'b1xx0;
endmodule
";
    assert_eq!(
        fixed(text, "sema/dont-care-compare"),
        text.replace("==", "==?")
    );
    // Verilog has no `==?`.
    let found = lint_with(&[("m.v", text)], &["sema/dont-care-compare"], "");
    assert!(found[0].1.fix.is_none());
    assert_eq!(
        found[0].0.message,
        "`==` with `4'b1xx0` gives `x`, which an `if` takes as false: a bit compared with `x` or `z` is unknown; use `==?` to match any value there, or `===` to test for `x`"
    );
}

#[test]
fn defparam_is_reported() {
    check(
        "module sub #(parameter int W = 1) (input logic a);
endmodule
module m (input logic a);
    sub u_sub (.a(a));
    defparam u_sub.W = 2; // expect: verilog/defparam
endmodule
",
        &["verilog/defparam"],
    );
}

#[test]
fn delays_in_modules_with_ports() {
    check_files(
        &[
            (
                "rtl.sv",
                "module rtl (input logic clk, input logic d, output logic q, output logic y);
    wire #2 w = d; // expect: sema/synthesis-delay
    assign #1 y = w; // expect: sema/synthesis-delay
    always_ff @(posedge clk) q <= #1 d; // expect: sema/synthesis-delay
    always @(d) begin
        #5; // expect: sema/synthesis-delay
    end
    // What synthesis does not read.
    initial #10 $display(\"start\");
    // synthesis translate_off
    always @(d) #1 $display(\"d\");
    // synthesis translate_on
    task automatic pulse;
        #1;
    endtask
endmodule
",
            ),
            // A testbench has no ports.
            (
                "tb.sv",
                "module tb;
    logic clk = 0;
    always #5 clk = ~clk;
endmodule
",
            ),
        ],
        &["sema/synthesis-delay"],
    );
    assert_eq!(
        messages(
            "module m (input logic d, output logic y);\n    assign #1 y = d;\nendmodule\n",
            &["sema/synthesis-delay"]
        ),
        [
            "a delay in a continuous assignment of a module with ports: synthesis ignores it, so the hardware and the simulation differ"
        ]
    );
}

#[test]
fn initial_values_in_modules_with_ports() {
    check_files(
        &[
            (
                "rtl.sv",
                "module rtl (input logic clk, input logic d, input logic e = 1'b0, output logic q, output logic p = 1'b1); // expect: sema/synthesis-initial-value
    logic [3:0] cnt = 4'd0; // expect: sema/synthesis-initial-value
    logic r;
    logic [7:0] mem [4];
    wire w = d;
    const logic k = 1'b1;
    localparam int N = 4;
    initial begin
        r = 1'b0; // expect: sema/synthesis-initial-value
        r = 1'b1;
        for (int i = 0; i < N; i++) mem[i] = '0; // expect: sema/synthesis-initial-value
    end
    always_ff @(posedge clk) begin
        automatic logic t = d;
        q <= t & w & k & e;
        cnt <= cnt + 4'd1;
        p <= r;
    end
    // pragma translate_off
    logic sim_only = 1'b0;
    // pragma translate_on
endmodule
",
            ),
            (
                "tb.sv",
                "module tb;\n    logic clk = 0;\n    initial clk = 1;\nendmodule\n",
            ),
        ],
        &["sema/synthesis-initial-value"],
    );
}

#[test]
fn loops_that_synthesis_cannot_unroll() {
    check(
        "module m #(parameter int N = 8) (input logic [3:0] n, input logic [7:0] a, output logic [7:0] y, output logic [7:0] z);
    integer k;
    always_comb begin
        y = '0;
        for (int i = 0; i < N; i++) y[i] = a[i];
        for (int i = 0; i < n; i++) y[i] = a[i]; // expect: sema/synthesis-loop
        for (k = 0; k < 8; k = k + 1) y[k] = a[k];
    end
    always_comb begin
        automatic int j = 0;
        z = '0;
        while (j < 8) begin
            z[j] = a[j];
            j++;
        end
        while (a[0]) z = a; // expect: sema/synthesis-loop
        repeat (n) z = z << 1; // expect: sema/synthesis-loop
    end
    // Not in an `always` block.
    initial for (int i = 0; i < n; i++) $display(\"%d\", i);
endmodule
",
        &["sema/synthesis-loop"],
    );
}

#[test]
fn loops_that_never_end() {
    check(
        "module tb;
    logic clk, done;
    task automatic tick;
        @(posedge clk);
    endtask
    initial begin
        forever begin // expect: sema/infinite-loop
            done = 1'b0;
        end
    end
    initial while (1) $display(\"x\"); // expect: sema/infinite-loop
    initial forever #5 clk = ~clk;
    initial forever @(posedge clk) done = 1'b1;
    initial forever tick();
    initial forever begin
        if (done) break;
    end
    initial while (1) begin
        wait (done);
        $finish;
    end
    initial while (!done) #1;
    initial begin
        do begin // expect: sema/infinite-loop
            done = 1'b0;
        end while (1);
        for (;;) begin // expect: sema/infinite-loop
            done = 1'b1;
        end
        for (;1;) done = 1'b1; // expect: sema/infinite-loop
        for (;;) begin
            if (done) break;
        end
        do #1; while (1);
        do done = 1'b1; while (!clk);
        for (int i = 0; i < 4; i++) done = 1'b1;
    end
    always begin // expect: sema/infinite-loop
        done = 1'b1;
    end
    always #5 clk = ~clk;
    always begin
        @(posedge clk);
        done = 1'b0;
    end
endmodule
",
        &["sema/infinite-loop"],
    );
}

#[test]
fn stray_semicolons() {
    let text = "`define NOTHING
`define CHECK(x) if (!(x)) $error(\"x\");
module m (input logic a, output logic y);
    always_comb begin
        y = a;; // expect: verilog/empty-statement
        `NOTHING;
        `CHECK(a);
        // A statement that does nothing on purpose.
        if (a) ;
        else y = 1'b0;
    end
    initial begin
        #1;
        @(a);
    end
endmodule
";
    check(text, &["verilog/empty-statement"]);
    assert_eq!(
        fixed(text, "verilog/empty-statement"),
        text.replace("y = a;;", "y = a;")
    );
    // A `;` alone on its line goes with the line, another with the spaces
    // before it.
    let fix = |text: &str| fixed(text, "verilog/empty-statement");
    assert_eq!(
        fix(
            "module m (input logic a, output logic y);\n    always_comb begin\n        y = a;\n        ;\n    end\nendmodule\n"
        ),
        "module m (input logic a, output logic y);\n    always_comb begin\n        y = a;\n    end\nendmodule\n"
    );
    assert_eq!(
        fix(
            "module m (input logic a, output logic y);\r\n    always_comb begin\r\n        y = a;\r\n\t;  \r\n    end\r\nendmodule\r\n"
        ),
        "module m (input logic a, output logic y);\r\n    always_comb begin\r\n        y = a;\r\n    end\r\nendmodule\r\n"
    );
    assert_eq!(
        fix(
            "module m (input logic a, output logic y);\n    always_comb begin : b ; y = a; end\nendmodule\n"
        ),
        "module m (input logic a, output logic y);\n    always_comb begin : b y = a; end\nendmodule\n"
    );
    assert_eq!(
        fix(
            "module m (input logic a, output logic y);\n    always_comb begin\n        y = a; /* c */ ; // d\n    end\nendmodule\n"
        ),
        "module m (input logic a, output logic y);\n    always_comb begin\n        y = a; /* c */ // d\n    end\nendmodule\n"
    );
}

#[test]
fn initial_and_reset_values_that_differ() {
    check(
        "module m (input logic clk, input logic rst_n, input logic rst, input logic resetn, input logic [7:0] d, output logic [7:0] q);
    typedef enum logic [1:0] {IDLE, RUN} state_t;
    localparam logic [7:0] START = 8'h10;
    state_t state = IDLE;
    logic [7:0] a = 8'hFF;
    logic [7:0] b = 8'h00;
    logic [7:0] c = START;
    logic [7:0] e = 8'd1;
    logic [7:0] f = 8'd1;
    // The bits of a negative value are not worked out.
    logic [3:0] n = -4'sd1;
    logic signed [3:0] k = -1;
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n) begin
            n <= 4'hF;
            k <= -4'sd1;
            a <= 8'h00; // expect: sema/init-reset-mismatch
            b <= '0;
            c <= 8'd16;
            state <= RUN; // expect: sema/init-reset-mismatch
        end else begin
            a <= d;
            b <= a;
            c <= b;
            n <= d[3:0];
            k <= d[7:4];
            state <= IDLE;
        end
    end
    always_ff @(posedge clk) begin
        if (rst) e <= 8'd0; // expect: sema/init-reset-mismatch
        else e <= d;
    end
    // An enable, not a reset: the branch does other work.
    always_ff @(posedge clk) begin
        if (resetn) f <= d;
    end
    assign q = a ^ b ^ c ^ e ^ f ^ {6'd0, state} ^ {n, k};
endmodule
",
        &["sema/init-reset-mismatch"],
    );
    assert_eq!(
        messages(
            "module m (input logic clk, input logic rst, output logic q);
    logic r = 1'b1;
    always_ff @(posedge clk or posedge rst)
        if (rst) r <= 1'b0;
        else r <= ~r;
    assign q = r;
endmodule
",
            &["sema/init-reset-mismatch"]
        ),
        [
            "`r` is reset to `1'b0` but declared with the initial value `1'b1` (line 2): after configuration it holds a value the reset never gives it"
        ]
    );
}

#[test]
fn casex_fix_writes_casez_with_question_marks() {
    let text = "module m(input [1:0] op, output reg y);
  always @* begin
    casex (op)
      2'b1x: y = 1;
      default: y = 0;
    endcase
  end
endmodule
";
    assert_eq!(
        fixed(text, "verilog/casex"),
        text.replace("casex", "casez").replace("2'b1x", "2'b1?")
    );
}

#[test]
fn default_nettype_and_unused_declarations_are_fixed() {
    let text = "module m(input a, output y);\n  assign y = a;\nendmodule\n";
    assert_eq!(
        fixed(text, "verilog/default-nettype"),
        format!("`default_nettype none\n{text}")
    );
    let text = "module m(input a, output y);
  typedef logic [3:0] nibble_t;
  function automatic logic inv(input logic x);
    return ~x;
  endfunction
  assign y = a;
endmodule
";
    assert_eq!(
        fixed(text, "verilog/unused-type"),
        text.replace("  typedef logic [3:0] nibble_t;\n", "")
    );
    assert_eq!(
        fixed(text, "sema/unused-subprogram"),
        text.replace(
            "  function automatic logic inv(input logic x);\n    return ~x;\n  endfunction\n",
            ""
        )
    );
}

#[test]
fn delays_and_initial_values_are_removed() {
    let text = "module m(input clk, input d, output reg q);\n  always_ff @(posedge clk) q <= #1 d;\nendmodule\n";
    assert_eq!(fixed(text, "sema/synthesis-delay"), text.replace("#1 ", ""));
    let text = "module m(input clk, input d, output y);\n  assign #1 y = d;\nendmodule\n";
    assert_eq!(fixed(text, "sema/synthesis-delay"), text.replace("#1 ", ""));
    let text = "module m(input clk, input d, output y);\n  logic r = 1'b0;\n  always_ff @(posedge clk) r <= d;\n  assign y = r;\nendmodule\n";
    assert_eq!(
        fixed(text, "sema/synthesis-initial-value"),
        text.replace(" = 1'b0", "")
    );
}
