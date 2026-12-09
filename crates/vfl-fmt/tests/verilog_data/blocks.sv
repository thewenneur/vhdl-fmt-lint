module blocks;
  logic a;
  parameter P = 1;
  always_ff @(posedge clk)
  begin
    if (a) begin
      x <= 1;
    end
    else begin
      x <= 2;
    end
    if (b)
    begin
      x <= 3;
    end else if (c) x <= 4;

  end
  always_comb begin : decode
    unique case (state)
      IDLE: if (start) next = RUN;
      RUN: begin
        next = DONE;
      end
      DONE, 2'd3: next = IDLE;
      default: ;
    endcase
  end : decode
  for (genvar i = 0; i < 4; i++) begin : g_loop
    assign y[i] = x[i];
  end
  initial named: begin
    fork : workers
      a = 1;
    join
  end
  function automatic int f(int v);
    return v;
  endfunction
  task t; endtask : t
  // A construct kept as written moves as one piece.
specify
  (a => q) = 1;
    (b => q) = 2;
endspecify
endmodule
