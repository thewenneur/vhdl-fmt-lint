# Entity `tb_stream_buffer`

Library `work` · `tb/tb_stream_buffer.vhd:5` · testbench

Uses `ieee.std_logic_1164`.

Sends two bytes through the buffer and reads them back.

<a id="arch-sim"></a>

## Architecture `sim`

### Instances

![Block diagram of tb\_stream\_buffer(sim)](work.tb_stream_buffer.sim.block.svg)

| Instance | Unit | Kind |
|---|---|---|
| `dut` | [`stream_buffer`](work.stream_buffer.md) | entity |

### Port maps

#### `dut`

![Port map of dut](work.tb_stream_buffer.sim.map-dut.svg)

### Data flow

![Data flow of tb\_stream\_buffer(sim)](work.tb_stream_buffer.sim.dataflow.svg)

### Combinational logic

![Combinational logic of tb\_stream\_buffer(sim)](work.tb_stream_buffer.sim.combinational.svg)

### Processes

| Process | Clock | Drives | Description |
|---|---|---|---|
| `stimulus` | `clk` | `rst`, `in_valid`, `in_data`, `out_ready` | Writes two bytes, then reads them. |

### Signals

| Name | Type | Default |
|---|---|---|
| `clk` | `std_logic` | `'0'` |
| `rst` | `std_logic` | `'1'` |
| `in_data` | `std_logic_vector(7 downto 0)` | `x"00"` |
| `in_valid` | `std_logic` | `'0'` |
| `in_ready` | `std_logic` |  |
| `out_data` | `std_logic_vector(7 downto 0)` |  |
| `out_valid` | `std_logic` |  |
| `out_ready` | `std_logic` | `'0'` |
