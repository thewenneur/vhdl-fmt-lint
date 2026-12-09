//! Names selected in a package, a structure, an interface or a named
//! block, and the arguments of functions and tasks.

use super::{check, check_files, lint_with};

const NAMES: &[&str] = &["sema/unresolved-name"];
const CALLS: &[&str] = &["sema/no-matching-overload"];

const PKG: (&str, &str) = (
    "pkg.sv",
    "package pkg;
    localparam int WIDTH = 8;
    typedef enum logic [1:0] {IDLE, RUN} state_e;
    typedef struct packed { logic valid; logic [WIDTH-1:0] data; } req_t;
    typedef struct packed { req_t req; state_e state; req_t [3:0] many; } outer_t;
    typedef outer_t alias_t;
    localparam req_t DEFAULT = '0;
    function automatic int add(input int a, input int b = 1);
        return a + b;
    endfunction
    import \"DPI-C\" function int c_model(input int a);
endpackage
",
);

const BUS: (&str, &str) = (
    "bus_if.sv",
    "interface bus_if #(parameter int W = 8) (input logic clk);
    import pkg::*;
    logic valid;
    logic ready;
    req_t req;
    modport master (output valid, req, input ready);
    modport slave (input valid, req, output ready);
    function automatic logic idle();
        return !valid;
    endfunction
endinterface
",
);

#[test]
fn items_imported_by_name() {
    check_files(
        &[
            PKG,
            (
                "m.sv",
                "`default_nettype none
module m (input logic [7:0] a, output logic [7:0] y);
    import pkg::add;
    import pkg::nope; // expect: sema/unresolved-name
    assign y = add(a) + add(a, 1, 2); // expect: sema/no-matching-overload
endmodule
",
            ),
        ],
        &["sema/unresolved-name", "sema/no-matching-overload"],
    );
}

#[test]
fn items_of_a_package() {
    check_files(
        &[
            PKG,
            (
                "m.sv",
                "`default_nettype none
module m (input logic a, output logic [7:0] y, output pkg::req_t r, output pkg::nope_t s); // expect: sema/unresolved-name
    assign y = pkg::WIDTH + pkg::NOPE; // expect: sema/unresolved-name
    assign r = pkg::DEFAULT;
    // What a package keeps as text (an imported C function) is declared.
    assign s = pkg::c_model(1);
    // A package the project lacks, and a class of the unit, may declare anything.
    assign s = vendor_pkg::THING + $unit::x + std::randomize(a);
endmodule
",
            ),
        ],
        NAMES,
    );
}

#[test]
fn a_package_gives_what_it_exports() {
    check_files(
        &[
            PKG,
            (
                "outer.sv",
                "package outer;
    import pkg::*;
    export pkg::*;
endpackage
",
            ),
            (
                "m.sv",
                "`default_nettype none
module m (output logic [7:0] y);
    assign y = outer::WIDTH + outer::NOPE; // expect: sema/unresolved-name
endmodule
",
            ),
        ],
        NAMES,
    );
}

/// `export *::*;` gives what the package uses of those it imports, which
/// may be what one of them exports in turn.
#[test]
fn a_package_gives_what_those_it_imports_export() {
    check_files(
        &[
            PKG,
            (
                "outer.sv",
                "package middle;
    import pkg::*;
    export pkg::*;
    localparam int M = WIDTH;
endpackage
package outer;
    import middle::*;
    export *::*;
    localparam int O = WIDTH + M + NOPE; // expect: sema/unresolved-name
endpackage
",
            ),
            (
                "m.sv",
                "`default_nettype none
module m import outer::*; (input req_t r, output logic [7:0] y);
    assign y = outer::WIDTH + middle::WIDTH + WIDTH + M + r.data;
    assign y = outer::NOPE + r.nope; // expect: sema/unresolved-name
endmodule
",
            ),
        ],
        NAMES,
    );
}

