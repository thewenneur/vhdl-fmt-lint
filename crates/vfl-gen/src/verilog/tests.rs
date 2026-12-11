use super::*;
use crate::{Kind, default_language, generate, testbench_path};
use vfl_verilog_syntax::Standard;

/// The format defaults before block alignment, as the VHDL tests have.
fn legacy() -> Config {
    let mut config = Config::default();
    config.format.indent = 2;
    config.format.align.scope = vfl_config::AlignScope::Contiguous;
    config.format.align.semicolon = false;
    config
}

const COUNTER: &str = "\
module counter #(
  parameter WIDTH = 8,
  parameter [7:0] STEP = 8'h01
) (
  input  wire             clk,
  input  wire             rst_n,
  input  wire             en,
  output reg  [WIDTH-1:0] q
);
  always @(posedge clk or negedge rst_n)
    if (!rst_n) q <= 0;
    else if (en) q <= q + STEP;
endmodule
";

/// The module `name` of `text`, a file at `path`.
fn module(text: &str, path: &str, name: &str) -> Found {
    let sv = path.ends_with(".sv");
    let standard = if sv {
        Standard::Sv2017
    } else {
        Standard::Verilog2005
    };
    let parse = vfl_verilog_syntax::parse(text, standard);
    let modules = summary::modules_of(&parse);
    let source = VerilogSource {
        path: Path::new(path),
        modules: &modules,
        parse: &parse,
        libraries: Vec::new(),
        sv,
    };
    let mut found = find_modules(&[source], Some(name));
    assert_eq!(found.len(), 1, "{name} in {text}");
    found.pop().unwrap()
}

/// The entity of `text`, having learned from its architectures.
fn entity(text: &str) -> Found {
    let root = vfl_syntax::parse(text, vfl_syntax::Standard::Vhdl2008).syntax();
    let source = crate::Source {
        path: Path::new("rtl/e.vhd"),
        root,
        libraries: Vec::new(),
    };
    crate::find_entities(&[source], Some("e")).pop().unwrap()
}

#[test]
fn a_module_is_found_as_vhdl_names_it() {
    let found = module(COUNTER, "rtl/counter.v", "work.COUNTER");
    assert_eq!(found.language, Language::Verilog);
    assert_eq!(found.entity.library, "work");
    let generics: Vec<_> = (found.entity.generics.iter())
        .map(|g| (&*g.name, &g.kind, g.default.as_deref()))
        .collect();
    let integer = GenericKind::Constant {
        subtype: "integer".into(),
    };
    assert_eq!(
        generics,
        [
            ("WIDTH", &integer, Some("8")),
            ("STEP", &integer, Some("1"))
        ]
    );
    let ports: Vec<_> = (found.entity.ports.iter())
        .map(|p| (&*p.name, p.mode, &*p.subtype))
        .collect();
    assert_eq!(
        ports,
        [
            ("clk", Mode::In, "std_logic"),
            ("rst_n", Mode::In, "std_logic"),
            ("en", Mode::In, "std_logic"),
            ("q", Mode::Out, "std_logic_vector(WIDTH-1 downto 0)"),
        ]
    );
    // Listing the modules reads no tree.
    let parse = vfl_verilog_syntax::parse(COUNTER, Standard::Verilog2005);
    let modules = summary::modules_of(&parse);
    let source = VerilogSource {
        path: Path::new("counter.v"),
        modules: &modules,
        parse: &parse,
        libraries: vec!["lib".into(), "other".into()],
        sv: false,
    };
    let all = find_modules(std::slice::from_ref(&source), None);
    let libraries: Vec<_> = all.iter().map(|f| &*f.entity.library).collect();
    assert_eq!(libraries, ["lib", "other"]);
    assert!(find_modules(std::slice::from_ref(&source), Some("work.counter")).is_empty());
    assert_eq!(find_modules(&[source], Some("other.counter")).len(), 1);
}

