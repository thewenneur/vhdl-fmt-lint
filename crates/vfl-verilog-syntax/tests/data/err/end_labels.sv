module good;
  function int f(); return 1; endfunction : g
  always_comb begin : blk end : other
  initial lbl: begin end : not_lbl
  if (1) begin : gen end : gen2
endmodule : wrong_label
package p; endpackage : q
