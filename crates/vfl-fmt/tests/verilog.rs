//! Verilog and SystemVerilog formatting: snapshots of whole files,
//! idempotency over the parser's test files, and the rules that differ
//! from VHDL.

use std::path::Path;

use vfl_config::{AlignConfig, AlignScope, Config, FormatConfig, Style};
use vfl_fmt::{FormatError, apply_edits, format_ranges_verilog, format_verilog};
use vfl_verilog_syntax::{Options, Standard};

fn options(path: &Path) -> Options<'static> {
    let standard = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(vfl_verilog_syntax::default_standard_for_extension)
        .unwrap_or_default();
    Options {
        standard,
        ..Options::default()
    }
}

/// Formats `text` and checks that formatting the result changes nothing.
fn fmt_with(text: &str, config: &FormatConfig) -> String {
    let options = Options::default();
    let out = format_verilog(text, config, &options).unwrap_or_else(|e| panic!("{e}"));
    let again = format_verilog(&out, config, &options).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(again, out, "formatting is not idempotent");
    out
}

fn fmt(text: &str) -> String {
    fmt_with(text, &legacy())
}

/// The defaults before block alignment (0.4): most tests show their own
/// option against them. `alignment_defaults` shows the current defaults.
fn legacy() -> FormatConfig {
    FormatConfig {
        indent: 2,
        align: AlignConfig {
            scope: AlignScope::Contiguous,
            semicolon: false,
            ..AlignConfig::default()
        },
        ..FormatConfig::default()
    }
}

/// A format config from the body of a `[format]` table, on top of
/// [`legacy`] unless it picks a style.
fn config(toml: &str) -> FormatConfig {
    let mut config = Config::from_toml_str(&format!("[format]\n{toml}"))
        .unwrap()
        .format;
    if !toml.contains("style") {
        let sets = |key: &str| toml.lines().any(|l| l.trim_start().starts_with(key));
        let legacy = legacy();
        if !sets("indent") {
            config.indent = legacy.indent;
        }
        if !sets("scope") {
            config.align.scope = legacy.align.scope;
        }
        if !sets("semicolon") {
            config.align.semicolon = legacy.align.semicolon;
        }
    }
    config
}

/// Each file in each style: the default one is the snapshot without a
/// name.
#[test]
fn snapshots() {
    insta::glob!("verilog_data/*.*v", |path| {
        let text = std::fs::read_to_string(path).unwrap();
        let options = options(path);
        for style in Style::ALL {
            let config = FormatConfig::preset(style);
            let out = format_verilog(&text, &config, &options).unwrap_or_else(|e| panic!("{e}"));
            let again = format_verilog(&out, &config, &options).unwrap();
            assert_eq!(again, out, "{} is not stable", style.name());
            match style {
                Style::Default => insta::assert_snapshot!(out),
                _ => insta::assert_snapshot!(style.name(), out),
            }
        }
    });
}

#[test]
fn parser_test_files_are_stable() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vfl-verilog-syntax/tests/data/ok");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for config in [
            FormatConfig::default(),
            legacy(),
            config("use_tabs = true\nindent = 4\nmax_width = 40"),
            config(
                "interface_list = \"preserve\"\nassociation_list = \"expand\"\nclose_paren = \"attached\"",
            ),
            config("[format.align]\nblock_boundary = \"never\""),
            config("style = \"leading-comma\""),
            config("style = \"leading-comma\"\nmax_width = 40\nassociation_list = \"preserve\""),
            config("style = \"compact\""),
        ] {
            let options = options(&path);
            let out = format_verilog(&text, &config, &options).unwrap_or_else(|e| panic!("{e}"));
            let again = format_verilog(&out, &config, &options).unwrap();
            assert_eq!(again, out, "{} is not stable", path.display());
        }
    }
}

#[test]
fn files_with_syntax_errors_are_not_formatted() {
    let result = format_verilog(
        "module m; assign a = ; endmodule",
        &FormatConfig::default(),
        &Options::default(),
    );
    assert!(matches!(result, Err(FormatError::Syntax(_))));
}

#[test]
fn spacing() {
    assert_eq!(
        fmt("module m;assign y=a?~b[3:0]:{2{c}}+f(d,-e)*x.y[i+:2];endmodule"),
        "module m;\n  assign y = a ? ~b[3:0] : {2{c}} + f(d, -e) * x.y[i+:2];\nendmodule\n"
    );
    // Expressions between brackets keep their spacing.
    assert_eq!(
        fmt("module m; logic [W-1:0] a; logic [W - 1:0] b; endmodule"),
        "module m;\n  logic [W-1:0]   a;\n  logic [W - 1:0] b;\nendmodule\n"
    );
    assert_eq!(
        fmt(
            "module m; always @(posedge clk) begin i++; x = '{default: 0}; y = int'(z); end endmodule"
        ),
        "module m;\n  always @(posedge clk) begin\n    i++;\n    x = '{default: 0};\n    y = int'(z);\n  end\nendmodule\n"
    );
}

#[test]
fn case_is_kept() {
    // Verilog is case sensitive: the case options do not apply.
    let config = config("keyword_case = \"upper\"\nidentifier_case = \"upper\"");
    assert_eq!(
        fmt_with("module Mod; wire aB; endmodule", &config),
        "module Mod;\n  wire aB;\nendmodule\n"
    );
}

