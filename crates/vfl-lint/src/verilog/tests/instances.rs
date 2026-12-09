//! Instances: connections by position, ports and parameters that do not
//! exist, unconnected inputs and connection widths.

use super::{check_files, lint_with};

const LEAF: &str = "module leaf #(parameter int W = 8, parameter bit SIGNED = 0) (
    input  logic [7:0] a,
    input  logic       en,
    input  logic       opt = 1'b0,
    output logic [7:0] y
);
    assign y = en ? a : 8'd0;
endmodule
";

const RULES: &[&str] = &[
    "style/positional-association",
    "sema/unresolved-name",
    "verilog/unconnected-input",
    "sema/width-mismatch",
];

fn check(top: &str) {
    check_files(&[("leaf.sv", LEAF), ("top.sv", top)], RULES);
}

#[test]
fn connections_by_name_are_checked_against_the_module() {
    check(
        "module top (input logic [7:0] a, input logic e, output logic [7:0] y);
    leaf u_ok (.a(a), .en(e), .y(y));
    leaf u_bad (.a(a), .en(e), .y(y), .nope(e)); // expect: sema/unresolved-name
    leaf #(.W(8), .DEPTH(4)) u_param (.a(a), .en(e), .y(y)); // expect: sema/unresolved-name
endmodule
",
    );
}

#[test]
fn inputs_left_unconnected() {
    check(
        "module top (input logic [7:0] a, input logic e, output logic [7:0] y);
    leaf u_missing (.a(a), .y(y)); // expect: verilog/unconnected-input
    leaf u_empty (.a(a), .en(), .y(y)); // expect: verilog/unconnected-input
    // An input with a default, and an output, may be left out.
    leaf u_default (.a(a), .en(e));
    // `.*` connects every port of the same name.
    leaf u_star (.*);
    // No connections at all is on purpose.
    leaf u_none ();
endmodule
",
    );
}

#[test]
fn unconnected_messages() {
    let top = "module top (input logic [7:0] a, output logic [7:0] y);
    leaf u_missing (.y(y));
    leaf u_empty (.a(a), .en(), .y(y));
endmodule
";
    let found = lint_with(&[("leaf.sv", LEAF), ("top.sv", top)], RULES, "");
    let messages: Vec<&str> = found.iter().map(|(f, _)| f.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "input ports `a`, `en` of `leaf` are not connected",
            "input port `en` of `leaf` is connected to nothing"
        ]
    );
}

#[test]
fn an_empty_position_leaves_its_input_unconnected() {
    check(
        "module top (input logic [7:0] a, input logic opt, output logic [7:0] y);
    leaf u_gap (a, , opt, y); // expect: style/positional-association, verilog/unconnected-input
endmodule
",
    );
}

#[test]
fn connections_by_position() {
    check(
        "module top (input logic [7:0] a, input logic e, output logic [7:0] y, output logic g);
    leaf #(8) u_pos (a, e, 1'b0, y); // expect: style/positional-association, style/positional-association
    // Gates are positional by definition.
    and g1 (g, e, e);
    // A module the project does not have is still positional.
    unknown u_unknown (a, y); // expect: style/positional-association
endmodule
",
    );
}

