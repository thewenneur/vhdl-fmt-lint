//! Clocks, clock domains, resets, tri-states and combinational loops.

use super::{check, check_files, messages};

#[test]
fn signals_that_cross_clock_domains() {
    check(
        "module m (input logic clk_a, input logic clk_b, input logic rst_n, input logic sel, input logic [7:0] d, output logic q, output logic [7:0] o);
    logic a_reg, sync_1, sync_2, used, both;
    logic [1:0] shift;
    logic [7:0] bus_a, bus_b, gray_a, gray_b;
    logic [7:0] mem [4];
    wire clk_copy = clk_a;
    always_ff @(posedge clk_a) begin
        a_reg <= sel;
        bus_a <= d;
        gray_a <= d ^ (d >> 1);
        mem[d[1:0]] <= d;
        both <= sel;
    end
    always_ff @(posedge clk_b or negedge rst_n) begin
        if (!rst_n) begin
            sync_1 <= 1'b0;
            sync_2 <= 1'b0;
        end else begin
            // The first register of a synchronizer.
            sync_1 <= a_reg;
            sync_2 <= sync_1;
            shift <= {shift[0], a_reg};
            used <= a_reg & sel; // expect: sema/clock-domain-crossing
            bus_b <= bus_a; // expect: sema/multi-bit-synchronizer
            gray_b <= gray_a;
            o <= mem[0];
            both <= sel;
            q <= both;
        end
    end
    // The same clock under another name.
    logic same;
    always_ff @(posedge clk_copy) same <= a_reg & sel;
endmodule
",
        &["sema/clock-domain-crossing", "sema/multi-bit-synchronizer"],
    );
    assert_eq!(
        messages(
            "module m (input logic clk_a, input logic clk_b, input logic [3:0] d, output logic q, output logic [3:0] o);
    logic [3:0] a;
    always_ff @(posedge clk_a) a <= d;
    always_ff @(posedge clk_b) begin
        q <= ^a;
        o <= a;
    end
endmodule
",
            &["sema/clock-domain-crossing", "sema/multi-bit-synchronizer"]
        ),
        [
            "`a` is registered on `clk_a` but used here on `clk_b` without a synchronizer",
            "the bits of `a` cross from `clk_a` to `clk_b` through one register each: they can arrive in different cycles; use a handshake, a FIFO or a Gray code"
        ]
    );
}