#[test]
fn begin_stays_where_it_is_written() {
    assert_eq!(
        fmt("module m; always_comb if (a) begin x = 1; end else\nbegin x = 0; end endmodule"),
        "module m;\n  always_comb if (a) begin\n    x = 1;\n  end else\n  begin\n    x = 0;\n  end\nendmodule\n"
    );
    // A statement without `begin` keeps its line, or is a continuation.
    assert_eq!(
        fmt("module m; always @*\nif (a)\nx = 1;\nelse x = 0; endmodule"),
        "module m;\n  always @*\n    if (a)\n      x = 1;\n    else x = 0;\nendmodule\n"
    );
}

#[test]
fn ports_and_connections_line_up() {
    assert_eq!(
        fmt(
            "module m(input clk, rst, output logic [7:0] q, inout wire io);\nsub u(.clk(clk),\n.q(q));\nendmodule"
        ),
        "module m (\n  input              clk, rst,\n  output logic [7:0] q,\n  inout  wire        io\n);\n  sub u (\n    .clk(clk),\n    .q  (q)\n  );\nendmodule\n"
    );
}

#[test]
fn long_expressions_break_at_operators() {
    let text = "module m; assign y = (alpha_valid && beta_ready) || (gamma_valid && delta_ready) || epsilon; endmodule";
    assert_eq!(
        fmt_with(text, &config("max_width = 40")),
        "module m;\n  assign y = (alpha_valid && beta_ready) ||\n    (gamma_valid && delta_ready) ||\n    epsilon;\nendmodule\n"
    );
    assert_eq!(
        fmt_with(
            text,
            &config("max_width = 40\noperator_position = \"leading\"")
        ),
        "module m;\n  assign y = (alpha_valid && beta_ready)\n    || (gamma_valid && delta_ready)\n    || epsilon;\nendmodule\n"
    );
    assert_eq!(
        fmt_with(text, &config("max_width = 40\nbreak_expressions = false")),
        "module m;\n  assign y = (alpha_valid && beta_ready) || (gamma_valid && delta_ready) || epsilon;\nendmodule\n"
    );
    // The names of a declaration and the events of an event list.
    let text = "module m; wire first_long_name, second_long_name, third_long_name; always @(posedge clock_a or negedge reset_n or posedge other) x <= 1; endmodule";
    assert_eq!(
        fmt_with(text, &config("max_width = 40")),
        "module m;\n  wire first_long_name,\n    second_long_name,\n    third_long_name;\n  always @(posedge clock_a or\n    negedge reset_n or\n    posedge other) x <= 1;\nendmodule\n"
    );
}

#[test]
fn sets_and_indexes_break_last() {
    // The set of `inside` is a list.
    let text =
        "module m; assign y = value inside {first_value, second_value, third_value}; endmodule";
    assert_eq!(
        fmt_with(text, &config("max_width = 40")),
        "module m;\n  assign y = value inside {\n    first_value,\n    second_value,\n    third_value\n  };\nendmodule\n"
    );
    // An index breaks at its operators when nothing else on the line can.
    let text = "module m; assign y = memory[first_offset + second_offset] + other_value_x; assign z[first_offset + second_offset * third_offset] = a; endmodule";
    assert_eq!(
        fmt_with(text, &config("max_width = 50")),
        "module m;\n  assign y = memory[first_offset + second_offset] +\n    other_value_x;\n  assign z[first_offset +\n    second_offset * third_offset] = a;\nendmodule\n"
    );
}

#[test]
fn conditional_values_continue_under_the_first() {
    let text = "module m; assign y = sel_a ? value_a : sel_b ? value_b : value_c; endmodule";
    assert_eq!(
        fmt_with(text, &config("max_width = 30")),
        "module m;\n  assign y = sel_a ? value_a :\n             sel_b ? value_b :\n             value_c;\nendmodule\n"
    );
    assert_eq!(
        fmt_with(
            text,
            &config("max_width = 30\n[format.align]\nconditional_continuation = false")
        ),
        "module m;\n  assign y = sel_a ? value_a :\n    sel_b ? value_b :\n    value_c;\nendmodule\n"
    );
}

#[test]
fn braces_hold_lists() {
    let text = "module m;\nassign y = {a,\nb, c,\n   d};\nassign z = '{default: 0, first_member: 1, second_member: 2};\ntypedef enum logic [1:0] {IDLE_STATE, BUSY_STATE, DONE_STATE, FAIL_STATE} state_t;\nendmodule";
    // The line breaks written in a concatenation stay.
    assert_eq!(
        fmt(text),
        "module m;\n  assign y = {a,\n              b, c,\n              d};\n  assign z = '{default: 0, first_member: 1, second_member: 2};\n  typedef enum logic [1:0] {IDLE_STATE, BUSY_STATE, DONE_STATE, FAIL_STATE} state_t;\nendmodule\n"
    );
    assert_eq!(
        fmt_with(text, &config("max_width = 40")),
        "module m;\n  assign y = {a,\n              b, c,\n              d};\n  assign z = '{\n    default: 0,\n    first_member: 1,\n    second_member: 2\n  };\n  typedef enum logic [1:0] {\n    IDLE_STATE,\n    BUSY_STATE,\n    DONE_STATE,\n    FAIL_STATE\n  } state_t;\nendmodule\n"
    );
}