#[test]
fn component_and_vhdl_instance_of_a_module() {
    let found = module(COUNTER, "rtl/counter.v", "counter");
    let config = legacy();
    assert_eq!(default_language(&found, Kind::Component), Language::Vhdl);
    assert_eq!(
        generate(&found, Kind::Component, Language::Vhdl, &config).unwrap(),
        "\
component counter is
  generic (
    WIDTH : integer := 8;
    STEP  : integer := 1
  );
  port (
    clk   : in  std_logic;
    rst_n : in  std_logic;
    en    : in  std_logic;
    q     : out std_logic_vector(WIDTH - 1 downto 0)
  );
end component counter;
"
    );
    assert_eq!(
        generate(&found, Kind::Instance, Language::Vhdl, &config).unwrap(),
        "\
u_counter : entity work.counter
  generic map (
    WIDTH => WIDTH,
    STEP  => STEP
  )
  port map (
    clk   => clk,
    rst_n => rst_n,
    en    => en,
    q     => q
  );
"
    );
    assert_eq!(
        generate(&found, Kind::ComponentInstance, Language::Vhdl, &config).unwrap(),
        "\
u_counter : counter
  generic map (
    WIDTH => WIDTH,
    STEP  => STEP
  )
  port map (
    clk   => clk,
    rst_n => rst_n,
    en    => en,
    q     => q
  );
"
    );
    // A component is VHDL.
    let error = generate(&found, Kind::Component, Language::Verilog, &config).unwrap_err();
    assert_eq!(error, GenerateError::NotVhdl(Kind::Component));
    assert_eq!(
        error.to_string(),
        "a component declaration is VHDL code: it has no Verilog form"
    );
}

#[test]
fn verilog_instance_of_a_module() {
    let found = module(COUNTER, "rtl/counter.v", "counter");
    assert_eq!(default_language(&found, Kind::Instance), Language::Verilog);
    assert_eq!(
        generate(&found, Kind::Instance, Language::Verilog, &legacy()).unwrap(),
        "\
counter #(
  .WIDTH(WIDTH),
  .STEP (STEP)
) u_counter (
  .clk  (clk),
  .rst_n(rst_n),
  .en   (en),
  .q    (q)
);
"
    );
    let mut config = legacy();
    config.format.indent = 4;
    config.generate.instance_label = "i_{entity}".into();
    let out = generate(&found, Kind::Instance, Language::Verilog, &config).unwrap();
    assert!(out.starts_with("counter #(\n    .WIDTH(WIDTH),"), "{out}");
    assert!(out.contains(") i_counter (\n"), "{out}");
    // No parameters, no ports.
    let empty = module("module top; endmodule\n", "top.v", "top");
    assert_eq!(
        generate(&empty, Kind::Instance, Language::Verilog, &legacy()).unwrap(),
        "top u_top ();\n"
    );
}

