# Mixed-language example specification

2 units · 4 requirements, 2 verified

<a id="units"></a>

## Units

| Unit | Kind | Requirements | Summary |
|---|---|---|---|
| [`stream_buffer`](work.stream_buffer.md) | entity | 2 | Buffers a stream of bytes between a producer and a slower consumer. |
| [`sync_fifo`](work.sync_fifo.md) | module | 2 | A synchronous first-in first-out buffer. |

<a id="requirements"></a>

## Requirements

| ID | Unit | Requirement | Verified by |
|---|---|---|---|
| `BUF-1` | [`stream_buffer`](work.stream_buffer.md#requirements) | A byte offered while `in_ready` is high is delivered once, in order. | `tb_stream_buffer.stimulus` `tb/tb_stream_buffer.vhd:39` |
| `BUF-2` | [`stream_buffer`](work.stream_buffer.md#requirements) | Up to `DEPTH` bytes wait when the consumer is not ready. |  |
| `FIFO-1` | [`sync_fifo`](work.sync_fifo.md#requirements) | Words are read in the order they were written. | `tb_stream_buffer.stimulus` `tb/tb_stream_buffer.vhd:39` |
| `FIFO-2` | [`sync_fifo`](work.sync_fifo.md#requirements) | `full` is high when `DEPTH` words are stored. |  |
