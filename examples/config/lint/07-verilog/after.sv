module shifter #(
    parameter int WIDTH = 8
) (
    input  logic             clk,
    input  logic             rst_n,
    input  logic [1:0]       mode,
    input  logic [WIDTH-1:0] din,
    output logic [WIDTH-1:0] dout,
    output logic             ready
);

    logic [WIDTH-1:0] next      ;
    logic [WIDTH-1:0] spare     ; // vfl-ignore sema/unused-signal // kept for the next revision
    // vfl-ignore sema/unread-signal // probed in simulation
    logic [WIDTH-1:0] debug_copy;

    always_comb begin : decode
        case (mode)
            2'd0:    next = din     ;
            2'd1:    next = din << 1;
            2'd2:    next = din >> 1;
            default: next = '0      ;
        endcase
    end

    always_ff @(posedge clk or negedge rst_n) begin : register
        if (!rst_n) dout <= '0;
        else dout <= next;
    end

    assign debug_copy = next ;
    assign ready      = rst_n;

endmodule
