`default_nettype none

package members_pkg;
    localparam int WIDTH = 8;
    typedef struct packed {
        logic [WIDTH-1:0] data;
        logic             valid;
    } word_t;
    function automatic logic [WIDTH-1:0] flip(input logic [WIDTH-1:0] value, input logic on = 1'b1);
        return on ? ~value : value;
    endfunction
endpackage

interface members_if; // expect: style/one-unit-per-file
    logic req;
    logic ack;
    modport master (output req, input ack);
endinterface

// The names after `::` and `.`, and the arguments of calls.
module members ( // expect: style/one-unit-per-file
    input  wire                     clk,
    input  wire members_pkg::word_t word,
    members_if.master               bus,
    output logic [7:0]              out,
    output logic                    flag
);
    import members_pkg::flip;
    import members_pkg::nope; // expect: sema/unresolved-name, sema/unused-use
    localparam int DEPTH = members_pkg::WIDHT; // expect: sema/unresolved-name
    localparam int SPARE = 2; // expect: sema/unused-constant
    typedef logic [3:0] nibble_t; // expect: verilog/unused-type
    genvar g; // expect: sema/unused-variable
    logic [DEPTH-1:0] count; // expect: sema/unread-signal

    function automatic logic idle(input logic a); // expect: sema/unused-subprogram
        return a;
    endfunction

    for (genvar i = 0; i < 2; i++) begin : g_stage
        logic tap;
        assign tap = word.valid;
    end

    always_ff @(posedge clk) begin : p_out
        out   <= flip(word.data);
        count <= flip(word.dta, 1'b0, 1'b1); // expect: sema/unresolved-name, sema/no-matching-overload
        flag  <= g_stage[0].tap & g_stage[1].tip; // expect: sema/unresolved-name
    end

    assign bus.req = bus.ack & bus.rdy; // expect: sema/unresolved-name
    /* vfl-ignore sema/unresolved-name */
    assign bus.gnt = 1'b0;
endmodule

// What cannot be assigned, and the two kinds of assignment.
module targets #( // expect: style/one-unit-per-file
    parameter int LIMIT = 4 // expect: sema/unused-generic
) (
    input  wire        clk,
    input  wire        d,
    output wire        y,
    output logic [3:0] q
);
    wire  w;
    logic both;
    assign y = d;
    assign y = ~d; // expect: verilog/multiple-drivers
    assign w = d;
    always_ff @(posedge clk) begin : p_q
        d     <= 1'b0; // expect: sema/read-only-target
        LIMIT <= 1; // expect: sema/read-only-target
        both  <= w;
        q     <= {3'b0, both};
    end
    always_comb begin : p_both
        both = d; // expect: verilog/mixed-assignments, verilog/multiple-drivers
    end
endmodule

// An instance of a module the project does not have.
module strangers ( // expect: style/one-unit-per-file
    input  wire d,
    output wire q
);
    no_such_module u0 (.d(d), .q(q)); // expect: verilog/unknown-module
endmodule