#[test]
fn verilog_testbench_drives_clock_and_reset() {
    let found = module(COUNTER, "rtl/counter.v", "counter");
    let config = legacy();
    assert_eq!(default_language(&found, Kind::Testbench), Language::Verilog);
    assert_eq!(
        testbench_path(&found, Language::Verilog, &config.generate),
        Path::new("rtl/counter_tb.v")
    );
    assert_eq!(
        generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap(),
        "\
`timescale 1ns / 1ps

module counter_tb;

  localparam       WIDTH = 8;
  localparam [7:0] STEP  = 8'h01;

  localparam real CLK_PERIOD = 10.0;

  reg              clk   = 1'b0;
  reg              rst_n = 1'b0;
  reg              en    = 1'b0;
  wire [WIDTH-1:0] q;

  counter #(
    .WIDTH(WIDTH),
    .STEP (STEP)
  ) dut (
    .clk  (clk),
    .rst_n(rst_n),
    .en   (en),
    .q    (q)
  );

  always #(CLK_PERIOD / 2.0) clk = ~clk;

  initial begin : reset_gen
    rst_n = 1'b0;
    repeat (5) @(posedge clk);
    rst_n = 1'b1;
  end

  initial begin : stimulus
    wait (rst_n == 1'b1);

    // TODO: drive the inputs and check the outputs.
    en = 1'b0;
    repeat (100) @(posedge clk);

    $display(\"counter_tb: done\");
    $stop;
  end

endmodule
"
    );
    // In another language, the file has that language's extension.
    assert_eq!(
        testbench_path(&found, Language::SystemVerilog, &config.generate),
        Path::new("rtl/counter_tb.sv")
    );
    assert_eq!(
        testbench_path(&found, Language::Vhdl, &config.generate),
        Path::new("rtl/counter_tb.vhd")
    );
    let sv = generate(&found, Kind::Testbench, Language::SystemVerilog, &config).unwrap();
    assert!(sv.contains("  logic             rst_n = 1'b0;\n"), "{sv}");
    assert!(sv.contains("  logic [WIDTH-1:0] q;\n"), "{sv}");
    let vhdl = generate(&found, Kind::Testbench, Language::Vhdl, &config).unwrap();
    assert!(vhdl.contains("entity counter_tb is"), "{vhdl}");
    assert!(
        vhdl.contains("  signal rst_n : std_logic := '0';\n"),
        "{vhdl}"
    );
    assert!(vhdl.contains("  dut : counter\n"), "{vhdl}");
}

const SV: &str = "\
import defs_pkg::*;
module fifo__sync
  import bus_pkg::*;
#(
  parameter int unsigned DEPTH = 16,
  parameter type T = logic [7:0],
  parameter string NAME = \"fifo\",
  localparam int AW = $clog2(DEPTH),
  parameter LIMIT
) (
  input  logic              clk_i,
  input  logic              arst,
  input  logic              srst_n,
  input  req_t              req,
  input  T                  data,
  input  logic [AW-1:0]     addr,
  input  logic [0:3]        asc,
  input  logic [3:0][7:0]   multi,
  input  wire signed [15:0] s,
  input  logic [7:0]        mem [0:3],
  input  int                count,
  input  logic              in,
  inout  wire               pad,
  input  logic              dflt = 1'b1,
  axi_if.master             bus,
  output logic [DEPTH-1:0]  out
);
  always_ff @(posedge clk_i or posedge arst)
    if (arst) out <= '0;
    else if (srst_n == 1'b0) out <= '0;
    else out <= out + 1;
endmodule
";

#[test]
fn systemverilog_types_in_a_testbench() {
    let found = module(SV, "rtl/fifo.sv", "fifo__sync");
    assert_eq!(found.language, Language::SystemVerilog);
    let config = legacy();
    assert_eq!(
        generate(&found, Kind::Testbench, Language::SystemVerilog, &config).unwrap(),
        "\
`timescale 1ns / 1ps

module fifo__sync_tb;

  import defs_pkg::*;
  import bus_pkg::*;

  localparam      int unsigned DEPTH = 16;
  localparam type              T     = logic [7:0];
  localparam      string       NAME  = \"fifo\";
  localparam      int          AW    = $clog2(DEPTH);
  localparam                   LIMIT = 0; // TODO: choose a value

  localparam real CLK_PERIOD = 10.0;

  logic               clk_i  = 1'b0;
  logic               arst   = 1'b1;
  logic               srst_n = 1'b0;
  req_t               req;
  T                   data;
  logic [AW-1:0]      addr  = '0;
  logic [0:3]         asc   = '0;
  logic [3:0][7:0]    multi = '0;
  logic signed [15:0] s     = '0;
  logic [7:0]         mem [0:3];
  int                 count;
  logic               in = 1'b0;
  wire                pad;
  logic               dflt = 1'b1;
  // TODO: declare bus (axi_if.master), an interface of the design under test.
  logic [DEPTH-1:0]   out;

  fifo__sync #(
    .DEPTH(DEPTH),
    .T    (T),
    .NAME (NAME),
    .LIMIT(LIMIT)
  ) dut (
    .clk_i (clk_i),
    .arst  (arst),
    .srst_n(srst_n),
    .req   (req),
    .data  (data),
    .addr  (addr),
    .asc   (asc),
    .multi (multi),
    .s     (s),
    .mem   (mem),
    .count (count),
    .in    (in),
    .pad   (pad),
    .dflt  (dflt),
    .bus   (bus),
    .out   (out)
  );

  always #(CLK_PERIOD / 2.0) clk_i = ~clk_i;

  initial begin : reset_gen
    arst   = 1'b1;
    srst_n = 1'b0;
    repeat (5) @(posedge clk_i);
    arst   = 1'b0;
    srst_n = 1'b1;
  end

  initial begin : stimulus
    wait (arst == 1'b0 && srst_n == 1'b1);

    // TODO: drive the inputs and check the outputs.
    addr  = '0;
    asc   = '0;
    multi = '0;
    s     = '0;
    in    = 1'b0;
    dflt  = 1'b1;
    repeat (100) @(posedge clk_i);

    $display(\"fifo__sync_tb: done\");
    $stop;
  end

endmodule
"
    );
}

#[test]
fn what_vhdl_cannot_say_of_a_module() {
    let found = module(SV, "rtl/fifo.sv", "fifo__sync");
    // A name that is not a VHDL identifier is an extended one, a width
    // VHDL cannot compute is left open, and an interface port is left out.
    assert_eq!(
        generate(&found, Kind::Component, Language::Vhdl, &legacy()).unwrap(),
        "\
component \\fifo__sync\\ is
  generic (
    DEPTH : natural := 16;
    type T;
    NAME  : string := \"fifo\";
    LIMIT : integer
  );
  port (
    clk_i  : in    std_logic;
    arst   : in    std_logic;
    srst_n : in    std_logic;
    req    : in    std_logic_vector;
    data   : in    std_logic_vector;
    addr   : in    std_logic_vector;
    asc    : in    std_logic_vector(0 to 3);
    multi  : in    std_logic_vector(31 downto 0);
    s      : in    std_logic_vector(15 downto 0);
    mem    : in    std_logic_vector;
    count  : in    integer;
    \\in\\   : in    std_logic;
    pad    : inout std_logic;
    dflt   : in    std_logic := '1';
    \\out\\  : out   std_logic_vector(DEPTH - 1 downto 0)
  );
  -- TODO: the interface port bus (axi_if.master) cannot be connected in VHDL.
end component \\fifo__sync\\;
"
    );
    let instance = generate(&found, Kind::Instance, Language::Vhdl, &legacy()).unwrap();
    assert!(
        instance.starts_with("\\u_fifo__sync\\ : entity work.\\fifo__sync\\\n"),
        "{instance}"
    );
    assert!(instance.contains("    \\in\\   => \\in\\,\n"), "{instance}");
    assert!(
        instance.ends_with(
            "  );\n-- TODO: the interface port bus (axi_if.master) cannot be connected in VHDL.\n"
        ),
        "{instance}"
    );
    let tb = generate(&found, Kind::Testbench, Language::Vhdl, &legacy()).unwrap();
    assert!(tb.contains("entity \\fifo__sync_tb\\ is"), "{tb}");
    assert_eq!(
        testbench_path(&found, Language::Vhdl, &legacy().generate),
        Path::new("rtl/fifo__sync_tb.vhd")
    );
}

#[test]
fn ports_declared_in_the_body() {
    let text = "\
module old(a, b, y, clk);
  parameter W = 4;
  input [W-1:0] a, b;
  input clk;
  output [W:0] y;
  reg [W:0] y;
  always @(posedge clk) y <= a + b;
endmodule
";
    let found = module(text, "old.v", "old");
    assert_eq!(
        generate(&found, Kind::Testbench, Language::Verilog, &legacy()).unwrap(),
        "\
`timescale 1ns / 1ps

module old_tb;

  localparam W = 4;

  localparam real CLK_PERIOD = 10.0;

  reg [W-1:0] a = 0;
  reg [W-1:0] b = 0;
  wire [W:0]  y;
  reg         clk = 1'b0;

  old #(
    .W(W)
  ) dut (
    .a  (a),
    .b  (b),
    .y  (y),
    .clk(clk)
  );

  always #(CLK_PERIOD / 2.0) clk = ~clk;

  initial begin : stimulus
    // TODO: drive the inputs and check the outputs.
    a = 0;
    b = 0;
    repeat (100) @(posedge clk);

    $display(\"old_tb: done\");
    $stop;
  end

endmodule
"
    );
}

#[test]
fn clocks_and_reset_levels_of_always_blocks() {
    let roles = |text: &str| {
        let found = module(text, "m.sv", "m");
        let config = Config::default();
        let clocks: Vec<String> = (found.entity.clocks(&config.generate).unwrap().iter())
            .map(|p| p.name.clone())
            .collect();
        let resets: Vec<(String, bool)> = (found.entity.resets(&config.generate).unwrap())
            .into_iter()
            .map(|r| (r.name, r.active_low))
            .collect();
        (clocks, resets)
    };
    // A clock that is not named like one; an asynchronous reset by its
    // edge, against its name.
    assert_eq!(
        roles(
            "module m(input tick, input rst_n, output logic q);\n\
             always_ff @(posedge tick or posedge rst_n) if (rst_n) q <= 0; else q <= 1;\n\
             endmodule\n"
        ),
        (vec!["tick".to_owned()], vec![("rst_n".to_owned(), false)])
    );
    // A synchronous reset by how it is tested.
    assert_eq!(
        roles(
            "module m(input clk, input reset, input rst, output logic q);\n\
             always_ff @(posedge clk) if (~reset) q <= 0; else if (rst == 1'b0) q <= 1;\n\
             endmodule\n"
        ),
        (
            vec!["clk".to_owned()],
            vec![("reset".to_owned(), true), ("rst".to_owned(), true)]
        )
    );
    // Nothing to learn from: the names decide.
    assert_eq!(
        roles("module m(input clk_i, input rst_ni, input d); endmodule\n"),
        (vec!["clk_i".to_owned()], vec![("rst_ni".to_owned(), true)])
    );
}

const ENTITY: &str = "\
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity e is
  generic (
    WIDTH : natural := 8;
    FAST  : boolean := true;
    NAME  : string  := \"abc\";
    DELAY : time    := 10 ns;
    N     : positive;
    type T
  );
  port (
    clk   : in    std_logic;
    reset : in    std_logic;
    d     : in    std_logic_vector(WIDTH - 1 downto 0);
    u     : in    unsigned(0 to 3);
    s     : in    signed(7 downto 0);
    cnt   : in    integer range 0 to 7;
    v     : in    std_logic_vector;
    rec   : in    rec_t;
    reg   : inout std_logic;
    ok    : in    boolean := true;
    q     : out   std_logic_vector(WIDTH - 1 downto 0)
  );
end entity e;

architecture rtl of e is
begin
  process (clk)
  begin
    if rising_edge(clk) then
      if reset = '1' then
        q <= (others => '0');
      end if;
    end if;
  end process;
end architecture rtl;
";

#[test]
fn verilog_instance_of_an_entity() {
    let found = entity(ENTITY);
    assert_eq!(found.language, Language::Vhdl);
    assert_eq!(default_language(&found, Kind::Instance), Language::Vhdl);
    // A name that is a Verilog keyword is escaped, and Verilog cannot
    // set a type.
    assert_eq!(
        generate(&found, Kind::Instance, Language::Verilog, &legacy()).unwrap(),
        "\
// TODO: the type parameter T has no Verilog form.
e #(
  .WIDTH(WIDTH),
  .FAST (FAST),
  .NAME (NAME),
  .DELAY(DELAY),
  .N    (N)
) u_e (
  .clk  (clk),
  .reset(reset),
  .d    (d),
  .u    (u),
  .s    (s),
  .cnt  (cnt),
  .v    (v),
  .rec  (rec),
  .\\reg (\\reg ),
  .ok   (ok),
  .q    (q)
);
"
    );
}

