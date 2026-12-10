# Verilog and SystemVerilog

```toml
[verilog]
mode = "full"

[lint.rules]
"verilog/case-default" = "warn"
"verilog/blocking-in-clocked" = "error"
"naming/module" = { case = "snake" }
"naming/parameter" = { case = "upper" }
```

vfl lints Verilog and SystemVerilog files only with `[verilog] mode = "full"`; by default
it reads them just for the modules VHDL instantiates. The presets and `[lint.rules]` work
as for VHDL: the `verilog/*` rules are for these files alone, and the `sema/*`, `style/*`
and `naming/*` rules that have a meaning in Verilog apply to them too (`vfl rules` marks
them, and [lints.md](../../../docs/lints.md#verilog-and-systemverilog) says what each
reports there). `naming/module`, `naming/parameter` and `naming/task` name what VHDL does
not have; a `localparam` follows `naming/constant`, a net or variable `naming/signal`.

```sh
vfl lint before.sv   # the findings are in findings.txt
```

`after.sv` is fixed by hand: the names follow the conventions, the `case` has a `default`
(which also removes the latch), the register is assigned with `<=` and `ready` is a port.
Two findings are intended and silenced where they are, with the comments of
[05-suppressions](../05-suppressions) written the Verilog way:

- `// vfl-ignore rule-id` at the end of a line, or on the line above;
- `// vfl-ignore-file rule-id` for the whole file;
- another `//` comment after the ids says why.

`vfl lint after.sv` reports nothing. With `verilator_pragmas = true` under `[verilog]`,
`// verilator lint_off CODE` comments silence the matching rules as well.
