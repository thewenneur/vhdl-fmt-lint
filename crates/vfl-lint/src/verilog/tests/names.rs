//! Declarations and uses.

use super::{check, check_files, fixed, lint_with, messages};

const USAGE: &[&str] = &[
    "sema/unused-signal",
    "sema/unread-signal",
    "sema/undriven-signal",
    "sema/unused-port",
    "sema/unused-generic",
];

#[test]
fn names_nothing_declares() {
    check(
        "`default_nettype none
module m (input logic a, output logic y);
    assign y = a & b; // expect: sema/unresolved-name
    assign y = $clog2(4);
    // `item` in the `with` clause of an array method.
    int q [$];
    int r [$];
    assign r = q.find with (item > 0);
endmodule
",
        &["sema/unresolved-name"],
    );
}

#[test]
fn iterators_of_array_methods() {
    check(
        "module m (output int n);
    int q [$];
    int r [$];
    initial begin
        q.push_back(1);
        r = q.find(x) with (x > 3);
        r = q.find(x) with (item > 3); // expect: sema/unresolved-name
        r = q.find with (x > 3); // expect: sema/unresolved-name
        n = q.sum(y) with (y + y.index) + r.size();
        q.sort(z) with (z);
        // Without a `with` clause it is an argument like any other.
        r = q.find(w); // expect: sema/unresolved-name
    end
endmodule
",
        &["sema/unresolved-name"],
    );
}

#[test]
fn names_from_packages_and_other_files() {
    check_files(
        &[
            (
                "pkg.sv",
                "package pkg;
    localparam int WIDTH = 8;
endpackage
",
            ),
            (
                "globals.sv",
                "localparam int DEPTH = 4;
",
            ),
            (
                "m.sv",
                "`default_nettype none
module m import pkg::*; (input logic [WIDTH-1:0] a, output logic [WIDTH-1:0] y);
    assign y = a + DEPTH + MISSING; // expect: sema/unresolved-name
endmodule
",
            ),
        ],
        &["sema/unresolved-name"],
    );
}

#[test]
fn a_package_the_project_lacks_may_declare_anything() {
    check(
        "`default_nettype none
module m import vendor_pkg::*; (input logic a, output logic y);
    assign y = a & VENDOR_CONSTANT;
endmodule
",
        &["sema/unresolved-name"],
    );
}

#[test]
fn implicit_nets() {
    check(
        "module m (input logic a, output logic y);
    sub u (.a(a), .y(wire_y)); // expect: verilog/implicit-net
    assign other = a; // expect: verilog/implicit-net
    assign y = wire_y & other;
endmodule
module sub (input logic a, output logic y);
    assign y = a;
endmodule
",
        &["verilog/implicit-net", "sema/unresolved-name"],
    );
    // With `default_nettype none` they are names nothing declares.
    check(
        "`default_nettype none
module m (input logic a);
    assign other = a; // expect: sema/unresolved-name
endmodule
",
        &["verilog/implicit-net", "sema/unresolved-name"],
    );
    assert_eq!(
        messages(
            "module m (input logic a);\n    assign other = a;\nendmodule\n",
            &["verilog/implicit-net"]
        ),
        ["`other` is not declared, so it is an implicit 1-bit wire"]
    );
}

#[test]
fn names_declared_twice() {
    check(
        "module m (a, q);
    parameter bit A = 1;
    input a;
    // A port declared again with its type.
    output q;
    reg q;
    logic x;
    logic x; // expect: sema/duplicate-declaration
    // Alternatives of a generate never coexist.
    if (A) begin : g
        sub u (.a(a));
    end else begin : g
        sub u (.a(a));
    end
    assign q = x;
endmodule
",
        &["sema/duplicate-declaration"],
    );
    assert_eq!(
        messages(
            "module m;\n    logic x;\n    logic x;\nendmodule\n",
            &["sema/duplicate-declaration"]
        ),
        ["`x` is already declared at line 2"]
    );
}

#[test]
fn signals_never_used_read_or_driven() {
    check(
        "module m #(parameter int USED = 1) (input logic a, output logic y);
    logic idle; // expect: sema/unused-signal
    logic sink; // expect: sema/unread-signal
    logic source; // expect: sema/undriven-signal
    logic both;
    logic init = 1'b0;
    logic unused_ok;
    supply1 vdd;
    assign sink = a;
    assign both = a;
    assign y = both & source & init & vdd & USED;
endmodule
",
        USAGE,
    );
}