#[test]
fn types_imported_by_name_and_from_an_included_file() {
    check_files(
        &[
            PKG,
            (
                "types.svh",
                "typedef struct packed { logic v; pkg::req_t req; } included_t;
",
            ),
            (
                "m.sv",
                "`default_nettype none
`include \"types.svh\"
module m (input included_t i, output logic [7:0] y);
    import pkg::req_t;
    import pkg::alias_t;
    req_t r;
    alias_t a;
    assign y = r.data + a.req.data + i.v + i.req.data;
    assign y = r.dta; // expect: sema/unresolved-name
    assign y = a.req.dta; // expect: sema/unresolved-name
    assign y = i.nope + i.req.nope; // expect: sema/unresolved-name
endmodule
",
            ),
        ],
        NAMES,
    );
}

/// A field is found by name whatever the number of fields, and a field
/// declared twice is the first.
#[test]
fn fields_of_a_long_structure() {
    let fields: String = (0..300).map(|i| format!(" logic [{i}:0] f{i};")).collect();
    let text = format!(
        "`default_nettype none
module m (output logic [7:0] y);
    typedef struct packed {{ logic a; }} first_t;
    typedef struct packed {{ logic b; }} second_t;
    struct packed {{{fields} first_t f7; second_t f7; }} s;
    assign y = s.f0 + s.f299 + s.f150 + s.f7;
    assign y = s.f300; // expect: sema/unresolved-name
endmodule
"
    );
    check_files(&[("m.sv", &text)], NAMES);
}

#[test]
fn fields_of_structures() {
    check_files(
        &[
            PKG,
            (
                "m.sv",
                "`default_nettype none
module m import pkg::*; (input req_t req_i, input pkg::outer_t o_i, output logic [7:0] y);
    typedef struct packed { logic a; union packed { logic [1:0] x; logic [1:0] z; } u; } local_t;
    local_t l;
    local_t [1:0] pair;
    alias_t renamed;
    struct packed { logic f; } anonymous;
    req_t queue [$];
    state_e state;
    assign y = req_i.data;
    assign y = req_i.dta; // expect: sema/unresolved-name
    assign y = o_i.req.data + o_i.req.nope; // expect: sema/unresolved-name
    assign y = o_i.many[2].data + o_i.many[2].nope; // expect: sema/unresolved-name
    assign y = renamed.req.valid + renamed.nope; // expect: sema/unresolved-name
    assign y = l.u.x + l.u.y; // expect: sema/unresolved-name
    assign y = pair[0].a + pair[1].b; // expect: sema/unresolved-name
    assign y = anonymous.f + anonymous.g; // expect: sema/unresolved-name
    assign y = pkg::DEFAULT.valid + pkg::DEFAULT.nope; // expect: sema/unresolved-name
    assign y = DEFAULT.valid + DEFAULT.nope; // expect: sema/unresolved-name
    // Methods of arrays and enumerations are not fields.
    assign y = queue.size() + pair.nope + state.name() + queue[0].valid;
    always_comb begin
        automatic req_t r = req_i;
        l.a = r.valid;
        l.b = r.valid; // expect: sema/unresolved-name
    end
endmodule
",
            ),
        ],
        NAMES,
    );
}

#[test]
fn types_that_are_not_known_have_any_field() {
    check_files(
        &[
            PKG,
            (
                "m.sv",
                "`default_nettype none
module m #(parameter type T = logic, parameter type req_t = logic) (
    input T t_i, input req_t req_i, input vendor_pkg::x_t x_i, input missing_t m_i,
    output logic y
);
    import pkg::*;
    typedef struct packed {
        logic a;
`ifdef EXTRA
        logic extra;
`endif
    } conditional_t;
    conditional_t c;
    class handle; int n; endclass
    handle h;
    // `req_t` is the parameter here, not the type of the package.
    assign y = t_i.any + req_i.any + x_i.any + m_i.any + c.extra + h.n;
endmodule
",
            ),
        ],
        NAMES,
    );
}

#[test]
fn signals_of_interfaces() {
    check_files(
        &[
            PKG,
            BUS,
            (
                "m.sv",
                "`default_nettype none
module m (
    input logic clk, bus_if.slave bus, bus_if whole, bus_if.master many [2], interface any,
    output logic y
);
    bus_if u_bus (.clk(clk));
    assign bus.ready = bus.valid & bus.req.valid & bus.W[0] & bus.idle();
    assign y = bus.rdy; // expect: sema/unresolved-name
    assign y = bus.req.nope; // expect: sema/unresolved-name
    assign y = whole.valid & whole.nope; // expect: sema/unresolved-name
    assign y = u_bus.ready & u_bus.rdy; // expect: sema/unresolved-name
    assign y = many[0].valid & many[1].nope; // expect: sema/unresolved-name
    assign y = any.thing;
endmodule
",
            ),
        ],
        NAMES,
    );
}

#[test]
fn a_modport_gives_the_signals_it_lists() {
    let files = [
        (
            "bus_if.sv",
            "interface bus_if;
    logic valid;
    logic ready;
    logic hidden;
    localparam int W = 8;
    modport slave (input valid, output ready, input .named(hidden));
endinterface
",
        ),
        (
            "m.sv",
            "`default_nettype none
module m (bus_if.slave bus, output logic y);
    assign y = bus.valid & bus.named & bus.W[0];
    assign y = bus.hidden;
endmodule
",
        ),
    ];
    let found = lint_with(&files, NAMES, "");
    let messages: Vec<&str> = found.iter().map(|(f, _)| f.message.as_str()).collect();
    assert_eq!(
        messages,
        ["modport `slave` of `bus_if` does not list `hidden`"]
    );
}

#[test]
fn declarations_of_named_blocks() {
    check(
        "`default_nettype none
module m #(parameter bit A = 0) (input logic clk, input logic [7:0] d, output logic [7:0] y);
    for (genvar i = 0; i < 2; i++) begin : g_stage
        logic [7:0] q;
        struct packed { logic v; } s;
        if (A) begin : g_inner
            logic deep;
        end
        always_ff @(posedge clk) q <= d;
    end
    if (A) begin : g_alt
        logic one;
    end else begin : g_alt
        logic other;
    end
    assign y = g_stage[0].q ^ g_stage[1].nope; // expect: sema/unresolved-name
    assign y = g_stage[0].s.v ^ g_stage[0].s.w; // expect: sema/unresolved-name
    assign y = g_stage[0].g_inner.deep ^ g_stage[0].g_inner.nope; // expect: sema/unresolved-name
    assign y = g_alt.one ^ g_alt.other ^ g_alt.neither; // expect: sema/unresolved-name
    always_comb begin : p_named
        logic local_v;
        local_v = d[0];
    end
    assign y = p_named.local_v ^ p_named.nope; // expect: sema/unresolved-name
endmodule
",
        NAMES,
    );
}

#[test]
fn field_messages() {
    let files = [
        PKG,
        BUS,
        (
            "m.sv",
            "`default_nettype none
module m (input pkg::outer_t o, bus_if.slave bus, output logic y);
    if (1) begin : g_a
        logic q;
    end
    assign y = o.req.dta ^ bus.rdy ^ g_a.nope ^ pkg::NOPE;
endmodule
",
        ),
    ];
    let found = lint_with(&files, NAMES, "");
    let messages: Vec<&str> = found.iter().map(|(f, _)| f.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "`o.req` has no field `dta`",
            "block `g_a` declares no `nope`",
            "interface `bus_if` declares no `rdy`",
            "package `pkg` declares no `NOPE`",
        ]
    );
}

