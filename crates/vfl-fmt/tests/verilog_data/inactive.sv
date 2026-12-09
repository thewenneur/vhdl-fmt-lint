// Code in a branch that is not compiled is formatted when it reads as whole
// ports, connections, items or statements, and moved with the code around
// it otherwise.
`ifndef INACTIVE_SV
`define INACTIVE_SV
module inactive #(
`ifdef BIG
parameter int W=16,
`else
parameter int W = 8,
`endif
parameter int D = 2
) (
input logic clk_i,
`ifdef USE_RST
input logic rst_ni,
  input logic [3:0] mode_i,
`endif
input logic [W-1:0] d_i,
output logic [W-1:0] q_o
`ifdef DEBUG
, output logic dbg_o
`endif
);
logic a;
    `ifdef FPGA
  (* keep *) logic b;
    `endif
always_comb begin
`ifdef DEBUG
$display("x");
if (a) begin
$display("y");
end
`endif
a = d_i[0];
end
sub u (
.clk(clk_i),
`ifdef USE_RST
.rst(rst_ni),
`endif
.d(d_i)
);
`ifdef SIM
initial begin
    $dumpfile("x.vcd");
  end
  `ifdef TRACE
initial $dumpvars;
  `endif
`else
wire unused;
`endif
// Half a statement: only moved.
`ifdef ALT
      always @(posedge clk_i or
               negedge rst_ni)
`else
always @(posedge clk_i)
`endif
q_o <= d_i;
// With the branch that is compiled, whichever comes first, and with the
// blocks and parentheses it leaves open.
`ifndef ASYNC
always @(posedge clk_i) begin
`else
            always @(posedge clk_i or negedge rst_ni) begin
`endif
if (en) begin
x = 1;
`ifndef ALT
end else if (a) begin
`else
end else if (b) begin
`endif
x = 2;
end
end
sub u_alt (
.a(a),
`ifndef ALT
.b(b));
`else
.b(c));
`endif
// Values in a list.
typedef enum {
RED,
`ifdef MORE
   GREEN   = 2,
`endif
BLUE
} color_t;
assign bus = {a,
`ifdef MORE
   b+1,
`endif
              c};
`ifdef QUIET
// vfl: off
assign   x   =   1;
`endif
endmodule
`endif
