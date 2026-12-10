# Mixed-language example

A VHDL design with a SystemVerilog block: `rtl/stream_buffer.vhd` instantiates the module
of `rtl/sync_fifo.sv` like an entity (`entity work.sync_fifo`), and `tb/` has a VHDL
testbench.

```toml
[verilog]
mode = "full"               # check, format and lint the .sv files too
include_dirs = ["include"]  # where `include "stream_defs.svh" is found
defines = ["STREAM_CHECKS"] # as the simulator is given +define+STREAM_CHECKS
```

Without `mode = "full"` the port map of `storage` would still be checked against the
module, and the module documented; with it, `sync_fifo.sv` itself is checked, formatted
and linted, and the editors work in it. Every key is described in
[configuration.md](../../docs/configuration.md#verilog).

```sh
vfl project          # both languages, with their libraries
vfl lint             # nothing to report, in either language
vfl fmt --check      # every file is formatted
vfl order --top stream_buffer   # the compilation order: the module before the entity
vfl doc .            # writes doc/
vfl spec .           # writes spec/
```

[doc/](doc/index.md) and [spec/](spec/index.md) are what the last two commands write: the
module has a page beside the entities, the hierarchy and the block diagrams cross the
languages, and the requirements of the module (`// @req`) are verified by the VHDL
testbench (`--! @verifies`). A test fails when these files drift from what vfl writes.