#[test]
fn positional_fix_names_the_ports() {
    let top = "module top (input logic [7:0] a, input logic e, output logic [7:0] y);
    leaf u (a, e, 1'b0, y);
endmodule
";
    let found = lint_with(
        &[("leaf.sv", LEAF), ("top.sv", top)],
        &["style/positional-association"],
        "",
    );
    let [(found, finding)] = found.as_slice() else {
        panic!("{found:#?}");
    };
    assert_eq!(found.message, "ports are connected by position; name them");
    let fix = finding.fix.as_ref().unwrap();
    assert!(fix.safe);
    assert_eq!(
        crate::apply_fixes(top, [fix]).0,
        top.replace("(a, e, 1'b0, y)", "(.a(a), .en(e), .opt(1'b0), .y(y))")
    );
}

#[test]
fn positional_without_the_module_has_no_fix() {
    let top = "module top (input logic a, output logic y);
    unknown u (a, y);
endmodule
";
    let found = lint_with(&[("top.sv", top)], &["style/positional-association"], "");
    assert_eq!(found.len(), 1);
    assert!(found[0].1.fix.is_none());
}

#[test]
fn connection_widths() {
    check(
        "module top (input logic [3:0] n, input logic [7:0] a, input logic [15:0] w, input logic e, output logic [7:0] y, output logic [3:0] z);
    leaf u_narrow (.a(n), .en(e), .y(y)); // expect: sema/width-mismatch
    leaf u_wide (.a(w), .en(e), .y(y)); // expect: sema/width-mismatch
    leaf u_out (.a(a), .en(e), .y(z)); // expect: sema/width-mismatch
    // Arithmetic may be meant to grow.
    leaf u_sum (.a(n + n), .en(e), .y(y));
    // A one-bit flag extended on purpose.
    leaf u_flag (.a(e), .en(e), .y(y));
    leaf u_ok (.a(a), .en(e), .y(y));
endmodule
",
    );
}

#[test]
fn widths_of_ports_sized_by_a_parameter() {
    let sized =
        "module sized #(parameter int W = 8, parameter int N = 2, localparam int IDX = $clog2(N)) (
    input  logic [W-1:0]   d,
    input  logic [IDX-1:0] sel,
    output logic [W*N-1:0] q
);
    assign q = {N{d}};
endmodule
";
    let top = "module top #(parameter int P = 4) (input logic [7:0] a, input logic [15:0] w, input logic [1:0] s, input logic [P-1:0] p, output logic [15:0] y, output logic [63:0] z, output logic [2*P-1:0] r);
    // The defaults of the module.
    sized u_default (.d(a), .sel(s[0]), .q(y));
    sized u_wide (.d(w), .sel(s[0]), .q(y)); // expect: sema/width-mismatch
    // The values of the instance.
    sized #(.W(16), .N(4)) u_set (.d(w), .sel(s), .q(z));
    sized #(.W(16), .N(4)) u_short (.d(a), .sel(s), .q(z)); // expect: sema/width-mismatch
    sized #(16) u_first (.d(w), .sel(s[0]), .q(y)); // expect: sema/width-mismatch
    // A value that is a parameter of this module.
    sized #(.W(P)) u_own (.d(p), .sel(s[0]), .q(r));
    sized #(.W(P)) u_other (.d(a), .sel(s[0]), .q(r));
endmodule
";
    check_files(
        &[("sized.sv", sized), ("top.sv", top)],
        &["sema/width-mismatch"],
    );
}

#[test]
fn widths_of_instance_arrays_and_of_instances_a_defparam_names() {
    let sized = "module sized #(parameter int W = 4) (input logic [W-1:0] d, input logic [7:0] k, output logic [W-1:0] q);
    assign q = d ^ k[W-1:0];
endmodule
";
    let top = "module top #(parameter int N = 4) (input logic [7:0] a, input logic [31:0] ds, input logic [11:0] odd, output logic [7:0] y, output logic [31:0] qs, output logic [8*N-1:0] qn, output logic [3:0] q4);
    // Each instance takes eight bits, or all of what every one is given.
    sized #(.W(8)) u_each [3:0] (.d(ds), .k(a), .q(qs));
    sized #(.W(8)) u_same [3:0] (.d(a), .k(ds), .q(y));
    sized #(.W(8)) u_odd [3:0] (.d(odd), .k(a), .q(qs)); // expect: sema/width-mismatch
    sized #(.W(8)) u_two [1:0][1:0] (.d(ds), .k(a), .q(qs));
    // As many instances as a parameter says.
    sized #(.W(8)) u_many [N-1:0] (.d(ds), .k(a), .q(qn));
    // `defparam` gives the width the connections have.
    sized u_set (.d(a), .k(a), .q(y));
    defparam u_set.W = 8;
    sized u_default (.d(a), .k(a), .q(q4)); // expect: sema/width-mismatch
endmodule
";
    check_files(
        &[("sized.sv", sized), ("top.sv", top)],
        &["sema/width-mismatch"],
    );
}

#[test]
fn width_message_names_the_port() {
    let top = "module top (input logic [3:0] n, input logic e, output logic [7:0] y);
    leaf u (.a(n), .en(e), .y(y));
endmodule
";
    let found = lint_with(
        &[("leaf.sv", LEAF), ("top.sv", top)],
        &["sema/width-mismatch"],
        "",
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].0.message,
        "port `a` of `leaf` has 8 bits but is connected to 4"
    );
}

