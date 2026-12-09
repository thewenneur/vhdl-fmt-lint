// Macros that stand for a piece of a construct: the parser reads their
// definitions to take the uses as written.
`define RANGE [7:0]
`define T logic [3:0]
`define REG(n) logic [n-1:0]
`define BLK_BEGIN begin
`define BLK_END end
`define MOD module
`define ENDMOD endmodule
`define OP +
`define W 8
`define PARAMS #(parameter P = 8)
`define ST_IDLE 2'd0
`define CASE_ARM(v) v: y = 1;
`define DEFAULT_ARM default: y = 0;

module shapes `PARAMS (
  input logic `RANGE a,
  input `RANGE b,
  input [1:0] s,
  output logic `RANGE c,
  output logic y
);
  logic `RANGE d;
  `T e, f;
  `REG(8) arr [4];
  typedef `T t_t;
  localparam `T K = 1;
  localparam int L = 3 `OP 4;
  function `T g(`T x);
    return x;
  endfunction
  assign c = a + `W'd1;
  assign d = 8'h`W;
  always_comb `BLK_BEGIN
    y = 0;
    case (s)
      `ST_IDLE: y = 0;
      `CASE_ARM(2'd1)
      `DEFAULT_ARM
    endcase
  `BLK_END
endmodule

`MOD keyword_macros(input a);
`ENDMOD
