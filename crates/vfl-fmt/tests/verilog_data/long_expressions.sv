// Expressions too long for max_width (120) break at the operators that bind
// loosest; what fits stays as written.
module arbiter (input logic clk, input logic [7:0] a, b, output logic grant_valid);
  assign grant_valid = (request_valid_from_port_a && port_a_is_enabled && !port_a_is_busy) || (request_valid_from_port_b && !port_b_is_busy);
  assign total_length = header_length_in_bytes + payload_length_in_bytes + trailer_length_in_bytes + padding_length_in_bytes;
  assign next_state = header_was_accepted ? STATE_TRANSMIT_PAYLOAD : timeout_has_expired ? STATE_WAIT_FOR_THE_NEXT_HEADER : STATE_IDLE;
  assign short = a & b;
  // An index is broken last, when nothing else on the line can.
  assign selected_word = memory_array_with_a_long_name[read_pointer_register + read_offset_for_this_access_in_words][7:0];
  assign other_word = second_memory_array_with_a_long_name[read_pointer_register_of_the_memory + read_offset_for_this_access_in_words][7:0];
  // The set of `inside` is a list.
  assign is_a_control_state = current_state inside {STATE_IDLE, STATE_WAIT_FOR_THE_NEXT_HEADER, STATE_TRANSMIT_PAYLOAD, STATE_ERROR};
  logic first_stage_valid, second_stage_valid, third_stage_valid, fourth_stage_valid, fifth_stage_valid, sixth_stage_valid;

  // Written broken: kept, and the values of a `?:` start under the first one.
  assign y = cond1 ? aaaa :
             cond2 ? bbbb :
                     cccc;
  assign z = a
           | b;

  always @(a or b or request_valid_from_port_a or request_valid_from_port_b or port_a_is_enabled or port_b_is_busy or reset) begin
    if ((packet_counter_register == maximum_packet_count && counting_is_enabled) || force_counter_reset || reset_was_requested) begin
      packet_counter_register <= '0; // start over
    end else if (packet_was_received && // written broken: kept
        counting_is_enabled) begin
      packet_counter_register <= packet_counter_register + increment_for_this_packet + extra_increment_for_jumbo_packets;
    end
    result = some_function_with_a_long_name(first_argument_of_the_call + second_argument_of_the_call, third_argument_of_the_call);
  end
endmodule
