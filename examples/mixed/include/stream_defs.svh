// Shared by the SystemVerilog blocks of the design.
`ifndef STREAM_DEFS_SVH
`define STREAM_DEFS_SVH

// The number of bits that count up to `n`.
`define STREAM_COUNT_BITS(n) ($clog2(n) + 1)

`endif
