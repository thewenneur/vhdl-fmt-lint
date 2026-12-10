`include "stream_defs.svh"

// A synchronous first-in first-out buffer.
//
// Writes to a full FIFO and reads from an empty one are ignored.
// @req FIFO-1: Words are read in the order they were written.
// @req FIFO-2: `full` is high when `DEPTH` words are stored.
module sync_fifo #(
    parameter int WIDTH = 8, // Bits per word
    parameter int DEPTH = 16 // Number of words, a power of two
) (
    input  logic             clk,     // Clock
    input  logic             rst,     // Synchronous reset, active high
    input  logic             wr_en,   // Write `wr_data` this cycle
    input  logic [WIDTH-1:0] wr_data, // Word to write
    input  logic             rd_en,   // Take the oldest word
    output logic [WIDTH-1:0] rd_data, // Oldest word
    output logic             empty,   // No word to read
    output logic             full     // No room to write
);

    localparam int ADDR_BITS  = $clog2(DEPTH)            ;
    localparam int COUNT_BITS = `STREAM_COUNT_BITS(DEPTH);

    logic [WIDTH-1:0]      memory[DEPTH];
    logic [ADDR_BITS-1:0]  head         ; // Next word to write
    logic [ADDR_BITS-1:0]  tail         ; // Next word to read
    logic [COUNT_BITS-1:0] count        ; // Words stored
    logic                  do_write     ;
    logic                  do_read      ;

    assign do_write = wr_en && !full                ;
    assign do_read  = rd_en && !empty               ;
    assign rd_data  = memory[tail]                  ;
    assign empty    = count == '0                   ;
    assign full     = count == DEPTH[COUNT_BITS-1:0];

    // Stores written words: the memory has no reset.
    always_ff @(posedge clk) begin : store
        if (do_write) memory[head] <= wr_data;
    end

    // Moves the pointers.
    // @spec The pointers wrap around, so `DEPTH` must be a power of two.
    always_ff @(posedge clk) begin : pointers
        if (rst) begin
            head  <= '0;
            tail  <= '0;
            count <= '0;
        end else begin
            if (do_write) head <= head + 1'b1;
            if (do_read) tail <= tail + 1'b1;
            if (do_write && !do_read) count <= count + 1'b1;
            else if (do_read && !do_write) count <= count - 1'b1;
        end
    end

`ifdef STREAM_CHECKS
    // Simulation only: `[verilog] defines` turns it on for vfl as well.
    initial begin : check_depth
        if (DEPTH != 1 << ADDR_BITS) $error("DEPTH must be a power of two");
    end
`endif

endmodule