#[test]
fn methods_change_what_they_are_called_on() {
    check(
        "module m (output int n);
    int filled [$];
    int cleared [$];
    int grid [2][$];
    int empty [$]; // expect: sema/undriven-signal
    string text; // expect: sema/undriven-signal
    initial begin
        filled.push_back(1);
        cleared.delete;
        grid[0].push_front(2);
        n = filled.size() + cleared.size() + grid[1].size() + empty.size() + text.len();
    end
endmodule
",
        USAGE,
    );
    // Those spelled like a keyword, and those of an enumeration, only read.
    check(
        "module m (output logic [7:0] n);
    typedef enum logic [1:0] {IDLE, RUN} state_e;
    logic [7:0] a_xor [4]; // expect: sema/undriven-signal
    logic [7:0] a_and [4]; // expect: sema/undriven-signal
    logic [7:0] a_or [4]; // expect: sema/undriven-signal
    logic [7:0] a_uniq [4]; // expect: sema/undriven-signal
    logic [7:0] sorted [4];
    logic [7:0] tmp [$];
    state_e state; // expect: sema/undriven-signal
    initial begin
        sorted.rsort();
        tmp = a_uniq.unique();
        n = a_xor.xor() + a_and.and() + a_or.or() + 8'(state.next()) + tmp[0] + sorted[0];
    end
endmodule
",
        USAGE,
    );
}

#[test]
fn values_given_to_a_class_are_used() {
    check(
        "module m;
    localparam time TA = 2ns;
    localparam time TT = 8ns; // expect: sema/unused-constant
    typedef pkg::driver #(.TA(TA)) driver_t;
    driver_t driver;
    initial driver = new();
endmodule
",
        &["sema/unused-constant"],
    );
}

#[test]
fn unused_ports_and_parameters() {
    let text = "module m #(parameter int SPARE = 2) (input logic a, input logic b, output logic y, output logic z);
    assign y = a;
endmodule
";
    assert_eq!(
        messages(text, USAGE),
        [
            "output port `z` is never assigned",
            "parameter `SPARE` is never used",
            "port `b` is never used"
        ]
    );
    let found = lint_with(&[("test.sv", text)], USAGE, "");
    let rules: Vec<&str> = found.iter().map(|(f, _)| f.rule.as_str()).collect();
    assert_eq!(
        rules,
        [
            "sema/undriven-signal",
            "sema/unused-generic",
            "sema/unused-port"
        ]
    );
}

#[test]
fn usage_through_connections() {
    check_files(
        &[
            (
                "sub.sv",
                "module sub (input logic a, output logic y);
    assign y = a;
endmodule
",
            ),
            (
                "m.sv",
                "module m (input logic a, output logic y, output logic z);
    logic b;
    assign b = a;
    sub u1 (.a(b), .y(y));
    // `.name` and `.*` connect signals of the same name.
    sub u2 (.a, .y(z));
endmodule
module n (input logic a, output logic y);
    sub u (.*);
endmodule
",
            ),
        ],
        USAGE,
    );
}

#[test]
fn a_wildcard_to_an_unknown_module_may_use_anything() {
    check(
        "module m (input logic a, output logic y);
    logic spare;
    unknown u (.*);
endmodule
",
        USAGE,
    );
}