#[test]
fn clocks_made_by_logic_or_read_as_data() {
    check_files(
        &[
            (
                "rtl.sv",
                "module sub (input logic clk);
endmodule
module rtl (input logic clk, input logic en, input logic sel, input logic clk2, input logic d, output logic q, output logic clk_o, output logic y, output logic z);
    logic gclk, mclk, nclk, cclk, q1, q2, q3, q4;
    assign gclk = clk & en; // expect: sema/gated-clock
    assign mclk = sel ? clk : clk2; // expect: sema/gated-clock
    // An inverted clock that clocks registers is still a clock.
    assign nclk = ~clk;
    assign cclk = clk;
    assign clk_o = clk;
    always_ff @(posedge gclk) q1 <= d;
    always_ff @(posedge mclk) q2 <= d;
    always_ff @(posedge nclk) q3 <= d;
    always_ff @(posedge cclk) q4 <= d;
    always_ff @(posedge clk) q <= d;
    assign y = clk & q1 & q2 & q3 & q4; // expect: sema/clock-as-data
    always_comb z = clk ? d : q; // expect: sema/clock-as-data
    sub u_sub (.clk(clk));
    initial $display(\"%b\", clk);
endmodule
",
            ),
            // A testbench makes its clock.
            (
                "tb.sv",
                "module tb;
    logic clk = 0;
    logic q;
    always #5 clk = ~clk;
    wire gated = clk & q;
    always_ff @(posedge clk) q <= ~q;
    always_ff @(posedge gated) q <= ~q;
endmodule
",
            ),
        ],
        &["sema/gated-clock", "sema/clock-as-data"],
    );
    assert_eq!(
        messages(
            "module m (input logic clk, input logic en, input logic d, output logic q);
    wire gclk = clk & en;
    always_ff @(posedge gclk) q <= d;
endmodule
",
            &["sema/gated-clock", "sema/clock-as-data"]
        ),
        [
            "clock `gclk` is made by logic: a gated clock can glitch and skips the clock network; use a clock enable or a clock buffer"
        ]
    );
}

#[test]
fn both_edges_of_a_clock() {
    check(
        "module m #(parameter bit FALLING = 0) (input logic clk, input logic clk2, input logic rst, input logic d, output logic a, output logic b, output logic c, output logic e);
    always_ff @(posedge clk) a <= d;
    always_ff @(posedge clk or posedge rst)
        if (rst) b <= 1'b0;
        else b <= d;
    always_ff @(negedge clk) c <= d; // expect: sema/mixed-clock-edges
    // One of the two is built.
    if (FALLING) begin : g_fall
        always_ff @(negedge clk2) e <= d;
    end else begin : g_rise
        always_ff @(posedge clk2) e <= d;
    end
    // Code for simulation only.
    // synopsys translate_off
    always_ff @(negedge clk2) $display(\"%b\", e);
    // synopsys translate_on
endmodule
",
        &["sema/mixed-clock-edges"],
    );
    assert_eq!(
        messages(
            "module m (input logic clk, input logic d, output logic a, output logic b);
    always @(negedge clk) a <= d;
    always @(posedge clk) b <= d;
    always @(posedge clk) a <= b;
endmodule
",
            &["sema/mixed-clock-edges"]
        ),
        ["`clk` is used on its falling edge here and on its rising edge at line 3"]
    );
}

#[test]
fn resets_from_logic_or_another_domain() {
    check(
        "module m (input logic clk_a, input logic clk_b, input logic rst_n, input logic test, input logic d, output logic q, output logic r, output logic s, output logic t);
    logic rst_mix, rst_a, rst_b, rst_inv;
    assign rst_mix = rst_n & ~test;
    assign rst_inv = ~rst_n;
    always_ff @(posedge clk_a) rst_a <= d;
    always_ff @(posedge clk_b) rst_b <= rst_a;
    always_ff @(posedge clk_a or negedge rst_mix) // expect: sema/reset-source
        if (!rst_mix) q <= 1'b0;
        else q <= d;
    always_ff @(posedge clk_b or posedge rst_a) // expect: sema/reset-source
        if (rst_a) r <= 1'b0;
        else r <= d;
    // Registered on the clock of what it resets, and an inversion.
    always_ff @(posedge clk_b or posedge rst_b)
        if (rst_b) s <= 1'b0;
        else s <= d;
    always_ff @(posedge clk_b or posedge rst_inv)
        if (rst_inv) t <= 1'b0;
        else t <= d;
endmodule
",
        &["sema/reset-source"],
    );
    assert_eq!(
        messages(
            "module m (input logic clk_a, input logic clk_b, input logic a, input logic b, input logic d, output logic q, output logic r);
    wire rst = a | b;
    logic other;
    always_ff @(posedge clk_a) other <= d;
    always_ff @(posedge clk_a or posedge rst)
        if (rst) q <= 1'b0;
        else q <= d;
    always_ff @(posedge clk_b or posedge other)
        if (other) r <= 1'b0;
        else r <= d;
endmodule
",
            &["sema/reset-source"]
        ),
        [
            "asynchronous reset `rst` comes from logic (line 2): a glitch resets the registers",
            "asynchronous reset `other` is registered on `clk_a` but resets registers clocked by `clk_b`: its release needs a reset synchronizer in that domain"
        ]
    );
}

#[test]
fn tri_states_inside_a_module() {
    check_files(
        &[
            (
                "rtl.sv",
                "module rtl (input logic oe, input logic d, inout wire pad, output logic bus, output logic y);
    wire inner = oe ? d : 1'bz; // expect: sema/internal-tristate
    logic [3:0] v;
    wire [3:0] w;
    assign pad = oe ? d : 1'bz;
    assign bus = oe ? d : 1'bz;
    assign w = oe ? {4{d}} : 4'bzzzz; // expect: sema/internal-tristate
    always_comb begin
        v = 4'b0000;
        if (oe) v = 'z; // expect: sema/internal-tristate
    end
    // A test for `z` is not a driver.
    assign y = (pad === 1'bz) | inner | w[0] | v[0];
endmodule
",
            ),
            (
                "tb.sv",
                "module tb;\n    logic oe, d;\n    wire pad = oe ? d : 1'bz;\nendmodule\n",
            ),
        ],
        &["sema/internal-tristate"],
    );
}

#[test]
fn loops_of_combinational_logic() {
    check(
        "module m #(parameter bit LOOP = 0) (input logic clk, input logic a, input logic b, input logic [1:0] s, output logic y, output logic [3:0] c, output logic z);
    logic x1, x2, x3, p, q, t, n1, n2, r1, r2, k1, k2, g1, g2, h1, e1, e2;
    assign x1 = a & x3; // expect: sema/combinational-loop
    assign x2 = ~x1;
    assign x3 = x2 | b;
    // Through a combinational block and its conditions.
    always_comb begin
        p = 1'b0; // expect: sema/combinational-loop
        if (q) p = a;
    end
    assign q = p ^ b;
    // A value the block made before is what it was made from.
    always_comb begin
        t = n2;
        n1 = t & a; // expect: sema/combinational-loop
    end
    wire n2 = n1 | b;
    // A register is on the way.
    always_ff @(posedge clk) r1 <= r2;
    assign r2 = r1 ^ a;
    // A default and a value read back are one block's own business.
    always_comb begin
        k1 = 1'b0;
        if (a) k1 = k1 | b;
        k2 = k1;
        case (s)
            2'd0: k2 = ~k2;
            default: ;
        endcase
    end
    // What another branch made is not what this one reads.
    always_comb begin
        h1 = 1'b0;
        e1 = 1'b0;
        case (s)
            2'd0: if (e2) h1 = a;
            2'd1: if (h1) e1 = b;
            default: ;
        endcase
    end
    assign e2 = e1 & a;
    // The bits of a vector are told apart.
    assign c[0] = a;
    assign c[3:1] = c[2:0] & {3{b}};
    // What a later assignment makes does not feed an earlier read.
    always_comb begin
        g1 = 1'b0;
        if (g2) g1 = a;
        g2 = b;
    end
    // An alternative of a generate is not followed.
    if (LOOP) begin : g_loop
        assign z = z & a;
    end else begin : g_plain
        assign z = a;
    end
    assign y = x3 ^ p ^ n1 ^ r2 ^ k2 ^ g1;
endmodule
",
        &["sema/combinational-loop"],
    );
    assert_eq!(
        messages(
            "module m (input logic a, input logic b, output logic y);
    logic x1, x2, x3;
    assign x1 = a & x3;
    assign x2 = ~x1;
    assign x3 = x2 | b;
    assign y = x3;
endmodule
",
            &["sema/combinational-loop"]
        ),
        ["combinational loop with no register on the way: `x1` -> `x2` -> `x3` -> `x1`"]
    );
}

#[test]
fn loops_of_one_signal_and_of_bits() {
    check(
        "module m (input logic [3:0] a, input logic b, output logic [3:0] y, output logic z);
    logic self, kept, w, u;
    logic [3:0] c, d, e, f, g, h, k;
    // A signal made from itself.
    assign self = self & b; // expect: sema/combinational-loop
    wire held = b ? a[0] : held; // expect: sema/combinational-loop
    // A block reads what it assigned before, or what a latch keeps.
    always_comb begin
        kept = b;
        kept = kept ^ a[0];
        kept ^= a[1];
    end
    always_latch if (b) w = w ^ a[0];
    // The bits of a vector in turn: a chain.
    assign c[0] = b;
    assign c[1] = c[0] & a[1];
    assign c[2] = c[1] & a[2];
    assign c[3] = c[2] & a[3];
    // A bit made from itself, alone or through the whole vector.
    assign d[0] = d[0] | b; // expect: sema/combinational-loop
    assign d[1] = b;
    assign e[0] = u; // expect: sema/combinational-loop
    assign e[3:1] = a[3:1];
    assign u = |e;
    // A vector assigned whole: which of its bits a bit of it is made
    // from is not known.
    assign f = {f[2:0], b};
    assign g = h;
    assign h = {g[0], g[1], a[1:0]};
    // In a block, bit by bit.
    always_comb begin
        k = '0;
        k[0] = b;
        k[1] = k[0] ^ a[1];
        for (int i = 2; i < 4; i++) k[i] = k[i - 1];
    end
    assign {z, y} = {self ^ kept ^ w ^ held, c ^ d ^ e ^ f ^ g ^ k};
endmodule
",
        &["sema/combinational-loop"],
    );
    assert_eq!(
        messages(
            "module m (input logic a, output logic [1:0] y, output logic s);
    logic t;
    assign s = s | a;
    assign y[0] = t;
    always_comb begin
        y[1] = a;
        t = &y;
    end
endmodule
",
            &["sema/combinational-loop"]
        ),
        [
            "combinational loop with no register on the way: `s` -> `s`",
            "combinational loop with no register on the way: `y[0]` -> `y` -> `t` -> `y[0]`"
        ]
    );
}

/// A block that assigns one variable thousands of times is walked once.
#[test]
fn a_long_combinational_block_is_walked_in_linear_time() {
    let mut text = String::from(
        "module m (input logic [7:0] a, b, input logic c, output logic [7:0] z);\n    logic [7:0] x;\n    always_comb begin\n        x = a;\n",
    );
    for i in 0..20_000 {
        text.push_str(&format!(
            "        if (c) x = x ^ (b + 8'd{});\n        x = x + 8'd1;\n",
            i % 256
        ));
    }
    text.push_str("        z = x;\n    end\nendmodule\n");
    let start = std::time::Instant::now();
    check(&text, &["sema/combinational-loop"]);
    assert!(start.elapsed() < std::time::Duration::from_secs(20));
}