#[test]
fn verilog_testbench_of_an_entity() {
    let found = entity(ENTITY);
    let config = legacy();
    assert_eq!(
        testbench_path(&found, Language::SystemVerilog, &config.generate),
        Path::new("rtl/e_tb.sv")
    );
    assert_eq!(
        generate(&found, Kind::Testbench, Language::SystemVerilog, &config).unwrap(),
        "\
`timescale 1ns / 1ps

module e_tb;

  localparam      int    WIDTH = 8;
  localparam      bit    FAST  = 1'b1;
  localparam      string NAME  = \"abc\";
  localparam      time   DELAY = 0;     // TODO: choose a value
  localparam      int    N     = 0;     // TODO: choose a value
  localparam type        T     = logic; // TODO: the type to test with

  localparam real CLK_PERIOD = 10.0;

  logic               clk   = 1'b0;
  logic               reset = 1'b1;
  logic [WIDTH - 1:0] d     = '0;
  logic [0:3]         u     = '0;
  logic signed [7:0]  s     = '0;
  logic [31:0]        cnt   = '0;
  logic [7:0]         v     = '0;   // TODO: the width
  logic               rec   = 1'b0; // TODO: the type (VHDL `rec_t`)
  wire                \\reg ;
  logic               ok = 1'b1;
  logic [WIDTH - 1:0] q;

  e #(
    .WIDTH(WIDTH),
    .FAST (FAST),
    .NAME (NAME),
    .DELAY(DELAY),
    .N    (N),
    .T    (T)
  ) dut (
    .clk  (clk),
    .reset(reset),
    .d    (d),
    .u    (u),
    .s    (s),
    .cnt  (cnt),
    .v    (v),
    .rec  (rec),
    .\\reg (\\reg ),
    .ok   (ok),
    .q    (q)
  );

  always #(CLK_PERIOD / 2.0) clk = ~clk;

  initial begin : reset_gen
    reset = 1'b1;
    repeat (5) @(posedge clk);
    reset = 1'b0;
  end

  initial begin : stimulus
    wait (reset == 1'b0);

    // TODO: drive the inputs and check the outputs.
    d   = '0;
    u   = '0;
    s   = '0;
    cnt = '0;
    v   = '0;
    rec = 1'b0;
    ok  = 1'b1;
    repeat (100) @(posedge clk);

    $display(\"e_tb: done\");
    $stop;
  end

endmodule
"
    );
    let verilog = generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap();
    assert!(
        verilog.contains("  localparam      WIDTH = 8;\n"),
        "{verilog}"
    );
    assert!(
        verilog.contains("  reg [WIDTH - 1:0]  d     = 0;\n"),
        "{verilog}"
    );
    assert!(verilog.contains("  wire [WIDTH - 1:0] q;\n"), "{verilog}");
}

#[test]
fn clock_period_in_nanoseconds() {
    assert_eq!(nanoseconds("10 ns"), Some(10.0));
    assert_eq!(nanoseconds("500 ps"), Some(0.5));
    assert_eq!(nanoseconds("1_000 us"), Some(1e6));
    assert_eq!(nanoseconds("2.5ns"), Some(2.5));
    assert_eq!(nanoseconds("PERIOD"), None);
    let found = module(COUNTER, "counter.v", "counter");
    let mut config = legacy();
    config.generate.clock_period = "4 ns".into();
    config.generate.reset_cycles = 2;
    config.generate.testbench_name = "tb_{entity}".into();
    config.generate.testbench_instance = "uut".into();
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap();
    assert!(tb.contains("module tb_counter;"), "{tb}");
    assert!(tb.contains("localparam real CLK_PERIOD = 4.0;"), "{tb}");
    assert!(tb.contains("repeat (2) @(posedge clk);"), "{tb}");
    assert!(tb.contains(") uut ("), "{tb}");
    config.generate.clock_period = "PERIOD".into();
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap();
    assert!(
        tb.contains("CLK_PERIOD = 10.0; // TODO: generate.clock_period is PERIOD"),
        "{tb}"
    );
    config.generate.clock_pattern = "(".into();
    assert!(matches!(
        generate(&found, Kind::Testbench, Language::Verilog, &config),
        Err(GenerateError::Pattern { .. })
    ));
}

#[test]
fn a_systemverilog_module_in_verilog() {
    // What only SystemVerilog can say is replaced by its Verilog form, or
    // left out with a `TODO`: the testbench is Verilog all the same.
    let found = module(SV, "rtl/fifo.sv", "fifo__sync");
    let config = legacy();
    assert_eq!(
        testbench_path(&found, Language::Verilog, &config.generate),
        Path::new("rtl/fifo__sync_tb.v")
    );
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap();
    let declarations = tb.split("\n  fifo__sync #(").next().unwrap();
    assert_eq!(
        declarations,
        "\
`timescale 1ns / 1ps

module fifo__sync_tb;

  // TODO: the type parameter T has no Verilog form.
  // TODO: `import defs_pkg::*;` has no Verilog form.
  // TODO: `import bus_pkg::*;` has no Verilog form.

  localparam integer DEPTH = 16;
  localparam         NAME  = \"fifo\";
  localparam integer AW    = $clog2(DEPTH);
  localparam         LIMIT = 0; // TODO: choose a value

  localparam real CLK_PERIOD = 10.0;

  reg               clk_i  = 1'b0;
  reg               arst   = 1'b1;
  reg               srst_n = 1'b0;
  reg               req    = 1'b0; // TODO: the type (SystemVerilog `req_t`)
  reg               data   = 1'b0; // TODO: the type (SystemVerilog `T`)
  reg [AW-1:0]      addr   = 0;
  reg [0:3]         asc    = 0;
  reg [7:0]         multi  = 0; // TODO: the width (SystemVerilog `[3:0][7:0]`)
  reg signed [15:0] s      = 0;
  reg [7:0]         mem [0:3];
  reg signed [31:0] count = 0;
  reg               in    = 1'b0;
  wire              pad;
  reg               dflt = 1'b1;
  // TODO: declare bus (axi_if.master), an interface of the design under test.
  wire [DEPTH-1:0]  out;
"
    );
    // The type parameter keeps its default.
    assert!(
        tb.contains(
            "  fifo__sync #(\n    .DEPTH(DEPTH),\n    .NAME (NAME),\n    .LIMIT(LIMIT)\n  ) dut ("
        ),
        "{tb}"
    );
    let instance = generate(&found, Kind::Instance, Language::Verilog, &config).unwrap();
    assert!(
        instance.starts_with(
            "// TODO: the type parameter T has no Verilog form.\nfifo__sync #(\n  .DEPTH(DEPTH),\n  .NAME (NAME),\n"
        ),
        "{instance}"
    );

    // A scope, an unsized literal and an array without bounds.
    let text = "\
module sv2 #(
  parameter pkg::cfg_t CFG = pkg::DEFAULT,
  parameter logic signed [3:0] K = '1,
  parameter bit B = 1'b1,
  parameter logic [7:0] MASK = 8'hF0
) (
  input logic [pkg::W-1:0] a,
  input logic unsigned [3:0] u,
  input logic [1:0] arr [4],
  input logic en = '1,
  output shortint y
);
endmodule
";
    let found = module(text, "sv2.sv", "sv2");
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap();
    let declarations = tb.split("\n  sv2 #(").next().unwrap();
    assert_eq!(
        declarations,
        "\
`timescale 1ns / 1ps

module sv2_tb;

  localparam              CFG  = 0; // TODO: the type (SystemVerilog `pkg::cfg_t`); the value (SystemVerilog `pkg::DEFAULT`)
  localparam signed [3:0] K    = 0; // TODO: the value (SystemVerilog `'1`)
  localparam              B    = 1'b1;
  localparam [7:0]        MASK = 8'hF0;

  reg [7:0]          a   = 0; // TODO: the width (SystemVerilog `[pkg::W-1:0]`)
  reg [3:0]          u   = 0;
  reg [1:0]          arr = 0; // TODO: the dimensions (SystemVerilog `[4]`)
  reg                en  = 1'b0;
  wire signed [15:0] y;
"
    );
    // The same module in SystemVerilog is copied as it is written.
    let tb = generate(&found, Kind::Testbench, Language::SystemVerilog, &config).unwrap();
    assert!(
        tb.contains("  localparam pkg::cfg_t         CFG  = pkg::DEFAULT;\n"),
        "{tb}"
    );
    assert!(tb.contains("  logic [1:0]          arr [4];\n"), "{tb}");
}

