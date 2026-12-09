module instances(clk, a, b, o);
input clk, a, b;
output o;
// Connections by position stay on their line, as the arguments of a call.
and g1(o, a, b);
and #(1,2) g2 (o2, a, b), g3(o3,a,b);
sub u2(clk,a,b,o);
sub #(8, 16) u3 (clk, a, b, o);
sub u_long (clock_of_the_first_domain, reset_of_the_first_domain, data_into_the_instance, data_out_of_the_instance, valid);
// Connections by name are laid out as `association_list` says.
sub #(.W(8),.D(4)) u4(.clk(clk),.a(a),.bb(b),.o(o));
sub #(.W(8))
  u5
  (.clk(clk), // the clock
   .a(a));
sub u6 [3:0] (.clk(clk), .a(a));
defparam u6.W = 4;
endmodule

module with_parameters
#(parameter W = 8,
  parameter D = 4)
(input clk,
 output [W-1:0] q);
endmodule