#[test]
fn a_module_defined_twice_is_not_looked_up() {
    let other = LEAF
        .replace("input  logic       en,\n", "")
        .replace("en ? a : 8'd0", "a");
    check_files(
        &[
            ("leaf.sv", LEAF),
            ("leaf2.sv", &other),
            (
                "top.sv",
                "module top (input logic [7:0] a, output logic [7:0] y);
    leaf u (.a(a), .y(y), .nope(a));
endmodule
",
            ),
        ],
        &["sema/unresolved-name", "verilog/unconnected-input"],
    );
}

#[test]
fn positional_fix_of_parameters() {
    let top = "module top (input logic [7:0] a, input logic e, output logic [7:0] y);
    leaf #(8, 1) u (.a(a), .en(e), .y(y));
endmodule
";
    let found = lint_with(
        &[("leaf.sv", LEAF), ("top.sv", top)],
        &["style/positional-association"],
        "",
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].0.message,
        "parameters are connected by position; name them"
    );
    let fix = found[0].1.fix.as_ref().unwrap();
    assert_eq!(
        crate::apply_fixes(top, [fix]).0,
        top.replace("#(8, 1)", "#(.W(8), .SIGNED(1))")
    );
}

#[test]
fn positional_fix_names_an_empty_position() {
    let top = "module top (input logic [7:0] a, output logic [7:0] y);
    leaf u (a, , 1'b0, y);
endmodule
";
    let found = lint_with(
        &[("leaf.sv", LEAF), ("top.sv", top)],
        &["style/positional-association"],
        "",
    );
    let fix = found[0].1.fix.as_ref().unwrap();
    assert_eq!(
        crate::apply_fixes(top, [fix]).0,
        top.replace("(a, , 1'b0, y)", "(.a(a), .en(), .opt(1'b0), .y(y))")
    );
    let first = top.replace("(a, , 1'b0, y)", "(, a[0], 1'b0, y)");
    let found = lint_with(
        &[("leaf.sv", LEAF), ("top.sv", &first)],
        &["style/positional-association"],
        "",
    );
    let fix = found[0].1.fix.as_ref().unwrap();
    assert_eq!(
        crate::apply_fixes(&first, [fix]).0,
        top.replace("(a, , 1'b0, y)", "(.a(), .en(a[0]), .opt(1'b0), .y(y))")
    );
    // A comment in the empty position is not dropped.
    let comment = top.replace("(a, , 1'b0, y)", "(a, /* none */, 1'b0, y)");
    let found = lint_with(
        &[("leaf.sv", LEAF), ("top.sv", &comment)],
        &["style/positional-association"],
        "",
    );
    assert!(found[0].1.fix.is_none());
}

#[test]
fn more_connections_by_position_than_ports() {
    let top = "module top (input logic [7:0] a, input logic e, output logic [7:0] y);
    leaf u_ok (a, e, e, y);
    leaf u_more (a, e, e, y, e); // expect: sema/unresolved-name
    leaf #(8, 0) u_params (.a(a), .en(e), .y(y));
    leaf #(8, 0, 1) u_three (.a(a), .en(e), .y(y)); // expect: sema/unresolved-name
endmodule
";
    check_files(
        &[("leaf.sv", LEAF), ("top.sv", top)],
        &["sema/unresolved-name"],
    );
    let top = "module top (input logic [7:0] a, input logic e, output logic [7:0] y);
    leaf #(8, 0, 1) u_more (a, e, e, y, e, e);
endmodule
";
    let found = lint_with(
        &[("leaf.sv", LEAF), ("top.sv", top)],
        &["sema/unresolved-name"],
        "",
    );
    let messages: Vec<&str> = found.iter().map(|(f, _)| f.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "`leaf` has 2 parameters, but 3 are connected",
            "`leaf` has 4 ports, but 6 are connected",
        ]
    );
}

