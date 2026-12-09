module alignment #(parameter int WIDTH = 8, parameter DEPTH = 16, localparam int AW = $clog2(DEPTH)) (
  input logic clk, input logic rst_n,
  input logic [WIDTH-1:0] din, // data in
  output logic [WIDTH-1:0] dout,
  output logic valid // valid out
);
  typedef enum logic [1:0] {
    S_IDLE = 2'd0,
    S_RUNNING = 2'd1,
    S_DONE = 2'd3
  } state_t;
  typedef struct packed {
    logic [7:0] data;
    logic valid;
    state_t st;
  } req_t;
  logic [WIDTH-1:0] r; // reg
  wire w; // a wire
  logic [AW-1:0] cnt;
  state_t state, next;
  assign w = clk & rst_n;
  assign dout = r;
  assign valid = state == S_DONE;
  // A line too long to break does not push the others out.
  assign m = `A_MACRO_WITH_A_LONG_NAME(first_argument_of_the_macro, second_argument_of_the_macro, third_argument_of_the_macro, fourth);
  always_ff @(posedge clk) begin
    r <= din;
    // A line the others would push past max_width (120) stays as it is.
    a_register_with_a_long_name_that_takes_most_of_the_line_and_then_some_more <= din;
    another_register <= a_register_with_a_long_name_that_takes_most_of_the_line_and_then_some_more;
    cnt <= cnt + 1;
    state <= next;
    case (state)
      S_IDLE: next = S_RUNNING;
      S_RUNNING, S_DONE: next = S_IDLE;
      default: begin
        next = S_IDLE;
      end
    endcase
  end
endmodule
