// Constructs that were kept as tokens: `bind`, DPI, `extern`, `alias`,
// `let`, `timeunit`, and the header of a primitive.
timeunit 1ns / 1ps;
timeprecision 1ps;

import "DPI-C" function int c_add(input int a, input int b);
import "DPI-C" pure function real c_sin(real);
import "DPI-C" context c_name = task c_task(input int a, output int b);
export "DPI-C" function sv_f;
export "DPI-C" c_exported = task sv_t;

extern module ext_m #(parameter W = 8) (input logic [W-1:0] a, output logic b);
extern function int ext_f(int a);

primitive udp_and (out, a, b);
  output out;
  input a, b;
  table
    1 1 : 1;
    0 ? : 0;
    ? 0 : 0;
  endtable
endprimitive : udp_and

module checker_mod(input logic x);
endmodule

module target(inout wire a, inout wire b, input logic [3:0] v);
  timeunit 1ns;
  alias a = b;
  let twice(n) = n * 2;
  logic c, t;
  always_comb begin : named
    if (v matches 4'b1??? &&& t) c = 1;
    else c = (v matches 4'b01?? &&& t && c) ? 1 : 0;
  end : named
  function automatic int f();
    return twice(2);
  endfunction : f
  bind target checker_mod u_chk (.x(c));
  bind target.u_sub: u1, u2 checker_mod #(1) u_chk2 (.x(c));
endmodule : target

bind target checker_mod u_file (.x(c));

`begin_keywords "1364-2001-noconfig"
module noconfig;
  reg config, design, cell, liblist, instance, use, library, incdir, include;
endmodule
`end_keywords