#[test]
fn modules_nothing_declares() {
    check_files(
        &[
            ("leaf.sv", LEAF),
            (
                "udp.v",
                "primitive mux_p (output y, input a, input b, input s);
    table
        0 ? 0 : 0;
    endtable
endprimitive
",
            ),
            (
                "ent.vhd",
                "entity ent is
end entity;
",
            ),
            (
                "top.sv",
                "module top (input logic [7:0] a, input logic e, output logic [7:0] y);
    leaf u_leaf (.a(a), .en(e), .y(y));
    missing_mod u_missing (.a(a)); // expect: verilog/unknown-module
    missing_mod #(.W(8)) u_again [1:0] (a); // expect: verilog/unknown-module
    // A gate, a primitive, a VHDL entity, a nested module and a vendor cell.
    and g_and (y[0], a[0], e);
    mux_p u_mux (y[1], a[0], a[1], e);
    ENT u_ent ();
    nested u_nested ();
    IBUFDS u_buf (.I(a[0]), .IB(a[1]), .O(y[2]));
    // Vendor primitives known by name only.
    IBUFDS_GTE4 u_gt (.I(a[0]), .IB(a[1]), .O(y[3]));
    SB_SPRAM256KA u_ram (.CLOCK(e));
    altsyncram u_alt (.clock0(e));
    module nested;
    endmodule
endmodule
",
            ),
        ],
        &["verilog/unknown-module"],
    );
}

