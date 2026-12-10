# Module `sync_fifo`

Library `work` · `rtl/sync_fifo.sv:8` · Verilog

A synchronous first-in first-out buffer.

Writes to a full FIFO and reads from an empty one are ignored.

![Symbol of sync\_fifo](work.sync_fifo.symbol.svg)

<a id="parameters"></a>

## Parameters

| Name | Type | Default | Description |
|---|---|---|---|
| `WIDTH` | `int` | `8` | Bits per word |
| `DEPTH` | `int` | `16` | Number of words, a power of two |

<a id="ports"></a>

## Ports

| Name | Direction | Size | Description |
|---|---|---|---|
| `clk` | in | 1 | Clock |
| `rst` | in | 1 | Synchronous reset, active high |
| `wr_en` | in | 1 | Write `wr_data` this cycle |
| `wr_data` | in | `WIDTH` | Word to write |
| `rd_en` | in | 1 | Take the oldest word |
| `rd_data` | out | `WIDTH` | Oldest word |
| `empty` | out | 1 | No word to read |
| `full` | out | 1 | No room to write |

<a id="users"></a>

## Instantiated by

- [`stream_buffer(rtl)`](work.stream_buffer.md#arch-rtl) as `storage`

### Data flow

![Data flow of sync\_fifo](work.sync_fifo.sync_fifo.dataflow.svg)

### Combinational logic

![Combinational logic of sync\_fifo](work.sync_fifo.sync_fifo.combinational.svg)

### Always blocks

| Block | Sensitivity | Clock | Drives | Description |
|---|---|---|---|---|
| `store` | `posedge clk` | `clk` | `memory` | Stores written words: the memory has no reset. |
| `pointers` | `posedge clk` | `clk` | `head`, `tail`, `count` | Moves the pointers. |

### Signals

| Name | Type | Description |
|---|---|---|
| `memory` | `logic [WIDTH-1:0] [DEPTH]` |  |
| `head` | `logic [ADDR_BITS-1:0]` | Next word to write |
| `tail` | `logic [ADDR_BITS-1:0]` | Next word to read |
| `count` | `logic [COUNT_BITS-1:0]` | Words stored |
| `do_write` | `logic` |  |
| `do_read` | `logic` |  |

### Constants

| Name | Type | Value |
|---|---|---|
| `ADDR_BITS` | `int` | `$clog2(DEPTH)` |
| `COUNT_BITS` | `int` | `($clog2(DEPTH) + 1)` |
