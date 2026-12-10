# Module `sync_fifo`

Library `work` · `rtl/sync_fifo.sv:8`

<a id="overview"></a>

## 1 Overview

A synchronous first-in first-out buffer.

Writes to a full FIFO and reads from an empty one are ignored.

- `FIFO-1` Words are read in the order they were written.
- `FIFO-2` `full` is high when `DEPTH` words are stored.

<a id="interface"></a>

## 2 Interface

![Symbol of sync\_fifo](work.sync_fifo.symbol.svg)

### 2.1 Parameters

| Name | Type | Default | Description |
|---|---|---|---|
| `WIDTH` | `int` | `8` | Bits per word |
| `DEPTH` | `int` | `16` | Number of words, a power of two |

### 2.2 Ports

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

<a id="clocks-and-resets"></a>

## 3 Clocks and resets

| Clock | Edge | Used by |
|---|---|---|
| `clk` | rising | `store`, `pointers` |

| Reset | Kind | Clock | Used by |
|---|---|---|---|
| `rst` | synchronous, active high | `clk` | `pointers` |

<a id="behavior"></a>

## 4 Behavior

| Block | Kind | Drives | Description |
|---|---|---|---|
| `store` | clocked on `clk` | `memory` | Stores written words: the memory has no reset. |
| `pointers` | clocked on `clk`, synchronous reset `rst` | `head`, `tail`, `count` | Moves the pointers. |

Always block `pointers` · `rtl/sync_fifo.sv:45`

The pointers wrap around, so `DEPTH` must be a power of two.

<a id="registers"></a>

## 5 Registers

| Register | Type | Clock | Reset | Block | Description |
|---|---|---|---|---|---|
| `memory` | `logic [WIDTH-1:0] [DEPTH]` | `clk` |  | `store` |  |
| `head` | `logic [ADDR_BITS-1:0]` | `clk` | `rst` (synchronous, active high) | `pointers` | Next word to write |
| `tail` | `logic [ADDR_BITS-1:0]` | `clk` | `rst` (synchronous, active high) | `pointers` | Next word to read |
| `count` | `logic [COUNT_BITS-1:0]` | `clk` | `rst` (synchronous, active high) | `pointers` | Words stored |

<a id="requirements"></a>

## 6 Requirements

| ID | Requirement | Applies to | Source | Verified by |
|---|---|---|---|---|
| `FIFO-1` | Words are read in the order they were written. | module | `rtl/sync_fifo.sv:6` | `tb_stream_buffer.stimulus` `tb/tb_stream_buffer.vhd:39` |
| `FIFO-2` | `full` is high when `DEPTH` words are stored. | module | `rtl/sync_fifo.sv:7` |  |