#[test]
fn included_code_may_use_anything() {
    check(
        "module m (input logic a, output logic y);
    logic spare;
    `include \"body.svh\"
endmodule
",
        USAGE,
    );
}

#[test]
fn removing_an_unused_signal() {
    let text = "module m (input logic a, output logic y);
    logic idle;
    assign y = a;
endmodule
";
    assert_eq!(
        fixed(text, "sema/unused-signal"),
        text.replace("    logic idle;\n", "")
    );
    // Something else on the line stays.
    let shared = "module m (input logic a, output logic y);
    logic idle; assign y = a;
endmodule
";
    assert_eq!(
        fixed(shared, "sema/unused-signal"),
        shared.replace("logic idle; ", " ")
    );
    // A declaration of several names is not removed.
    let several = "module m (input logic a, output logic y);
    logic idle, busy;
    assign y = a & busy;
    assign busy = a;
endmodule
";
    let found = super::lint(several, &["sema/unused-signal"]);
    assert_eq!(found.len(), 1);
    assert!(found[0].1.fix.is_none());
}

#[test]
fn naming_conventions() {
    let text = "module Top #(parameter int width = 8) (input logic clk_i, input logic rst, output logic q_o);
    localparam int Depth = 4;
    logic s_ok, Bad;
    always_ff @(posedge clk_i) begin : p_regs
        q_o <= Bad;
    end
    always_ff @(posedge clk_i) begin : regs
        Bad <= rst;
    end
    assign s_ok = 1'b0;
endmodule
";
    let lint = r#"[rules]
"naming/module" = { case = "snake" }
"naming/parameter" = { case = "upper" }
"naming/constant" = { prefix = "C_" }
"naming/input-port" = { suffix = "_i" }
"naming/output-port" = { suffix = "_o" }
"naming/signal" = { prefix = "s_" }
"naming/process" = { prefix = "p_" }
"#;
    let rules = [
        "naming/module",
        "naming/parameter",
        "naming/constant",
        "naming/input-port",
        "naming/output-port",
        "naming/signal",
        "naming/process",
    ];
    let found = lint_with(&[("test.sv", text)], &rules, lint);
    let found: Vec<(usize, &str, &str)> = found
        .iter()
        .map(|(f, _)| (f.line, f.rule.as_str(), f.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (1, "naming/input-port", "port `rst` should end with `_i`"),
            (1, "naming/module", "module `Top` should be snake case"),
            (
                1,
                "naming/parameter",
                "parameter `width` should be upper case"
            ),
            (
                2,
                "naming/constant",
                "constant `Depth` should start with `C_`"
            ),
            (3, "naming/signal", "signal `Bad` should start with `s_`"),
            (7, "naming/process", "label `regs` should start with `p_`"),
        ]
    );
}

const UNUSED: &[&str] = &[
    "sema/unused-constant",
    "sema/unused-variable",
    "sema/unused-subprogram",
    "sema/unused-use",
    "verilog/unused-type",
];

#[test]
fn declarations_of_a_module_nothing_uses() {
    check_files(
        &[
            (
                "pkg.sv",
                "package used_pkg;
    localparam int WIDTH = 8;
    typedef logic [WIDTH-1:0] word_t;
endpackage
package unused_pkg;
    localparam int DEPTH = 4;
endpackage
package outer_pkg;
    import used_pkg::*;
    export used_pkg::*;
endpackage
",
            ),
            (
                "m.sv",
                "module m
    import used_pkg::*;
    import unused_pkg::*; // expect: sema/unused-use
    import outer_pkg::*;
    import vendor_pkg::*;
#(parameter int P = 1, localparam int HEADER = P) ( // expect: sema/unused-constant
    input logic [WIDTH-1:0] a, output logic [7:0] y
);
    import used_pkg::word_t;
    import unused_pkg::DEPTH; // expect: sema/unused-use
    localparam int LP = 3; // expect: sema/unused-constant
    localparam int USED_LP = 3;
    localparam int IN_TYPE = 4;
    localparam int UNUSED_ON_PURPOSE = 1;
    typedef logic [3:0] nib_t; // expect: verilog/unused-type
    typedef logic [IN_TYPE-1:0] used_t;
    typedef enum logic {IDLE, BUSY} state_e;
    function automatic logic f_spare(input logic x); // expect: sema/unused-subprogram
        return ~x;
    endfunction
    function automatic logic f_used(input logic x);
        return ~x;
    endfunction
    task automatic t_spare; // expect: sema/unused-subprogram
    endtask
    task automatic t_used;
    endtask
    genvar gv; // expect: sema/unused-variable
    genvar gi;
    used_t u;
    word_t w;
    for (gi = 0; gi < 4; gi++) begin : g_bits
        assign u[gi] = f_used(a[gi]);
    end
    assign w = a;
    assign y = {w[3:0], u} + USED_LP + IDLE;
    initial t_used;
    // The value of an attribute uses a constant; its name and a string do not.
    localparam int IN_ATTRIBUTE = 1;
    localparam int keep = 1; // expect: sema/unused-constant
    localparam int block = 1; // expect: sema/unused-constant
    (* keep = IN_ATTRIBUTE, ram_style = \"block\" *) logic kept_unused;
endmodule
",
            ),
        ],
        UNUSED,
    );
}

#[test]
fn unused_declaration_messages_and_fix() {
    let text = "module m import p::*; ();
    import p::X;
    localparam int LP = 3;
    typedef logic [3:0] nib_t;
    function automatic logic f(input logic x);
        return ~x;
    endfunction
    task automatic t;
    endtask
    genvar gv;
endmodule
package p;
    localparam int X = 1;
endpackage
";
    assert_eq!(
        messages(text, UNUSED),
        [
            "nothing of the package `p` is used",
            "`p::X` is imported but never used",
            "`localparam` `LP` is never used",
            "type `nib_t` is never used",
            "function `f` is never called",
            "task `t` is never called",
            "genvar `gv` is never used",
        ]
    );
    let text = "module m (input logic a, output logic y);
    localparam int LP = 3;
    assign y = a;
endmodule
";
    assert_eq!(
        fixed(text, "sema/unused-constant"),
        "module m (input logic a, output logic y);
    assign y = a;
endmodule
"
    );
}

#[test]
fn a_macro_that_is_not_expanded_may_use_any_declaration() {
    check(
        "module m (input logic a, output logic y);
    localparam int LP = 3;
    typedef logic [3:0] nib_t;
    `UNKNOWN_MACRO(a, y)
endmodule
",
        UNUSED,
    );
}