#[test]
fn a_type_generic_in_a_verilog_testbench() {
    let found = entity(ENTITY);
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &legacy()).unwrap();
    assert!(
        tb.contains("module e_tb;\n\n  // TODO: the type parameter T has no Verilog form.\n\n"),
        "{tb}"
    );
    assert!(!tb.contains("localparam type"), "{tb}");
    assert!(!tb.contains(".T"), "{tb}");
}

#[test]
fn escaped_names_of_a_module() {
    // An escaped identifier ends with a space; one that needs no escape
    // (`\clk `) is the simple name.
    let text = "module esc (input \\bus[0] , input \\clk , output \\reg ); endmodule\n";
    let found = module(text, "esc.v", "esc");
    let config = legacy();
    assert_eq!(
        generate(&found, Kind::Instance, Language::Verilog, &config).unwrap(),
        "\
esc u_esc (
  .\\bus[0] (\\bus[0] ),
  .clk     (clk),
  .\\reg    (\\reg )
);
"
    );
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap();
    assert!(
        tb.contains("  reg  \\bus[0] = 1'b0;\n  reg  clk     = 1'b0;\n  wire \\reg ;\n"),
        "{tb}"
    );
    assert!(tb.contains("    \\bus[0] = 1'b0;\n"), "{tb}");
    assert!(
        tb.contains("  always #(CLK_PERIOD / 2.0) clk = ~clk;\n"),
        "{tb}"
    );
    assert_eq!(
        generate(&found, Kind::Component, Language::Vhdl, &config).unwrap(),
        "\
component esc is
  port (
    \\bus[0]\\ : in  std_logic;
    clk      : in  std_logic;
    reg      : out std_logic
  );
end component esc;
"
    );
    // A module with an escaped name.
    let found = module("module \\a+b (input \\rst-n ); endmodule\n", "a.v", "a+b");
    assert_eq!(
        generate(&found, Kind::Instance, Language::Verilog, &config).unwrap(),
        "\\a+b \\u_a+b (\n  .\\rst-n (\\rst-n )\n);\n"
    );
}