#[test]
fn arguments_of_functions_and_tasks() {
    check_files(
        &[
            PKG,
            (
                "m.sv",
                "`default_nettype none
module m import pkg::*; (input logic [7:0] a, output logic [7:0] y);
    function automatic logic [7:0] both(input logic [7:0] x, input logic [7:0] z);
        return x ^ z;
    endfunction
    function [7:0] old;
        input [7:0] x;
        input [7:0] z;
        old = x & z;
    endfunction
    task automatic nothing;
    endtask
    assign y = both(a, a) + old(a, a) + add(1) + add(1, 2) + pkg::add(.a(1));
    assign y = both(a); // expect: sema/no-matching-overload
    assign y = old(a, a, a); // expect: sema/no-matching-overload
    assign y = add(); // expect: sema/no-matching-overload
    assign y = pkg::add(1, 2, 3); // expect: sema/no-matching-overload
    // Not functions of the project: any arguments.
    assign y = $clog2(8) + c_model(1, 2) + vendor_pkg::f(1, 2, 3);
    initial begin
        nothing();
        nothing(1); // expect: sema/no-matching-overload
    end
endmodule
",
            ),
        ],
        CALLS,
    );
}

#[test]
fn argument_messages() {
    let files = [
        PKG,
        (
            "m.sv",
            "`default_nettype none
module m (output logic [7:0] y);
    function automatic logic one(input logic x);
        return x;
    endfunction
    assign y = one() + pkg::add(1, 2, 3);
endmodule
",
        ),
    ];
    let found = lint_with(&files, CALLS, "");
    let messages: Vec<&str> = found.iter().map(|(f, _)| f.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "`one` takes 1 argument, but is given 0",
            "`pkg::add` takes 1 to 2 arguments, but is given 3",
        ]
    );
}

#[test]
fn a_change_to_a_package_is_seen_by_the_files_that_name_it() {
    use super::super::{Exports, Project};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use vfl_config::{Config, VerilogStandard};
    use vfl_project::{Encoding, VerilogFile};
    use vfl_sema::Analysis;

    let user = "module m (input pkg::outer_t o, output logic y);
    assign y = o.req.valid;
endmodule
";
    let other = "module other (input logic a, output logic y);
    assign y = a;
endmodule
";
    // `outer_t` is made of `inner::req_t`: a change to `inner` reaches `m`.
    let outer = "package pkg;
    typedef struct packed { inner::req_t req; } outer_t;
endpackage
";
    let hashes = |inner: &str| -> Vec<u64> {
        let root = Path::new("/project");
        let config = Config::default();
        let files = [
            ("m.sv", user),
            ("other.sv", other),
            ("pkg.sv", outer),
            ("inner.sv", inner),
        ];
        let exports: Vec<(PathBuf, Arc<Exports>)> = files
            .iter()
            .map(|(name, text)| {
                let file = VerilogFile::new(
                    root.join(name),
                    (*text).to_owned(),
                    Encoding::Utf8,
                    &config,
                    root,
                    VerilogStandard::Sv2023,
                );
                (file.path.clone(), Arc::new(Exports::new(&file.parse)))
            })
            .collect();
        let analysis = Analysis::with_foreign(Vec::new(), Vec::new());
        let project = Project::new(&analysis, exports.clone());
        exports
            .iter()
            .map(|(path, e)| project.dependencies(path, e, false))
            .collect()
    };
    let before =
        hashes("package inner;\n    typedef struct packed { logic valid; } req_t;\nendpackage\n");
    let after =
        hashes("package inner;\n    typedef struct packed { logic ok; } req_t;\nendpackage\n");
    assert_ne!(before[0], after[0], "m.sv names the package");
    assert_eq!(before[1], after[1], "other.sv does not");
}
