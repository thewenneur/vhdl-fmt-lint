# Entity `stream_buffer`

Library `work` · `rtl/stream_buffer.vhd:9`

Uses `ieee.std_logic_1164`.

Buffers a stream of bytes between a producer and a slower consumer.

The storage is a SystemVerilog module, `sync_fifo`, instantiated like an
entity: vfl checks the generic and port maps against its parameters and ports.

![Symbol of stream\_buffer](work.stream_buffer.symbol.svg)

<a id="generics"></a>

## Generics

| Name | Type | Default | Description |
|---|---|---|---|
| `DEPTH` | `positive` | `16` | Bytes buffered, a power of two |

<a id="ports"></a>

## Ports

| Name | Direction | Size | Description |
|---|---|---|---|
| `clk` | in | 1 | Clock |
| `rst` | in | 1 | Synchronous reset, active high |
| `in_data` | in | 8 | Byte from the producer |
| `in_valid` | in | 1 | `in_data` is offered |
| `in_ready` | out | 1 | The byte is taken this cycle |
| `out_data` | out | 8 | Byte for the consumer |
| `out_valid` | out | 1 | `out_data` is offered |
| `out_ready` | in | 1 | The consumer takes the byte |

<a id="users"></a>

## Instantiated by

- [`tb_stream_buffer(sim)`](work.tb_stream_buffer.md#arch-sim) as `dut`

<a id="arch-rtl"></a>

## Architecture `rtl`

### Instances

![Block diagram of stream\_buffer(rtl)](work.stream_buffer.rtl.block.svg)

| Instance | Unit | Kind | Description |
|---|---|---|---|
| `storage` | [`sync_fifo`](work.sync_fifo.md) | entity | The bytes waiting for the consumer. |

### Port maps

#### `storage`

![Port map of storage](work.stream_buffer.rtl.map-storage.svg)

### Data flow

![Data flow of stream\_buffer(rtl)](work.stream_buffer.rtl.dataflow.svg)

### Combinational logic

![Combinational logic of stream\_buffer(rtl)](work.stream_buffer.rtl.combinational.svg)

### Signals

| Name | Type |
|---|---|
| `full` | `std_logic` |
| `empty` | `std_logic` |
| `write` | `std_logic` |
| `read` | `std_logic` |
