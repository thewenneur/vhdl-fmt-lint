module shifter #(
    parameter int W = 8
) (
    input  logic         clk,
    input  logic         rst_n,
    input  logic         en,
    input  logic [W-1:0] d,
    output logic [W-1:0] q
);
    logic [W-1:0] stage;
    always_ff @(posedge clk or negedge rst_n) begin : p_shift
        if (!rst_n) begin
            stage <= '0   ;
            q     <= '0   ;
        end else if (en) begin
            stage <= d    ;
            q     <= stage;
        end
    end : p_shift
    // Values in braces written after the `{` line up under the first one.
    assign bus = {stage,
                  q,
                  d};
  `ifdef SIMULATION
    initial begin
        $display("shifter of %0d bits", W);
    end
  `endif
endmodule : shifter