#[test]
fn a_file_that_is_not_there_or_a_branch_left_out_may_declare_a_module() {
    check_files(
        &[(
            "top.sv",
            "`include \"cells.v\"
module top (input logic a);
    lib_cell u_cell (.a(a));
endmodule
",
        )],
        &["verilog/unknown-module"],
    );
    check_files(
        &[(
            "top.sv",
            "`ifdef FPGA
module fpga_cell (input logic a);
endmodule
`endif
module top (input logic a);
    fpga_cell u_cell (.a(a));
endmodule
",
        )],
        &["verilog/unknown-module"],
    );
}

#[test]
fn units_declared_twice() {
    let files = [
        (
            "a.sv",
            "module sub (input logic a);
endmodule
module sub (input logic a);
endmodule
module only_a;
endmodule
package p;
endpackage
",
        ),
        (
            "b.sv",
            "module sub (input logic a);
endmodule
interface p;
endinterface
package p;
endpackage
",
        ),
    ];
    let found = lint_with(&files, &["sema/duplicate-unit"], "");
    let found: Vec<String> = found
        .iter()
        .map(|(f, _)| format!("{}:{}: {}", f.file, f.line, f.message))
        .collect();
    assert_eq!(
        found,
        [
            "a.sv:1: module `sub` is also declared at line 3, in `b.sv`",
            "a.sv:3: module `sub` is also declared at line 1, in `b.sv`",
            "a.sv:7: package `p` is also declared in `b.sv`",
            "b.sv:1: module `sub` is also declared in `a.sv`",
            "b.sv:5: package `p` is also declared in `a.sv`",
        ]
    );
}

const ENTITY: &str = "library ieee;
use ieee.std_logic_1164.all;
entity ent is
    generic (G : integer := 4; MODE : string);
    port (
        Clk : in std_logic;
        d : in std_logic_vector(7 downto 0);
        opt : in std_logic := '0';
        q : out std_logic_vector(7 downto 0)
    );
end entity;
";

#[test]
fn instances_of_vhdl_entities_are_checked_as_those_of_modules() {
    check_files(
        &[
            ("ent.vhd", ENTITY),
            (
                "top.sv",
                "module top (input logic clk, input logic [7:0] d, input logic [3:0] n, output logic [7:0] q);
    logic [7:0] w;
    // VHDL names have no case.
    ent #(.g(4), .MODE(\"fast\")) u_ok (.CLK(clk), .D(d), .Q(q));
    ent #(.NOSUCH(1)) u_param (.clk(clk), .d(d), .q(w)); // expect: sema/unresolved-name
    ent u_port (.clk(clk), .d(d), .q(w), .bogus(clk)); // expect: sema/unresolved-name
    ent u_missing (.clk(clk), .q(w)); // expect: verilog/unconnected-input
    ent u_narrow (.clk(clk), .d(n), .q(w)); // expect: sema/width-mismatch
    ent u_bit (.clk(d), .d(d), .q(w)); // expect: sema/width-mismatch
    ent u_pos (clk, d, , w); // expect: style/positional-association
    ent u_more (clk, d, , w, clk); // expect: style/positional-association, sema/unresolved-name
endmodule
",
            ),
        ],
        RULES,
    );
}

/// An instance that names none of the ports and generics of the entity is
/// of another module of the name, in a file the project lacks: nothing of
/// it is checked against the entity, and the module is reported as not
/// declared, so that a typo in the only name written is not silent.
#[test]
fn an_instance_that_names_nothing_of_the_entity_is_of_an_unknown_module() {
    let files = [
        ("ent.vhd", ENTITY),
        (
            "top.sv",
            "module top (input logic clk, input logic [7:0] d, output logic [7:0] q);
    ent #(.DEPTH(2)) u_other (.clock(clk), .data(d)); // expect: verilog/unknown-module
    ent u_typo (.clkk(clk)); // expect: verilog/unknown-module
    ent u_one (.clk(clk), .dd(d), .q(q)); // expect: sema/unresolved-name
    ent u_none ();
endmodule
",
        ),
    ];
    let rules = ["sema/unresolved-name", "verilog/unknown-module"];
    check_files(&files, &rules);
    let found = lint_with(&files, &rules, "");
    assert_eq!(
        found[0].0.message,
        "no file of the project declares the module `ent`: the VHDL entity of that name has \
         none of the ports and parameters the instance names"
    );
}

#[test]
fn signals_connected_to_a_vhdl_entity_are_read_or_driven() {
    check_files(
        &[
            ("ent.vhd", ENTITY),
            (
                "top.sv",
                "module top (input logic clk, input logic [7:0] d);
    logic [7:0] driven; // expect: sema/unread-signal
    logic [7:0] read; // expect: sema/undriven-signal
    ent u_a (.clk(clk), .d(d), .q(driven));
    ent u_b (.clk(clk), .d(read), .q());
endmodule
",
            ),
        ],
        &["sema/unread-signal", "sema/undriven-signal"],
    );
}

/// `project/constant-port` counts the Verilog instances of an entity.
#[test]
fn a_verilog_instance_is_an_instance_of_the_vhdl_entity() {
    use std::path::Path;
    use vfl_config::{Config, VerilogStandard};
    use vfl_project::{Encoding, VerilogFile};
    use vfl_sema::{Analysis, FileInput, ForeignInput};

    let vhdl = "entity e is
    port (en : in bit; d : in bit; q : out bit);
end entity;
architecture rtl of e is
begin
    q <= d and en;
end architecture;
entity top is
    port (d : in bit; q1, q2 : out bit);
end entity;
architecture rtl of top is
begin
    u1 : entity work.e port map (en => '1', d => d, q => q1);
    u2 : entity work.e port map (en => '1', d => d, q => q2);
end architecture;
";
    let findings = |verilog: &str| -> Vec<String> {
        let root = Path::new("/project");
        let file = VerilogFile::new(
            root.join("b.sv"),
            verilog.to_owned(),
            Encoding::Utf8,
            &Config::default(),
            root,
            VerilogStandard::Sv2023,
        );
        let inputs = vec![FileInput {
            path: root.join("a.vhd"),
            text: vhdl.into(),
            green: (vfl_syntax::parse(vhdl, vfl_syntax::Standard::Vhdl2008).green()).clone(),
            libraries: vec!["work".into()],
        }];
        let foreign = vec![ForeignInput {
            path: file.path.clone(),
            text: file.text.clone(),
            libraries: vec!["work".into()],
            modules: file.foreign.clone(),
        }];
        let analysis = Analysis::with_foreign(inputs, foreign);
        (analysis.constant_ports().into_iter())
            .map(|d| d.message)
            .collect()
    };
    let module = |connections: &str| {
        format!(
            "module b (input logic en, input logic d, output logic q);\n    E u3 ({connections});\nendmodule\n"
        )
    };
    // A signal, by name, by position or with `.*`: the port is not constant.
    for live in [
        ".en(en), .d(d), .q(q)",
        ".EN(en), .d(d), .q(q)",
        "en, d, q",
        ".*",
    ] {
        assert_eq!(findings(&module(live)), Vec::<String>::new(), "{live}");
    }
    // The same constant, as Verilog writes it.
    let tied = findings(&module(".en(1'b1), .d(d), .q(q)"));
    assert_eq!(tied.len(), 1, "{tied:?}");
    assert!(
        tied[0].starts_with("every instance (3) ties `en` to `'1'`"),
        "{tied:?}"
    );
    // Another constant.
    assert_eq!(
        findings(&module(".en(1'b0), .d(d), .q(q)")),
        Vec::<String>::new()
    );
    // An instance that names nothing of the entity is of another module.
    let other = findings(&module(".enable(1'b0), .data(d)"));
    assert_eq!(other.len(), 1, "{other:?}");
    assert!(other[0].starts_with("every instance (2) ties"), "{other:?}");
}