#[test]
fn naming_conventions_of_verilog_kinds() {
    let text = "`define width 8
`define DEPTH 4
interface bus_if;
    logic req;
    modport Master (output req);
endinterface
module top (input logic clk_i);
    typedef enum logic {idle, S_RUN} state_t;
    genvar i, g_j;
    function automatic logic f(input logic a);
        return a;
    endfunction
endmodule
";
    let lint = r#"[rules]
"naming/module" = { case = "upper" }
"naming/interface" = { suffix = "_if" }
"naming/enum-member" = { prefix = "S_" }
"naming/genvar" = { prefix = "g_" }
"naming/modport" = { case = "snake" }
"naming/macro" = { case = "upper" }
"naming/input-port" = { suffix = "_i" }
"#;
    let found = lint_with(&[("test.sv", text)], &[], lint);
    let found: Vec<(usize, &str, &str)> = found
        .iter()
        .map(|(f, _)| (f.line, f.rule.as_str(), f.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (1, "naming/macro", "macro `width` should be upper case"),
            (5, "naming/modport", "modport `Master` should be snake case"),
            (7, "naming/module", "module `top` should be upper case"),
            (
                8,
                "naming/enum-member",
                "enumeration name `idle` should start with `S_`"
            ),
            (9, "naming/genvar", "genvar `i` should start with `g_`"),
        ]
    );
    // Without `naming/interface`, an interface is named as a module.
    let lint = "[rules]\n\"naming/module\" = { case = \"upper\" }\n";
    let found = lint_with(
        &[("test.sv", "interface bus_if;\nendinterface\n")],
        &[],
        lint,
    );
    assert_eq!(
        found[0].1.message,
        "interface `bus_if` should be upper case"
    );
}

#[test]
fn public_routines_of_a_package_are_looked_for_in_the_project() {
    let pkg = "package p;
    function automatic logic f_called(input logic a);
        return a;
    endfunction
    function automatic logic f_spare(input logic a);
        return a;
    endfunction
    task automatic t_enabled;
    endtask
endpackage
";
    let user = "module m (input logic a, output logic y);
    assign y = p::f_called(a);
    initial p::t_enabled;
endmodule
";
    let files = [("p.sv", pkg), ("m.sv", user)];
    let rules = ["sema/unused-subprogram"];
    assert!(lint_with(&files, &rules, "").is_empty());
    let lint = "[rules]\n\"sema/unused-subprogram\" = { level = \"warn\", public = true }\n";
    let found = lint_with(&files, &rules, lint);
    let found: Vec<(usize, &str)> = found
        .iter()
        .map(|(f, _)| (f.line, f.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [(5, "function `f_spare` is never called in the project")]
    );
}

/// A wildcard import gives the names a package keeps as tokens too: its
/// DPI imports, its `let` declarations and its classes.
#[test]
fn a_wildcard_import_gives_dpi_imports_and_lets() {
    check_files(
        &[
            (
                "dpi_pkg.sv",
                "package dpi_pkg;
    import \"DPI-C\" function void c_plain(input int a);
    let twice(x) = x * 2;
    class item_c;
    endclass
endpackage
",
            ),
            (
                "m.sv",
                "`default_nettype none
module m (input logic clk_i, output logic [7:0] q_o);
    import dpi_pkg::*;
    always @(posedge clk_i) c_plain(2);
    assign q_o = twice(3) + missing; // expect: sema/unresolved-name
endmodule
module n (input logic clk_i);
    import dpi_pkg::*;
    item_c item;
    initial item = new();
endmodule
module o (input logic clk_i);
    import dpi_pkg::*; // expect: sema/unused-use
endmodule
",
            ),
        ],
        &["sema/unresolved-name", "sema/unused-use"],
    );
}