#[test]
fn a_default_wider_than_an_integer() {
    // A VHDL `integer` has 32 bits with its sign.
    let text = "\
module wide #(
  parameter [31:0] RST = 32'h8000_0000,
  parameter MAX = 2147483647,
  parameter MIN = -2147483647,
  parameter MASK = 32'hffff_ffff
) (input clk);
endmodule
";
    let found = module(text, "wide.v", "wide");
    assert_eq!(
        generate(&found, Kind::Component, Language::Vhdl, &legacy()).unwrap(),
        "\
component wide is
  generic (
    RST  : integer;
    MAX  : integer := 2147483647;
    MIN  : integer := -2147483647;
    MASK : integer
  );
  port (
    clk : in std_logic
  );
end component wide;
"
    );
    let tb = generate(&found, Kind::Testbench, Language::Vhdl, &legacy()).unwrap();
    assert!(
        tb.contains("  constant RST  : integer := 0; -- TODO: choose a value\n"),
        "{tb}"
    );
    assert!(!tb.contains("2147483648"), "{tb}");
    // Verilog keeps the values as they are written.
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &legacy()).unwrap();
    assert!(
        tb.contains("  localparam [31:0] RST  = 32'h8000_0000;\n"),
        "{tb}"
    );
}

#[test]
fn localparams_of_the_body() {
    // Those a parameter or the type of a port uses go to the testbench,
    // where they are declared; the others stay behind.
    let text = "\
module old (a, y);
  parameter N = 4;
  localparam M = 2 * N, UNUSED = 3;
  localparam L = M + 1;
  parameter P = L;
  input [N-1:0] a;
  output [M-1:0] y;
endmodule
";
    let found = module(text, "old.v", "old");
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &legacy()).unwrap();
    assert!(
        tb.starts_with(
            "\
`timescale 1ns / 1ps

module old_tb;

  localparam N = 4;
  localparam M = 2 * N;
  localparam L = M + 1;
  localparam P = L;

  reg [N-1:0]  a = 0;
  wire [M-1:0] y;

  old #(
    .N(N),
    .P(P)
  ) dut (
"
        ),
        "{tb}"
    );
    // VHDL has no name for them: the default and the width are left open.
    assert_eq!(
        generate(&found, Kind::Component, Language::Vhdl, &legacy()).unwrap(),
        "\
component old is
  generic (
    N : integer := 4;
    P : integer
  );
  port (
    a : in  std_logic_vector(N - 1 downto 0);
    y : out std_logic_vector
  );
end component old;
"
    );

    // After a parameter list, a `parameter` of the body is local too.
    let text = "\
module ansi #(parameter N = 4) (input [N-1:0] a, output [HALF-1:0] y);
  parameter HALF = N / 2;
  localparam IDLE = 0;
