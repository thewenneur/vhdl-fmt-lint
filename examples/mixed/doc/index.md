# Mixed-language example

2 entities, 1 modules and 0 packages in 1 library.

<a id="hierarchy"></a>

## Design hierarchy

![Design hierarchy](hierarchy.svg)

<a id="top"></a>

## Top level

### [`stream_buffer`](work.stream_buffer.md) (rtl)

![Top level stream\_buffer](top.work.stream_buffer.block.svg)

<a id="resets"></a>

## Reset tree

![Reset tree of stream\_buffer](resets.work.stream_buffer.svg)

<a id="entities"></a>

## Units

| Unit | Kind | Library | Description |
|---|---|---|---|
| [`stream_buffer`](work.stream_buffer.md) | entity | `work` | Buffers a stream of bytes between a producer and a slower consumer. |
| [`sync_fifo`](work.sync_fifo.md) | module | `work` | A synchronous first-in first-out buffer. |
| [`tb_stream_buffer`](work.tb_stream_buffer.md) | entity | `work` | Sends two bytes through the buffer and reads them back. |
