// Lists too long for max_width (120) are laid out one element per line.
package long_pkg;
  typedef enum logic [2:0] {STATE_IDLE, STATE_WAIT_FOR_HEADER, STATE_RECEIVE_HEADER, STATE_RECEIVE_PAYLOAD, STATE_CHECK_CRC, STATE_ERROR} state_t;
  typedef enum {RED, GREEN, BLUE} color_t;
  typedef enum logic [1:0] {IDLE=2'd0,
  RUN = 2'd1,
     DONE=2'd2} run_t;
  localparam int unsigned TABLE [4] = '{first_entry_of_the_table, second_entry_of_the_table, third_entry_of_the_table, fourth_entry};
  function automatic logic [31:0] combine(input logic [31:0] first_operand, input logic [31:0] second_operand, input logic carry);
    return first_operand + second_operand + carry;
  endfunction
endpackage

module long_lines;
  assign bus = {first_field_of_the_bus, second_field_of_the_bus, third_field_of_the_bus, fourth_field_of_the_bus, fifth_field};
  assign few = {a, {4{b}}, c};
  assign hand = {a, b,
                 c, d};
  assign moved = {a, b,
     c +
  d};
  always_comb begin
    request = '{address: address_of_the_request, data: data_of_the_request, strobe: strobe_of_the_request, valid: 1'b1};
    reply = '{
      data: 0,
         valid: 1
    };
    total = accumulate(first_value_to_accumulate, second_value_to_accumulate, third_value_to_accumulate, fourth_value, fifth);
  end
endmodule