#[test]
fn a_for_statement_declares_several_variables() {
    check(
        "`default_nettype none
module m (input logic [7:0] d_i, output logic [7:0] q_o);
    always_comb begin
        for (int i = 0, j = 7; i < 8; i++, j--) begin
            q_o[i] = d_i[j] & d_i[k]; // expect: sema/unresolved-name
        end
    end
endmodule
",
        &["sema/unresolved-name"],
    );
}

/// `S[3]` declares `S0`, `S1` and `S2`, and `T[2:3]` declares `T2` and
/// `T3` (1800-2017 6.19.2).
#[test]
fn a_range_of_enumeration_names() {
    check_files(
        &[
            (
                "pkg.sv",
                "package pkg;
    typedef enum logic [2:0] {T[2:3], U[1:0]} t_e;
endpackage
",
            ),
            (
                "m.sv",
                "`default_nettype none
module m import pkg::*; (input logic [1:0] sel_i, output logic q_o, output logic r_o);
    typedef enum logic [1:0] {S[3], LAST} st_e;
    st_e st;
    assign st = st_e'(sel_i);
    assign q_o = (st == S0) || (st == S2) || (st == LAST);
    assign r_o = (sel_i == T2) || (sel_i == pkg::T3) || (sel_i == U1) || (sel_i == U0);
    assign r_o = (st == S) // expect: sema/unresolved-name
        || (st == S3) // expect: sema/unresolved-name
        || (sel_i == T1); // expect: sema/unresolved-name
    always_comb begin
        case (st) // expect: verilog/case-default
            S0, S1, LAST: ;
        endcase
        case (st)
            S0, S1, S2, LAST: ;
        endcase
    end
endmodule
",
            ),
        ],
        &[
            "sema/unresolved-name",
            "verilog/case-default",
            "verilog/unused-type",
        ],
    );
    let found = lint_with(
        &[(
            "m.sv",
            "module m;\n    typedef enum {s[2], Ok_1} t_e;\n    t_e x;\nendmodule\n",
        )],
        &["naming/enum-member"],
        "[rules]\n\"naming/enum-member\" = { level = \"warn\", case = \"upper\" }\n",
    );
    let found: Vec<&str> = found.iter().map(|(_, f)| f.message.as_str()).collect();
    assert_eq!(found.len(), 2, "{found:?}");
}

/// A name that starts with an instance of the project is looked up
/// through the modules above the one that uses it (1800-2017 23.8).
#[test]
fn upward_names_through_an_instance() {
    check_files(
        &[
            (
                "leaf.sv",
                "`default_nettype none
module leaf (input logic clk_i, output logic q_o);
    always_ff @(posedge clk_i) q_o <= u_sib.d_q;
    always_ff @(posedge clk_i) q_o <= u_none.d_q; // expect: sema/unresolved-name
    always_ff @(posedge clk_i) q_o <= u_sib; // expect: sema/unresolved-name
endmodule
",
            ),
            (
                "parent.sv",
                "`default_nettype none
module sib (input logic clk_i, output logic d_o);
    logic d_q;
    always_ff @(posedge clk_i) d_q <= ~d_q;
    assign d_o = d_q;
endmodule
module parent (input logic clk_i, output logic q_o, output logic d_o);
    sib u_sib (.clk_i(clk_i), .d_o(d_o));
    leaf u_leaf (.clk_i(clk_i), .q_o(q_o));
endmodule
",
            ),
        ],
        &["sema/unresolved-name"],
    );
}