endmodule
";
    let found = module(text, "ansi.v", "ansi");
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &legacy()).unwrap();
    assert!(
        tb.contains(
            "\
  localparam N    = 4;
  localparam HALF = N / 2;

  reg [N-1:0]     a = 0;
  wire [HALF-1:0] y;

  ansi #(
    .N(N)
  ) dut (
"
        ),
        "{tb}"
    );
}

#[test]
fn names_that_differ_by_their_case() {
    // VHDL does not tell them apart: the second is an extended
    // identifier, and no subtype is written with it.
    let text = "\
module cs #(parameter W = 8, parameter w = 2) (
  input clk,
  input [W-1:0] Data,
  output [w-1:0] data,
  input CLK,
  input [-1:-4] neg
);
  always @(posedge CLK) ;
endmodule
";
    let found = module(text, "cs.v", "cs");
    assert_eq!(
        generate(&found, Kind::Component, Language::Vhdl, &legacy()).unwrap(),
        "\
component cs is
  generic (
    W   : integer := 8;
    \\w\\ : integer := 2
  );
  port (
    clk    : in  std_logic;
    Data   : in  std_logic_vector(W - 1 downto 0);
    \\data\\ : out std_logic_vector;
    \\CLK\\  : in  std_logic;
    neg    : in  std_logic_vector(3 downto 0)
  );
  -- TODO: w differs from another name by its case only: it is the extended identifier \\w\\ here.
  -- TODO: data differs from another name by its case only: it is the extended identifier \\data\\ here.
  -- TODO: CLK differs from another name by its case only: it is the extended identifier \\CLK\\ here.
end component cs;
"
    );
    // The clock is the port the `always` block names.
    let tb = generate(&found, Kind::Testbench, Language::Vhdl, &legacy()).unwrap();
    assert!(
        tb.contains("  \\CLK\\ <= not \\CLK\\ after CLK_PERIOD / 2 when not done else '0';\n"),
        "{tb}"
    );
    assert!(!tb.contains("  clk <= not clk"), "{tb}");
}

#[test]
fn placeholder_in_verilog_instance_and_testbench() {
    let found = module(COUNTER, "rtl/counter.v", "counter");
    let mut config = legacy();
    config.generate.placeholder = "TODO".into();
    let inst = generate(&found, Kind::Instance, Language::Verilog, &config).unwrap();
    assert!(
        inst.contains(".WIDTH(TODO),") && inst.contains(".q    (TODO)"),
        "{inst}"
    );
    let tb = generate(&found, Kind::Testbench, Language::Verilog, &config).unwrap();
    // The stimulus; the design under test keeps its signals.
    assert!(tb.contains("    en = TODO;"), "{tb}");
    assert!(tb.contains(".q    (q)"), "{tb}");
}