#[test]
fn values_in_braces_continue_under_the_first() {
    // After the first value on the line of the `{`; a line that continues
    // a value goes further in, and the values of a declaration follow its
    // name and `=` as they line up.
    let text = "module m;\nlogic d = 1;\nlogic [3:0] abc = {a,\nb +\nc};\nalways_comb begin\nif (x inside {A,\nB}) y = '{k: f(1,\n2),\ndefault: 0};\nz = {\na,\nb};\nend\nendmodule";
    assert_eq!(
        fmt(text),
        "module m;\n  logic       d   = 1;\n  logic [3:0] abc = {a,\n                     b +\n                       c};\n  always_comb begin\n    if (x inside {A,\n                  B}) y = '{k: f(1,\n      2),\n                            default: 0};\n    z = {\n      a,\n      b};\n  end\nendmodule\n"
    );
    // As conditional values, one level in without `conditional_continuation`.
    let text = "module m;\nassign z = {a,\n            b};\nendmodule";
    assert_eq!(
        fmt_with(
            text,
            &config("[format.align]\nconditional_continuation = false")
        ),
        "module m;\n  assign z = {a,\n    b};\nendmodule\n"
    );
    // A leading `,` goes under the `{`.
    assert_eq!(
        fmt_with(text, &config("association_separator = \"leading\"")),
        "module m;\n  assign z = {a\n             , b};\nendmodule\n"
    );
}

#[test]
fn headers_are_joined() {
    let text = "module m #(parameter W = 1)\n(input a, output b);\nsub #(.W(W))\nu (.a(a), .b(b));\nendmodule";
    assert_eq!(
        fmt(text),
        "module m #(\n  parameter W = 1\n) (\n  input  a,\n  output b\n);\n  sub #(\n    .W(W)\n  ) u (\n    .a(a),\n    .b(b)\n  );\nendmodule\n"
    );
    // One level for the ports, not one from the `)` before them.
    assert_eq!(
        fmt_with(text, &config("close_paren = \"attached\"")),
        "module m #(\n  parameter W = 1) (\n  input  a,\n  output b);\n  sub #(\n    .W(W)) u (\n    .a(a),\n    .b(b));\nendmodule\n"
    );
}

#[test]
fn connections_by_position_stay_on_their_lines() {
    let text = "module m;\nsub u (a, b, c);\nand g (y, a, b);\nsub #(1, 2) v (a,\nb, c);\nsub w (first_signal, second_signal, third_signal);\nendmodule";
    assert_eq!(
        fmt(text),
        "module m;\n  sub u (a, b, c);\n  and g (y, a, b);\n  sub #(1, 2) v (a,\n    b, c);\n  sub w (first_signal, second_signal, third_signal);\nendmodule\n"
    );
    assert_eq!(
        fmt_with(text, &config("max_width = 30")),
        "module m;\n  sub u (a, b, c);\n  and g (y, a, b);\n  sub #(1, 2) v (a,\n    b, c);\n  sub w (\n    first_signal,\n    second_signal,\n    third_signal\n  );\nendmodule\n"
    );
}

#[test]
fn long_lines_are_not_aligned() {
    let text = "module m;\nwire a;\nwire first_long_name, second_long_name, third_long_name_x;\nwire [1:0] b;\nassign a = 1;\nassign bb = first_long_name_____________________________;\nendmodule";
    let mut config = FormatConfig {
        max_width: 40,
        break_expressions: false,
        ..FormatConfig::default()
    };
    assert_eq!(
        fmt_with(text, &config),
        "module m;\n    wire       a;\n    wire first_long_name, second_long_name, third_long_name_x;\n    wire [1:0] b;\n    assign a = 1;\n    assign bb = first_long_name_____________________________;\nendmodule\n"
    );
    config.max_width = 120;
    assert_eq!(
        fmt_with(text, &config),
        "module m;\n    wire       a                                                   ;\n    wire       first_long_name, second_long_name, third_long_name_x;\n    wire [1:0] b                                                   ;\n    assign a  = 1                                           ;\n    assign bb = first_long_name_____________________________;\nendmodule\n"
    );
}

#[test]
fn alignment_stays_within_the_width() {
    // The third line would go past 40 columns with its name under the
    // others: they line up without it.
    let text = "module m;\nlogic a;\nlogic [LONG_WIDTH_NAME-1:0] bb;\nsome_long_type_name_t cccccccc = '0;\nendmodule";
    let mut config = FormatConfig {
        max_width: 40,
        ..FormatConfig::default()
    };
    assert_eq!(
        fmt_with(text, &config),
        "module m;\n    logic                       a      ;\n    logic [LONG_WIDTH_NAME-1:0] bb     ;\n    some_long_type_name_t cccccccc = '0;\nendmodule\n"
    );
    config.max_width = 120;
    assert_eq!(
        fmt_with(text, &config),
        "module m;\n    logic                       a            ;\n    logic [LONG_WIDTH_NAME-1:0] bb           ;\n    some_long_type_name_t       cccccccc = '0;\nendmodule\n"
    );
}

#[test]
fn blank_lines() {
    let text = "module m;\nimport p::*;\nparameter A = 1;\nwire a;\nwire b;\nalways @* begin\n\nx = 1;\n\nend\nalways @* y = 1;\nendmodule";
    let config = config(
        "[format.blank_lines]\nafter_begin = 0\nbefore_end = 0\nbefore_process = 1\nbetween_declaration_groups = 1",
    );
    assert_eq!(
        fmt_with(text, &config),
        "module m;\n  import p::*;\n\n  parameter A = 1;\n\n  wire a;\n  wire b;\n\n  always @* begin\n    x = 1;\n  end\n\n  always @* y = 1;\nendmodule\n"
    );
}

