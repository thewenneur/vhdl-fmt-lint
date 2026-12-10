# Entity `stream_buffer`

Library `work` · `rtl/stream_buffer.vhd:9` · architecture `rtl`

<a id="overview"></a>

## 1 Overview

Buffers a stream of bytes between a producer and a slower consumer.

The storage is a SystemVerilog module, `sync_fifo`, instantiated like an
entity: vfl checks the generic and port maps against its parameters and ports.

- `BUF-1` A byte offered while `in_ready` is high is delivered once, in order.

<a id="interface"></a>

## 2 Interface

![Symbol of stream\_buffer](work.stream_buffer.symbol.svg)

### 2.1 Generics

| Name | Type | Default | Description |
|---|---|---|---|
| `DEPTH` | `positive` | `16` | Bytes buffered, a power of two |

### 2.2 Ports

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

<a id="clocks-and-resets"></a>

## 3 Clocks and resets

| Clock | Edge | Used by |
|---|---|---|
| `clk` | rising | `storage` |

| Reset | Kind | Clock | Used by |
|---|---|---|---|
| `rst` | synchronous, active high | `clk` | `storage` |

<a id="behavior"></a>

## 4 Behavior

### 4.1 Architecture `rtl`

<a id="sub-blocks"></a>

## 5 Sub-blocks

![Block diagram of stream\_buffer(rtl)](work.stream_buffer.rtl.block.svg)

| Instance | Unit | Description | Specification |
|---|---|---|---|
| `storage` | [`sync_fifo`](work.sync_fifo.md) | The bytes waiting for the consumer. | `BUF-2` |

<a id="requirements"></a>

## 6 Requirements

| ID | Requirement | Applies to | Source | Verified by |
|---|---|---|---|---|
| `BUF-1` | A byte offered while `in_ready` is high is delivered once, in order. | entity | `rtl/stream_buffer.vhd:8` | `tb_stream_buffer.stimulus` `tb/tb_stream_buffer.vhd:39` |
| `BUF-2` | Up to `DEPTH` bytes wait when the consumer is not ready. | instance `storage` | `rtl/stream_buffer.vhd:40` |  |
