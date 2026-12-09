# Verilog: `begin`, `else` and code that is not compiled

```toml
[verilog]
mode = "full"

[format.verilog]
begin = "same-line"
else = "same-line"

[format]
end_label = "add"
```

- `[format.verilog]` holds the settings that only Verilog and SystemVerilog files have.
  `begin = "same-line"` writes `if (x) begin`, `"own-line"` puts `begin` on the next line;
  `else` does the same for an `else` that follows `end`. Both keep what is written by
  default (`"preserve"`).
- `end_label = "add"` repeats the name of a module, function, task or named block after
  its end (`endmodule : shifter`, `end : p_shift`) in SystemVerilog files. Verilog has no
  such names: `.v` files are left alone.
- Values in braces written after the `{` (`{stage,`) have the lines after them start
  under the first value, as the values of `?:` do
  (`[format.align] conditional_continuation`).
- Code in an `` `ifdef `` branch that is not compiled (`SIMULATION` is not defined here) is
  formatted like the code around it when it reads as whole items, statements or elements
  of a list. Directives keep their column.

```sh
vfl fmt before.sv   # compare with after.sv
```