/// Found on ibex, cva6 and common_cells: the item before the comment was
/// not laid out with the line, which then kept its single blank line.
#[test]
fn blank_lines_are_the_same_for_a_range() {
    let text = "module m;\n  sub u (\n    .a(a)\n  );\n\n  // Multiplier\n\n  if (A == 1) begin : gen_a\n    assign a = 1;\n  end\nendmodule\n";
    let config = config("[format.blank_lines]\nbefore_process = 2");
    let whole = fmt_with(text, &config);
    assert_eq!(
        whole,
        "module m;\n  sub u (\n    .a(a)\n  );\n\n  // Multiplier\n\n\n  if (A == 1) begin : gen_a\n    assign a = 1;\n  end\nendmodule\n"
    );
    let at = text.find("if (A").unwrap();
    let edits = format_ranges_verilog(
        text,
        std::slice::from_ref(&(at..at)),
        &config,
        &options(Path::new("m.sv")),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(apply_edits(text, &edits), whole);
}

#[test]
fn end_labels() {
    let text = "module m;\nfunction f; f = 1; endfunction\nalways @* begin : blk x = 1; end\ninitial fork : frk join\nfor (genvar i = 0; i < 2; i++) begin : g end\nendmodule\npackage p; endpackage : p\n";
    let add = config("end_label = \"add\"");
    let added = fmt_with(text, &add);
    assert_eq!(
        added,
        "module m;\n  function f;\n    f = 1;\n  endfunction : f\n  always @* begin : blk\n    x = 1;\n  end : blk\n  initial fork : frk\n  join : frk\n  for (genvar i = 0; i < 2; i++) begin : g\n  end : g\nendmodule : m\npackage p;\nendpackage : p\n"
    );
    assert_eq!(
        fmt_with(&added, &config("end_label = \"remove\"")),
        "module m;\n  function f;\n    f = 1;\n  endfunction\n  always @* begin : blk\n    x = 1;\n  end\n  initial fork : frk\n  join\n  for (genvar i = 0; i < 2; i++) begin : g\n  end\nendmodule\npackage p;\nendpackage\n"
    );
    assert_eq!(
        fmt_with(
            text,
            &config("end_label = \"add\"\nspace_before_label_colon = false")
        ),
        "module m;\n  function f;\n    f = 1;\n  endfunction: f\n  always @* begin: blk\n    x = 1;\n  end: blk\n  initial fork: frk\n  join: frk\n  for (genvar i = 0; i < 2; i++) begin: g\n  end: g\nendmodule: m\npackage p;\nendpackage: p\n"
    );
    // Verilog has no names after `end`.
    let verilog = Options {
        standard: Standard::Verilog2005,
        ..Options::default()
    };
    assert_eq!(
        format_verilog("module m;\nendmodule\n", &add, &verilog).unwrap(),
        "module m;\nendmodule\n"
    );
    // The name is another one when `A` is not defined.
    let text =
        "module m;\n`ifdef A\nfunction f;\n`else\nfunction g;\n`endif\nendfunction\nendmodule\n";
    assert_eq!(
        fmt_with(text, &add),
        "module m;\n`ifdef A\n  function f;\n`else\n  function g;\n`endif\n  endfunction\nendmodule : m\n"
    );
}

#[test]
fn case_items_break() {
    let text = "module m; always @* case (s) 0: x = 1; 1: begin x = 2; end default: x = 0; endcase endmodule";
    assert_eq!(
        fmt(text),
        "module m;\n  always @* case (s)\n    0: x = 1;\n    1: begin\n      x = 2;\n    end\n    default: x = 0;\n  endcase\nendmodule\n"
    );
    assert_eq!(
        fmt_with(text, &config("case_alternative = \"break\"")),
        "module m;\n  always @* case (s)\n    0:\n      x = 1;\n    1: begin\n      x = 2;\n    end\n    default:\n      x = 0;\n  endcase\nendmodule\n"
    );
}

#[test]
fn begin_and_else_go_where_asked() {
    let text = "module m; always @* begin if (a) begin x = 1; end else begin x = 0; end end\nalways @*\nbegin\nif (a)\nbegin x = 1; end\nelse\nbegin x = 0; end\nend\nalways @* // c\nbegin end\nendmodule";
    // After a comment, `begin` stays on its line.
    assert_eq!(
        fmt_with(
            text,
            &config("[format.verilog]\nbegin = \"same-line\"\nelse = \"same-line\"")
        ),
        "module m;\n  always @* begin\n    if (a) begin\n      x = 1;\n    end else begin\n      x = 0;\n    end\n  end\n  always @* begin\n    if (a) begin\n      x = 1;\n    end else begin\n      x = 0;\n    end\n  end\n  always @* // c\n  begin\n  end\nendmodule\n"
    );
    assert_eq!(
        fmt_with(
            text,
            &config("[format.verilog]\nbegin = \"own-line\"\nelse = \"own-line\"")
        ),
        "module m;\n  always @*\n  begin\n    if (a)\n    begin\n      x = 1;\n    end\n    else\n    begin\n      x = 0;\n    end\n  end\n  always @*\n  begin\n    if (a)\n    begin\n      x = 1;\n    end\n    else\n    begin\n      x = 0;\n    end\n  end\n  always @* // c\n  begin\n  end\nendmodule\n"
    );
}

#[test]
fn constructs_kept_as_written_move_as_one_piece() {
    let text = "module m;\n      specify\n        (a => b) = 1;\n          // c\n      endspecify\nendmodule\n";
    assert_eq!(
        fmt(text),
        "module m;\n  specify\n    (a => b) = 1;\n      // c\n  endspecify\nendmodule\n"
    );
}

/// Ports, items and whole statements that are not compiled are formatted;
/// half a statement is only moved, and lines after `vfl: off` stay.
const NOT_COMPILED: &str = "module m (\ninput a,\n`ifdef X\n      input   b,\n   input [1:0]  c,\n`endif\ninput d);\n`ifdef X\n    wire   a;\n      assign a=1;\n`else\n  wire b;\n`endif\nalways @* begin\n`ifdef X\n  if (a)\n      x = 1;\n  else\n`endif\n   x = 0;\nend\n`ifdef X\n// vfl: off\n   wire   c;\n`endif\nendmodule\n";

#[test]
fn code_that_is_not_compiled_is_formatted() {
    assert_eq!(
        fmt(NOT_COMPILED),
        "module m (\n  input a,\n`ifdef X\n  input       b,\n  input [1:0] c,\n`endif\n  input d\n);\n`ifdef X\n  wire a;\n  assign a = 1;\n`else\n  wire b;\n`endif\n  always @* begin\n`ifdef X\n    if (a)\n        x = 1;\n    else\n`endif\n    x = 0;\n  end\n`ifdef X\n// vfl: off\n   wire   c;\n`endif\nendmodule\n"
    );
    assert_eq!(
        fmt_with(NOT_COMPILED, &config("style = \"leading-comma\"")),
        "module m (\n    input a,\n`ifdef X\n    input       b\n  , input [1:0] c,\n`endif\n    input d\n);\n`ifdef X\n    wire a;\n    assign a = 1;\n`else\n    wire b;\n`endif\n    always @* begin\n`ifdef X\n        if (a)\n            x = 1;\n        else\n`endif\n        x = 0;\n    end\n`ifdef X\n// vfl: off\n   wire   c;\n`endif\nendmodule\n"
    );
}

/// Half a statement goes where the branch compiled instead of it is, or
/// where the code after `` `endif `` tells with the blocks and parentheses
/// it leaves open or closes: it stayed one level off when it came second.
#[test]
fn half_statements_not_compiled_go_with_the_other_branch() {
    let text = "module m;\n`ifndef SYNC\n  always @(posedge clk or negedge rst_n) begin\n`else\n  always @(posedge clk) begin\n`endif\n    q <= d;\n  end\n  always @* begin\n    if (a) begin\n      x = 1;\n`ifndef ALT\n    end else if (b) begin\n`else\n    end else if (c) begin\n`endif\n      x = 2;\n    end\n  end\n  sub u (\n    .a(a),\n`ifndef ALT\n    .b(b)\n  );\n`else\n    .b(c));\n`endif\nendmodule\n";
    assert_eq!(fmt(text), text);
    // The same with the first branch not compiled.
    let text = text.replace("`ifndef", "`ifdef");
    let text = text.replace(
        "    .b(b)\n  );\n`else\n    .b(c));",
        "    .b(b));\n`else\n    .b(c)\n  );",
    );
    assert_eq!(fmt(&text), text);
    // Moved, each branch goes back.
    let moved = text.replace(
        "\n  always @(posedge clk) begin",
        "\n       always @(posedge clk) begin",
    );
    let moved = moved.replace("\n    end else if (b) begin", "\nend else if (b) begin");
    assert_eq!(fmt(&moved), text);
}

/// Members of an enumeration, arguments, values in braces, the ports of a
/// function and the items of a generate `case` are formatted too, and
/// branches inside branches.
#[test]
fn lists_not_compiled_are_formatted() {
    let text = "module m;\ntypedef enum {\nA,\n`ifdef X\n      B   = 2,\n   C,\n`endif\nD\n} e_t;\nfunction int f(\ninput int a,\n`ifdef X\n      input   int   b,\n`endif\ninput int c);\nreturn a;\nendfunction\ninitial begin\nfoo(a,\n`ifdef X\n      b+1,\n`endif\nc);\nx = {a,\n`ifdef X\n      b+1,\n`endif\nc};\ny = '{\n`ifdef X\n      b   :   1,\n`endif\nc: 2};\nend\ncase (W)\n`ifdef X\n  1:   assign   a=1;\n`endif\ndefault: assign a = 0;\nendcase\n`ifdef A\n`ifdef B\n`ifdef C\n   wire   x;\n`endif\n`endif\n`endif\nendmodule\n";
    assert_eq!(
        fmt(text),
        "module m;\n  typedef enum {\n    A,\n`ifdef X\n    B = 2,\n    C,\n`endif\n    D\n  } e_t;\n  function int f(\n    input int a,\n`ifdef X\n    input int b,\n`endif\n    input int c);\n    return a;\n  endfunction\n  initial begin\n    foo(a,\n`ifdef X\n      b + 1,\n`endif\n      c);\n    x = {a,\n`ifdef X\n         b + 1,\n`endif\n         c};\n    y = '{\n`ifdef X\n      b: 1,\n`endif\n      c: 2};\n  end\n  case (W)\n`ifdef X\n    1: assign a = 1;\n`endif\n    default: assign a = 0;\n  endcase\n`ifdef A\n`ifdef B\n`ifdef C\n  wire x;\n`endif\n`endif\n`endif\nendmodule\n"
    );
}

/// Code that is not compiled is formatted with the lines selected in it,
/// not for being next to them: a `;` typed after a long branch laid it
/// out again, and the edit replaced all of it.
#[test]
fn code_not_compiled_is_formatted_when_selected() {
    let text =
        "module m;\n`ifdef X\n   wire   a;\n`endif\nassign  b=1;\n\n  wire   c;\nendmodule\n";
    assert_eq!(
        fmt_line(text, text.find("assign").unwrap()),
        "module m;\n`ifdef X\n   wire   a;\n`endif\n  assign b = 1;\n\n  wire   c;\nendmodule\n"
    );
    // With the code after it, which tells where it goes.
    assert_eq!(
        fmt_line(text, text.find("wire   a").unwrap()),
        "module m;\n`ifdef X\n  wire a;\n`endif\n  assign b = 1;\n\n  wire   c;\nendmodule\n"
    );
    // The lines that line up with the one selected are on both sides of
    // the branch: it stays between two edits.
    let text =
        "module m;\nassign  a=1;\n`ifdef X\n   wire   a;\n`endif\nassign  bb=1;\nendmodule\n";
    let at = text.find("assign  bb").unwrap();
    let edits = format_ranges_verilog(
        text,
        std::slice::from_ref(&(at..at)),
        &legacy(),
        &Options::default(),
    )
    .unwrap();
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert_eq!(
        apply_edits(text, &edits),
        "module m;\n  assign a  = 1;\n`ifdef X\n   wire   a;\n`endif\n  assign bb = 1;\nendmodule\n"
    );
    // On typing, not a branch longer than a block laid out then.
    let long = format!(
        "module m;\n`ifdef X\n{}`endif\nendmodule\n",
        "   wire   a;\n".repeat(2000)
    );
    let cursor = long.find(";\n   wire").unwrap() + 1;
    let typed = |text: &str, cursor| {
        vfl_fmt::format_typed_verilog(text, cursor, ';', &legacy(), &Options::default()).unwrap()
    };
    assert!(typed(&long, cursor).is_empty());
    let short = "module m;\n`ifdef X\n   wire   a;\n`endif\nendmodule\n";
    assert_eq!(typed(short, short.find(";\n`endif").unwrap() + 1).len(), 1);
}

#[test]
fn a_range_in_code_that_is_not_compiled() {
    let at = NOT_COMPILED.find("assign a=1").unwrap();
    assert_eq!(
        fmt_line(NOT_COMPILED, at),
        "module m (\ninput a,\n`ifdef X\n      input   b,\n   input [1:0]  c,\n`endif\ninput d);\n`ifdef X\n  wire a;\n  assign a = 1;\n`else\n  wire b;\n`endif\nalways @* begin\n`ifdef X\n  if (a)\n      x = 1;\n  else\n`endif\n   x = 0;\nend\n`ifdef X\n// vfl: off\n   wire   c;\n`endif\nendmodule\n"
    );
}

#[test]
fn a_separator_after_a_directive_starts_its_line() {
    let text = "module m (\ninput a\n`ifdef X\n, input b\n`endif\n, input c\n);\nsub u (.a(a)\n`ifdef X\n, .b(b)\n`endif\n);\nendmodule\n";
    assert_eq!(
        fmt(text),
        "module m (\n  input   a\n`ifdef X\n  , input b\n`endif\n  , input c\n);\n  sub u (\n    .a(a)\n`ifdef X\n    , .b(b)\n`endif\n  );\nendmodule\n"
    );
}

#[test]
fn directives_keep_their_indentation() {
    let text = "module m;\n  `ifndef X\n  wire b;\n  `endif\n`define Y 1\nendmodule\n";
    assert_eq!(fmt(text), text);
}

#[test]
fn escaped_identifiers_end_at_white_space() {
    assert_eq!(
        fmt("module m; wire \\a+b ; assign \\a+b = 1; endmodule"),
        "module m;\n  wire \\a+b ;\n  assign \\a+b = 1;\nendmodule\n"
    );
}

#[test]
fn regions_can_be_left_alone() {
    let text = "module m;\n  // vfl: off\nassign   a=b;\n  // vfl: on\nendmodule\n";
    assert_eq!(fmt(text), text);
}

#[test]
fn ranges() {
    let text = "module m;\nassign a=b;\nassign c=d;\n\nassign e=f;\nendmodule\n";
    let at = text.find("assign c").unwrap();
    let edits = |config: &FormatConfig| {
        let edits = format_ranges_verilog(
            text,
            std::slice::from_ref(&(at..at)),
            config,
            &Options {
                standard: Standard::Sv2017,
                ..Options::default()
            },
        )
        .unwrap();
        apply_edits(text, &edits)
    };
    assert_eq!(
        edits(&legacy()),
        "module m;\n  assign a = b;\n  assign c = d;\n\nassign e=f;\nendmodule\n"
    );
    // The `=` of the whole module line up.
    assert_eq!(
        edits(&FormatConfig::default()),
        "module m;\n    assign a = b;\n    assign c = d;\n\n    assign e = f;\nendmodule\n"
    );
}

#[test]
fn a_backslash_before_blanks_stays_one_line() {
    // Without its blanks, the `\` would continue the macro on the next line.
    let text = "`define A x \\  \nmodule m; endmodule\n";
    assert_eq!(fmt(text), "`define A x \\  \nmodule m;\nendmodule\n");
}

#[test]
fn comments_after_directives_stay_on_their_line() {
    let text = "`ifndef Q // guard\n`define A 1 // one\nmodule m; endmodule\n`endif // Q\n";
    assert_eq!(
        fmt(text),
        "`ifndef Q // guard\n`define A 1 // one\nmodule m;\nendmodule\n`endif // Q\n"
    );
    // A `\` right before a comment ends the macro there.
    assert_eq!(
        fmt("`define A 1 \\// c\nmodule m; endmodule\n"),
        "`define A 1 \\ // c\nmodule m;\nendmodule\n"
    );
}

#[test]
fn operators_written_apart_stay_apart() {
    assert_eq!(
        fmt("module m; assign a = - -b; assign c = ~ &d; endmodule"),
        "module m;\n  assign a = - -b;\n  assign c = ~ &d;\nendmodule\n"
    );
}

#[test]
fn leading_separators() {
    let text =
        "module m (input a, // first\n  output b);\n  sub u (.x(a),\n    .y(b));\nendmodule\n";
    assert_eq!(
        fmt_with(text, &config("style = \"leading-comma\"")),
        "module m (\n    input  a // first\n  , output b\n);\n    sub u (\n        .x(a)\n      , .y(b)\n    );\nendmodule\n"
    );
}

#[test]
fn leading_separators_keep_empty_arguments_together() {
    let text = "module m;\n  initial x = create(\"a_long_name_for_this_component\",, get_full_name());\nendmodule\n";
    let out = fmt_with(text, &config("style = \"leading-comma\"\nmax_width = 40"));
    assert!(out.contains(",, get_full_name()"), "{out}");
}

/// Found by the corpus (cva6): an empty argument of a broken-up call went to
/// a line of its own, and back on the line before the second time.
#[test]
fn trailing_separators_keep_empty_arguments_together() {
    let text = "module m;\n  initial x = create(\"a_long_name_for_this_component\",, get_full_name());\nendmodule\n";
    let out = fmt_with(text, &config("max_width = 40"));
    assert!(out.contains("component\",,\n"), "{out}");
}

/// Found by the `format_verilog` fuzz target: a `\` before a lone CR read as
/// CR LF once the formatter put a newline after it.
#[test]
fn a_continuation_before_a_lone_cr() {
    assert_eq!(fmt("`define W \\\r"), fmt("`define W \\\n"));
    let text = "`define F(q) \\\r\r\rmodule m; endmodule\n";
    assert_eq!(fmt(text), fmt(&text.replace('\r', "\n")));
}

/// Found by the `format_verilog` fuzz target: the line break after an empty
/// first element went to the `)`, and back the second time.
#[test]
fn an_empty_first_element_stays_after_its_paren() {
    let text = "module top;\n  counter #(, .W(1)) u0 (.clk(clk), .q(q));\nendmodule\n";
    let out = fmt_with(
        text,
        &config("association_list = \"expand\"\nclose_paren = \"attached\""),
    );
    assert!(out.contains("#(\n    ,\n    .W(1)) u0 ("), "{out}");
    let out = fmt_with(text, &config("association_list = \"expand\""));
    assert!(out.contains("#(\n    ,\n    .W(1)\n  ) u0 ("), "{out}");
}

/// Found by the `format_verilog` fuzz target: range formatting cut a
/// directive continued by a `\` at the end of the file before its line
/// break.
#[test]
fn a_range_ending_in_a_continued_directive() {
    let text = "`x`define F s\\\n";
    let options = Options::default();
    let edits =
        format_ranges_verilog(text, std::slice::from_ref(&(0..0)), &legacy(), &options).unwrap();
    let ranged = apply_edits(text, &edits);
    assert_eq!(ranged, "`x\n  `define F s\\\n");
    assert_eq!(
        format_verilog(&ranged, &legacy(), &options).unwrap(),
        fmt(text)
    );
}

/// `text` after formatting the line at byte `at` alone.
fn fmt_line(text: &str, at: usize) -> String {
    let edits = format_ranges_verilog(
        text,
        std::slice::from_ref(&(at..at)),
        &legacy(),
        &Options::default(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    apply_edits(text, &edits)
}

/// Found by the `format_verilog` fuzz target: code that is not compiled lost
/// its trailing blanks, all of it when it was nothing else, and range
/// formatting then lexed it differently.
#[test]
fn code_not_compiled_keeps_its_blanks() {
    let text = "module m;\n`ifdef B `endif\nendmodule\n";
    assert_eq!(fmt(text), text);
    let text = "module m;\n`ifdef B ;\u{a0}`endif\nendmodule\n";
    assert_eq!(fmt(text), text);
    assert_eq!(fmt_line(text, 10), text);
}

/// Found by the `format_verilog` fuzz target: a directive right after an
/// `` `ifdef `` whose branch is not compiled went to a line of its own,
/// which made the line break code that is not compiled.
#[test]
fn a_directive_closing_an_empty_branch_stays_on_its_line() {
    assert_eq!(
        fmt("module m;\n`ifdef e`endif\nendmodule"),
        "module m;\n`ifdef e`endif\nendmodule\n"
    );
    assert_eq!(fmt("`ifdef S`elsif i`endif"), "`ifdef S`elsif i`endif\n");
    assert_eq!(
        fmt("module a;\n`ifdef O`else initial;\n`endif\nendmodule"),
        "module a;\n`ifdef O`else\n  initial;\n`endif\nendmodule\n"
    );
}

/// Found by the `format_verilog` fuzz target: a comment in a macro body
/// ending in `\` and blanks continued the macro once a line break followed
/// it, and one ending in `\` and a form feed did once the form feed was
/// trimmed.
#[test]
fn a_comment_ending_in_a_backslash_and_blanks_in_a_define() {
    let options = Options::default();
    for text in ["`define F//\\ ", "`define F//\\\t"] {
        let result = format_verilog(text, &legacy(), &options);
        assert!(matches!(result, Err(FormatError::Syntax(_))), "{result:?}");
    }
    let text = "`define A//\\\x0c\nwire b;\n";
    assert_eq!(fmt(text), text);
}

/// Found by the `format_verilog` fuzz target: a branch that is not compiled
/// was skipped reading `"""` as three quotes, and its lines lexed alone for
/// range formatting as a string: a directive after it ended the branch in
/// one and was in a string in the other.
#[test]
fn a_triple_quoted_string_in_a_branch_not_compiled() {
    let text = "`ifndef S\n`elsif s \"\"\"a\"b\"\"\" `endif\nmodule m;\nendmodule\n";
    assert_eq!(fmt(text), text);
    assert_eq!(fmt_line(text, 10), text);
    let text = "`ifndef S\n`elsif s \"\"\"\"`endif`A";
    let result = format_verilog(text, &legacy(), &Options::default());
    assert!(matches!(result, Err(FormatError::Syntax(_))), "{result:?}");
}

/// Found by the `format_verilog` fuzz target: the space after a `'` was
/// dropped, and `' da` became the based number `'da`.
#[test]
fn a_tick_keeps_its_space_before_a_base() {
    let text = "module m;\n  initial assert (p with {' da});\nendmodule\n";
    assert_eq!(fmt(text), text);
}

/// Found by the `format_verilog` fuzz target: range formatting dropped the
/// only CR LF of a file that mixes CR LF and LF, which was then formatted
/// with LF rather than CR LF.
#[test]
fn a_range_in_a_file_mixing_line_endings() {
    let text = "//\n\n\r\n`t";
    assert_eq!(fmt(&fmt_line(text, 0)), fmt(text));
}

/// Found by the `format_verilog` fuzz target: `'1b` in a constraint lexes
/// as `'`, `1` and `b`, and a space before the `b` made `'1` one token.
#[test]
fn a_number_stays_glued_to_the_name_after_it() {
    let text = "module tb;\n  initial assert (p.randomize() with { d < 1'1b; });\nendmodule\n";
    let out = fmt(text);
    assert!(out.contains("1'1b"), "{out}");
    assert_eq!(fmt(&out), out);
}

#[test]
fn a_number_with_a_macro_for_its_size_or_digits_stays_joined() {
    let text = "module m;\n  assign a = `W'd1;\n  assign b = 8'h`VALUE;\nendmodule\n";
    assert_eq!(fmt(text), text);
}

#[test]
fn a_macro_stays_apart_from_the_next_token() {
    // Found by the format_verilog fuzz target: `` `OP x `` became `` `OPx ``.
    let source = "`define OP -\nmodule m;\n  assign d = `OP x;\n  assign e = 3 `OP 4;\nendmodule\n";
    let out = vfl_fmt::format_verilog(source, &Default::default(), &Default::default()).unwrap();
    assert!(out.contains("`OP x") && out.contains("3 `OP 4"), "{out}");
}

/// A file that holds a piece of the code of the file that includes it is
/// left as it is; a file with an error is not formatted.
#[test]
fn a_piece_of_another_file_is_left_as_it_is() {
    let config = FormatConfig::default();
    let options = Options::default();
    for piece in [
        "// names\nIDLE,\n   BUSY,\n",
        "\u{feff}2'd0:   q = a;\r\ndefault: q = b;\r\n",
        "input logic a,\n  output logic y\n",
    ] {
        assert_eq!(format_verilog(piece, &config, &options).unwrap(), piece);
        let whole = 0..piece.len();
        let edits = format_ranges_verilog(piece, std::slice::from_ref(&whole), &config, &options);
        assert!(edits.unwrap().is_empty());
    }
    for broken in ["IDLE,\nBUSY, 3 +\n", "module m;\n  assign = ;\nendmodule\n"] {
        let result = format_verilog(broken, &config, &options);
        assert!(matches!(result, Err(FormatError::Syntax(_))), "{broken}");
    }
}

/// An `else if` chain and a `? :` chain nest in the tree one level a
/// branch, and are laid out like short ones.
#[test]
fn long_chains_are_formatted() {
    let n = 1100;
    let branches: String = (1..n)
        .map(|i| format!("    else if (a == {i}) b = {i};\n"))
        .collect();
    let conditions: String = (1..n).map(|i| format!("(a == {i}) ? {i} :\n")).collect();
    let text = format!(
        "module m;\n  always_comb begin\n    if (a == 0) b = 0;\n{branches}    else b = 1;\n  \
         end\n  assign c = {conditions}0;\nendmodule\n"
    );
    let out = fmt(&text);
    assert!(out.contains("\n    else if (a == 1099) b = 1099;\n    else b = 1;\n"));
}
