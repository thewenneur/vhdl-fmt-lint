module sv_in_v(input logic clk, output logic [3:0] q);
  always_ff @(posedge clk) q <= q + 1;
  typedef int t;
endmodule
