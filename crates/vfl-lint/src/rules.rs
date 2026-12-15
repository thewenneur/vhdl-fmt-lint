//! The rule registry: every rule's id, summary and default levels.

use vfl_config::{Level, LintConfig, Preset, RuleSetting};
use vfl_sema::{ResolvedDrivers, codes, extra_codes};

/// A lint rule.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    /// `category/name`.
    pub id: &'static str,
    pub summary: &'static str,
    /// Level in the `recommended` preset.
    pub recommended: Level,
    /// Level in the `strict` preset.
    pub strict: Level,
    /// Whether the rule can fix what it reports.
    pub fixable: bool,
}

const fn rule(
    id: &'static str,
    summary: &'static str,
    recommended: Level,
    strict: Level,
    fixable: bool,
) -> Rule {
    Rule {
        id,
        summary,
        recommended,
        strict,
        fixable,
    }
}

impl Rule {
    /// Whether Verilog and SystemVerilog files get the rule.
    pub fn verilog(&self) -> bool {
        self.id.starts_with("verilog/") || VERILOG.contains(&self.id)
    }
}

/// The rules that Verilog and SystemVerilog files get besides the
/// `verilog/*` ones. Kept in step with the code by
/// `the_rules_of_verilog_files_are_listed`.
pub const VERILOG: &[&str] = &[
    "syntax/error",
    codes::UNRESOLVED_NAME,
    codes::DUPLICATE_DECLARATION,
    codes::DUPLICATE_UNIT,
    codes::NO_MATCHING_OVERLOAD,
    codes::UNUSED_SIGNAL,
    codes::UNUSED_VARIABLE,
    codes::UNUSED_CONSTANT,
    codes::UNUSED_PORT,
    codes::UNUSED_GENERIC,
    codes::UNUSED_USE,
    codes::UNREAD_SIGNAL,
    codes::UNDRIVEN_SIGNAL,
    codes::SENSITIVITY_LIST,
    codes::UNNEEDED_SENSITIVITY,
    codes::WIDTH_MISMATCH,
    codes::COMPARISON_WIDTH,
    codes::INDEX_RANGE,
    codes::VALUE_RANGE,
    codes::CONSTANT_CONDITION,
    codes::DUPLICATE_CHOICE,
    codes::DONT_CARE_COMPARE,
    codes::COMBINATIONAL_LOOP,
    codes::CLOCK_DOMAIN_CROSSING,
    extra_codes::MULTI_BIT_SYNCHRONIZER,
    extra_codes::GATED_CLOCK,
    extra_codes::CLOCK_AS_DATA,
    extra_codes::MIXED_CLOCK_EDGES,
    extra_codes::RESET_SOURCE,
    extra_codes::INTERNAL_TRISTATE,
    codes::INIT_RESET_MISMATCH,
    codes::SYNTHESIS_DELAY,
    codes::SYNTHESIS_INITIAL_VALUE,
    codes::SYNTHESIS_LOOP,
    extra_codes::INFINITE_LOOP,
    extra_codes::HIDDEN_DECLARATION,
    codes::INFERRED_LATCH,
    codes::MISSING_RESET,
    codes::MIXED_RESET,
    codes::RESET_POLARITY,
    codes::FSM_UNREACHABLE_STATE,
    codes::FSM_STUCK_STATE,
    codes::UNUSED_SUBPROGRAM,
    extra_codes::READ_ONLY_TARGET,
    "style/line-length",
    "style/trailing-whitespace",
    "style/tabs",
    "style/process-label",
    "style/positional-association",
    "style/file-name",
    "style/one-unit-per-file",
    "style/file-header",
    "style/magic-number",
    "style/case-others",
    "style/process-all",
    crate::structure::NESTING_DEPTH,
    crate::structure::MULTIPLE_DECLARATIONS,
    crate::structure::NESTED_COMMENT,
    crate::structure::RANGE_DIRECTION,
    crate::structure::PROHIBITED,
    crate::structure::MISSING_LABEL,
];

/// The kinds of [`NAMING_KINDS`] that Verilog and SystemVerilog
/// declarations have.
pub const VERILOG_NAMING_KINDS: &[&str] = &[
    "package",
    "signal",
    "variable",
    "constant",
    "port",
    "input-port",
    "output-port",
    "inout-port",
    "type",
    "function",
    "process",
    "instance",
    "generate",
    "module",
    "parameter",
    "task",
    "interface",
    "enum-member",
    "genvar",
    "modport",
    "macro",
];

use Level::{Error, Info, Off, Warn};

/// Every built-in rule except the `naming/*` family (see [`NAMING_KINDS`]).
pub const RULES: &[Rule] = &[
    rule(
        "syntax/error",
        "The file does not parse.",
        Error,
        Error,
        false,
    ),
    rule(
        codes::UNRESOLVED_NAME,
        "A name is not declared, or a port or generic does not exist.",
        Error,
        Error,
        false,
    ),
    rule(
        codes::UNRESOLVED_UNIT,
        "A library unit, entity or architecture does not exist.",
        Error,
        Error,
        false,
    ),
    rule(
        codes::UNKNOWN_LIBRARY,
        "A library is not part of the project, so names from it are not checked.",
        Info,
        Info,
        false,
    ),
    rule(
        crate::LIBRARY_CONFLICT,
        "The library sources of the project (vfl.toml aside) disagree about a file's library.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::CONSTANT_PORT,
        "Every instance of an entity ties an input port to the same constant.",
        Off,
        Info,
        false,
    ),
    rule(
        crate::hazards::LAYERING,
        "A file uses a library, package or unit its directory must not (configured with `deny`).",
        Off,
        Off,
        false,
    ),
    rule(
        crate::hazards::STALE_REFERENCE,
        "A header names another file or unit, or `@verifies` names a requirement nothing defines.",
        Info,
        Warn,
        true,
    ),
    rule(
        codes::DUPLICATE_DECLARATION,
        "Two declarations of a region have the same name.",
        Error,
        Error,
        false,
    ),
    rule(
        codes::DUPLICATE_UNIT,
        "Two design units of a library have the same name.",
        Warn,
        Warn,
        false,
    ),
    rule(
        codes::UNASSOCIATED_PORT,
        "An input port or generic without a default is not associated.",
        Error,
        Error,
        false,
    ),
    rule(
        codes::TYPE_MISMATCH,
        "An expression does not have the type its context needs.",
        Error,
        Error,
        false,
    ),
    rule(
        codes::NO_MATCHING_OVERLOAD,
        "No subprogram or operator of that name accepts the arguments.",
        Error,
        Error,
        false,
    ),
    rule(
        codes::UNUSED_SIGNAL,
        "A signal is never used.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::UNUSED_VARIABLE,
        "A variable is never used.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::UNUSED_CONSTANT,
        "A local constant is never used.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::UNUSED_PORT,
        "A port is not used by any architecture of its entity.",
        Off,
        Warn,
        false,
    ),
    rule(
        codes::UNUSED_GENERIC,
        "A generic is not used by its entity or any of its architectures.",
        Off,
        Warn,
        false,
    ),
    rule(
        codes::UNUSED_USE,
        "Nothing a use clause makes visible is used.",
        Off,
        Warn,
        true,
    ),
    rule(
        codes::UNREAD_SIGNAL,
        "A signal is assigned but never read.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::UNDRIVEN_SIGNAL,
        "A signal is read but never assigned, or an output port is never assigned.",
        Warn,
        Warn,
        false,
    ),
    rule(
        codes::SENSITIVITY_LIST,
        "A process reads signals its sensitivity list does not name.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::UNNEEDED_SENSITIVITY,
        "A sensitivity list names a signal the process never reads.",
        Off,
        Warn,
        true,
    ),
    rule(
        codes::WIDTH_MISMATCH,
        "An assignment, initial value or port association gives a vector a value with a different number of elements, widths being worked out through generics and generic maps.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::INFERRED_LATCH,
        "A combinational process assigns a signal on some paths but not all, which infers a latch.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::MISSING_BRANCH_ASSIGNMENT,
        "A branch of an `if` or `case` in a process does not assign a signal another branch assigns, and nothing before it does.",
        Warn,
        Error,
        true,
    ),
    rule(
        codes::CLOCK_DOMAIN_CROSSING,
        "A signal registered on one clock is used in logic clocked by another without a synchronizer.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::OPEN_INPUT,
        "An instantiation associates an input port that has no default value with `open`.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::INOUT_PORT,
        "An `inout` port is only read or only driven by its architectures.",
        Info,
        Warn,
        true,
    ),
    rule(
        codes::MISSING_RESET,
        "A clocked process with a reset assigns a register its reset leaves out, so the reset acts as an enable on it.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::MIXED_RESET,
        "A reset signal resets one process synchronously and another asynchronously.",
        Warn,
        Warn,
        false,
    ),
    rule(
        codes::RESET_POLARITY,
        "A reset signal is tested active high in one process and active low in another, or its name says active low but it resets when high.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::FSM_UNREACHABLE_STATE,
        "A state machine has a state that no transition reaches.",
        Warn,
        Warn,
        false,
    ),
    rule(
        codes::FSM_STUCK_STATE,
        "A state machine has a state that nothing but a reset leaves.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::FSM_MISSING_STATE,
        "A `case` on a state machine's state leaves states of its type to `when others` instead of naming each one.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::INCOMPLETE_CASE,
        "The choices of a `case` statement or selected assignment leave out values of the selector's subtype, and there is no `when others`.",
        Error,
        Error,
        true,
    ),
    rule(
        codes::DUPLICATE_CHOICE,
        "A choice of a `case` statement or selected assignment names a value an earlier choice covers.",
        Error,
        Error,
        true,
    ),
    rule(
        codes::MULTIPLE_DRIVERS,
        "A signal, or an overlapping part of it, is driven by more than one process, concurrent statement or instance.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::COMBINATIONAL_LOOP,
        "A signal depends on itself through concurrent assignments and combinational processes, with no register on the way.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::INDEX_RANGE,
        "An index or slice of an array is outside its static range, goes the other direction, or is a null range.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::VALUE_RANGE,
        "A static integer value is outside the range of the integer subtype it is given to.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::UNREACHABLE_CODE,
        "A statement follows a `return`, `exit`, `next` or `wait;` in the same sequence, so it never runs.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::CONSTANT_CONDITION,
        "A condition of an `if`, `elsif`, `if` generate or conditional assignment is the literal `true` or `false`.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::UNUSED_SUBPROGRAM,
        "A function or procedure declared in an architecture, process, subprogram or package body is never called.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::COMPARISON_WIDTH,
        "Two arrays of different static widths are compared with a predefined `=`, `/=`, `<`, `<=`, `>` or `>=`.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::SYNTHESIS_DELAY,
        "An `after` delay or a `wait for` in the architecture of an entity with ports.",
        Off,
        Warn,
        true,
    ),
    rule(
        codes::SYNTHESIS_FILE_IO,
        "A process of the architecture of an entity with ports reads or writes files.",
        Off,
        Warn,
        false,
    ),
    rule(
        codes::SYNTHESIS_LOOP,
        "A loop of a process of the architecture of an entity with ports has bounds or a condition that read a signal or variable.",
        Off,
        Warn,
        false,
    ),
    rule(
        codes::SYNTHESIS_INITIAL_VALUE,
        "A signal of the architecture of an entity with ports has an initial value.",
        Off,
        Info,
        true,
    ),
    rule(
        codes::SYNTHESIS_REAL_PORT,
        "A port has type `real` or an array of `real`.",
        Off,
        Warn,
        false,
    ),
    rule(
        codes::INTEGER_OVERFLOW,
        "A ranged integer is counted up or down with no test of its value, so it can pass its bound.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::DONT_CARE_COMPARE,
        "`=`, `/=` or an ordinary `case` compares a literal with `'-'`, which only matches `'-'` itself.",
        Warn,
        Error,
        true,
    ),
    rule(
        codes::LATENCY_MISMATCH,
        "A data output and its valid output go through different numbers of registers.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::HANDSHAKE,
        "A valid output depends on a ready input through combinational logic.",
        Warn,
        Warn,
        false,
    ),
    rule(
        codes::POWER_OF_TWO_WRAP,
        "A `clog2`-wide pointer wraps at a power of two that its depth generic may not be.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::INIT_RESET_MISMATCH,
        "A register's initial value differs from its reset value.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::BROKEN_SEQUENCE,
        "One assignment or association breaks the index pattern of its neighbors.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::UNREACHABLE_BRANCH,
        "An `elsif` repeats an earlier condition of its `if`, so its branch never runs.",
        Error,
        Error,
        true,
    ),
    rule(
        codes::BRANCH_CLONE,
        "An `if` does the same in every branch, or neighboring `case` alternatives repeat each other.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::SIGNED_RESIZE,
        "`resize` makes a signed value narrower, keeping the sign bit rather than truncating.",
        Warn,
        Warn,
        false,
    ),
    rule(
        codes::SIGNED_LOGICAL_SHIFT,
        "`srl` shifts a signed value, losing its sign.",
        Warn,
        Error,
        true,
    ),
    rule(
        codes::CONVERSION_OVERFLOW,
        "`to_integer` of more than 31 bits, or `to_unsigned`/`to_signed` of a value that does not fit.",
        Warn,
        Error,
        false,
    ),
    rule(
        codes::UNUSED_BITS,
        "Some bits of a vector signal are never read, or never assigned.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::PROCESS_RESTARTS,
        "A testbench process does not end with `wait;`, so it starts over.",
        Warn,
        Warn,
        true,
    ),
    rule(
        codes::UNBOUNDED_WAIT,
        "A testbench `wait until` or `wait on` has no timeout.",
        Info,
        Info,
        true,
    ),
    rule(
        codes::REDUNDANT_CONVERSION,
        "A conversion to the type a value already has, or through `integer` back to its own type.",
        Info,
        Warn,
        true,
    ),
    rule(
        codes::LOGIC_DEPTH,
        "A register has more levels of logic before it than its clock period allows (an estimate).",
        Off,
        Off,
        false,
    ),
    rule(
        codes::SWAPPED_ASSOCIATION,
        "Two named associations look swapped: each actual's name fits the other formal.",
        Off,
        Info,
        true,
    ),
    rule(
        codes::EXPENSIVE_OPERATOR,
        "`/`, `mod`, `rem` or `**` in RTL by a value that is not a constant power of two.",
        Info,
        Warn,
        false,
    ),
    rule(
        "verilog/blocking-in-clocked",
        "A clocked `always` block assigns a signal with a blocking assignment (`=`).",
        Warn,
        Warn,
        true,
    ),
    rule(
        "verilog/nonblocking-in-combinational",
        "A combinational `always` block uses a non-blocking assignment (`<=`).",
        Warn,
        Warn,
        true,
    ),
    rule(
        "verilog/mixed-assignments",
        "A variable is assigned with `=` in one place of the `always` blocks and with `<=` in another.",
        Warn,
        Warn,
        false,
    ),
    rule(
        "verilog/multiple-drivers",
        "A variable is assigned by more than one `always` block, or by a block and a continuous assignment, or a `wire` by more than one continuous assignment.",
        Warn,
        Error,
        false,
    ),
    rule(
        "verilog/implicit-net",
        "A name nothing declares is connected to a port or assigned, which declares an implicit 1-bit wire.",
        Warn,
        Error,
        false,
    ),
    rule(
        "verilog/unknown-module",
        "An instance names a module that no file of the project declares.",
        Info,
        Warn,
        false,
    ),
    rule(
        "verilog/unused-type",
        "A type declared in a module is never used.",
        Off,
        Warn,
        true,
    ),
    rule(
        "verilog/unconnected-input",
        "An instance leaves an input port of a project module without a default unconnected.",
        Off,
        Warn,
        false,
    ),
    rule(
        "verilog/default-nettype",
        "A module is not under `` `default_nettype none ``, so undeclared names become implicit wires.",
        Off,
        Warn,
        true,
    ),
    rule(
        "verilog/missing-include",
        "An `` `include `` names a file that is not in the file's directory, in `include_dirs` or among the files of the project.",
        Warn,
        Error,
        false,
    ),
    rule(
        "verilog/undefined-macro",
        "A macro is used that no `` `define `` before the use defines.",
        Warn,
        Error,
        false,
    ),
    rule(
        "verilog/unchecked-names",
        "The names of a module are not checked: it imports a package or includes a file the project does not have, or uses a macro nothing defines where a declaration goes.",
        Info,
        Warn,
        false,
    ),
    rule(
        "verilog/case-default",
        "A `case` in a combinational block has no `default` and does not list every value.",
        Off,
        Warn,
        false,
    ),
    rule(
        "verilog/casex",
        "A `casex` statement, which takes an `x` or `z` in its selector as matching anything.",
        Off,
        Warn,
        true,
    ),
    rule(
        "verilog/defparam",
        "A `defparam` sets a parameter of an instance from outside the instance.",
        Off,
        Warn,
        false,
    ),
    rule(
        "verilog/empty-statement",
        "A `;` on its own among the statements of a block.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/no-buffer-ports",
        "A port has mode `buffer`.",
        Warn,
        Warn,
        true,
    ),
    rule(
        "style/no-std-logic-arith",
        "The non-standard Synopsys packages (`std_logic_arith`, `std_logic_unsigned`, `std_logic_signed`) are used instead of `numeric_std`.",
        Warn,
        Warn,
        true,
    ),
    rule(
        "style/line-length",
        "A line is longer than `max` columns (default 120).",
        Off,
        Warn,
        false,
    ),
    rule(
        "style/trailing-whitespace",
        "A line ends with spaces or tabs.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/tabs",
        "A line is indented with tabs.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/case-others",
        "A `case` statement has no `when others` alternative.",
        Warn,
        Warn,
        true,
    ),
    rule(
        "style/process-label",
        "A process has no label.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/positional-association",
        "An instantiation maps ports or generics by position.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/clock-edge",
        "A clock edge is tested with `clk'event` instead of `rising_edge` or `falling_edge`.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/file-name",
        "A file's name differs from the name of the primary unit it declares.",
        Off,
        Warn,
        false,
    ),
    rule(
        codes::IDENTIFIER_CASE,
        "A name is written with another case than its declaration.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/boolean-comparison",
        "A boolean is compared with `true` or `false`.",
        Off,
        Warn,
        true,
    ),
    rule(
        "style/magic-number",
        "A number other than those of `allow` is written in a statement instead of a named constant.",
        Off,
        Off,
        false,
    ),
    rule(
        "style/file-header",
        "The comments at the top of a file do not match the `pattern` option.",
        Off,
        Off,
        false,
    ),
    rule(
        "style/one-unit-per-file",
        "A file declares more than one primary unit.",
        Off,
        Warn,
        false,
    ),
    rule(
        "style/generic-default",
        "A generic of an entity or component has no default value.",
        Off,
        Info,
        false,
    ),
    rule(
        "style/port-order",
        "A clock or reset port comes after another port.",
        Off,
        Info,
        false,
    ),
    rule(
        "style/process-all",
        "A combinational process lists its signals instead of using `process (all)` (VHDL-2008).",
        Off,
        Info,
        true,
    ),
    rule(
        "style/shared-variable",
        "A shared variable is declared (of a protected type too with the `protected` option).",
        Off,
        Warn,
        false,
    ),
    rule(
        vfl_vendor::rules::SYNTAX,
        "A vendor file (`.qsf`, `.qip`, `.sdc`, `.xdc`, `.tcl`) has an unbalanced brace, quote or bracket.",
        Error,
        Error,
        false,
    ),
    rule(
        vfl_vendor::rules::UNKNOWN_COMMAND,
        "A vendor file calls a command that is a near miss of a known one (any unknown command with the `strict` option).",
        Warn,
        Warn,
        true,
    ),
    rule(
        vfl_vendor::rules::UNKNOWN_OPTION,
        "A vendor file passes an option the command does not take.",
        Warn,
        Error,
        true,
    ),
    rule(
        vfl_vendor::rules::MISSPELLED_NAME,
        "A Quartus assignment or Vivado property name is a near miss of a known one.",
        Warn,
        Error,
        true,
    ),
    rule(
        vfl_vendor::rules::MISSING_ARGUMENT,
        "A vendor file command lacks a required option or value.",
        Error,
        Error,
        false,
    ),
    rule(
        vfl_vendor::rules::MISSING_FILE,
        "A vendor file names a source, IP or script file that does not exist.",
        Error,
        Error,
        false,
    ),
    rule(
        vfl_vendor::rules::DUPLICATE_ASSIGNMENT,
        "A vendor file sets the same assignment, property or clock twice.",
        Warn,
        Warn,
        true,
    ),
    rule(
        vfl_vendor::rules::PIN_CONFLICT,
        "A vendor file assigns one pin to two ports.",
        Error,
        Error,
        false,
    ),
    rule(
        vfl_vendor::rules::UNKNOWN_PORT,
        "A vendor file constrains a port the top-level entity or module does not have.",
        Info,
        Warn,
        false,
    ),
    rule(
        codes::INFERENCE,
        "A memory reset, read without a clock, multiplication or shift register the target device cannot build from its RAM, DSP or SRL blocks.",
        Warn,
        Warn,
        false,
    ),
    rule(
        extra_codes::READ_ONLY_TARGET,
        "An input port, a constant, a generic, an `in` parameter or a loop or generate parameter is assigned.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::ASSIGNMENT_KIND,
        "A signal is assigned with `:=` or a variable with `<=`.",
        Error,
        Error,
        true,
    ),
    rule(
        extra_codes::MISPLACED_STATEMENT,
        "A `return` is outside a subprogram, an `exit` or `next` outside a loop, or a declaration or statement stands where the language allows none of its kind.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::RETURN_VALUE,
        "A function returns without a value or has no `return`, or a procedure returns a value.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::COMPONENT_MISMATCH,
        "A component declaration does not match the entity it binds to: ports, generics, modes or types differ.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::MISSING_WAIT,
        "A process has neither a sensitivity list nor a `wait`, so simulation loops forever at time 0.",
        Error,
        Error,
        true,
    ),
    rule(
        extra_codes::WAIT_IN_SENSITIZED_PROCESS,
        "A process with a sensitivity list contains a `wait`.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::HIDDEN_DECLARATION,
        "A declaration hides an object of the same name declared around it.",
        Info,
        Warn,
        false,
    ),
    rule(
        extra_codes::CLOCK_AS_DATA,
        "A clock's value is used in logic instead of clocking registers.",
        Warn,
        Warn,
        false,
    ),
    rule(
        extra_codes::UNCONSTRAINED_INTEGER,
        "A signal or port of RTL code is an integer without a range, which synthesis makes 32 bits wide.",
        Info,
        Warn,
        false,
    ),
    rule(
        extra_codes::MIXED_CLOCK_EDGES,
        "A clock is used on its rising edge in some processes and its falling edge in others.",
        Warn,
        Warn,
        false,
    ),
    rule(
        extra_codes::END_NAME,
        "The name after `end` is not the name of the unit, subprogram, type or labelled statement it closes.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::NO_VALUE,
        "A unit or a label is used where a value is expected.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::ALIAS,
        "The subtype indication of an alias is not of the type of the object it names, or names no object.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::STATIC_NAME,
        "A name that must be static (in a sensitivity list, a port actual or an aggregate target) has an index that reads a variable, signal, port or loop parameter.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::GATED_CLOCK,
        "A clock is made by logic (a gated or derived clock).",
        Warn,
        Warn,
        false,
    ),
    rule(
        extra_codes::RESET_SOURCE,
        "An asynchronous reset comes from logic, or from a register of another clock domain without a synchronizer.",
        Warn,
        Error,
        false,
    ),
    rule(
        extra_codes::IMPURE_FUNCTION,
        "A pure function uses a signal, variable or file declared outside it, or calls an impure function.",
        Error,
        Error,
        true,
    ),
    rule(
        extra_codes::CIRCULAR_DEPENDENCY,
        "Packages depend on each other in a cycle.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::MISSING_BODY,
        "A package declares a subprogram, a deferred constant or a protected type that no package body completes, or a subprogram declared elsewhere has no body beside it.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::ASSOCIATION,
        "A positional association follows a named one, a map has more positional associations than the unit has ports or generics, or an aggregate misplaces `others` or writes a choice twice.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::AMBIGUOUS_CALL,
        "A call names subprograms of two packages with the same parameter and result types.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::CONFIGURATION,
        "A configuration names an entity, architecture, instance or component that does not match the design.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::ATTRIBUTE_SPECIFICATION,
        "An attribute specification names an item of another class, or is not where the item is declared.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::CONSTRAINT,
        "A subtype indication has too many or too few index ranges, or a constraint of the wrong kind. The bounds of a range type or of an array index are not of one numeric or discrete type.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::TYPE_USE,
        "An access, file or protected type is used where the language allows none: a constant, a signal, an attribute, the elements of a file.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::INTERFACE_OBJECT,
        "A port, generic or parameter has a class or a mode it cannot have, an attribute of it is read that cannot be, or a subprogram named by an operator symbol cannot be that operator.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::CONFORMANCE,
        "A subprogram body does not repeat the specification of its declaration, or the full declaration of a deferred constant its subtype.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::CONFLICTING_USE,
        "Two use clauses make the same name visible from two packages, so neither is.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::DECLARED_BEFORE,
        "An architecture or package body comes before its entity or package in the same file.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::STANDARD_FEATURE,
        "Code needs a later VHDL standard than the one configured: an output port is read before VHDL-2008.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::SENSITIVITY_LIST_FORM,
        "A sensitivity list is empty or names a signal twice.",
        Warn,
        Warn,
        true,
    ),
    rule(
        extra_codes::INFINITE_LOOP,
        "A loop without `while` or `for` is empty, or has no `exit`, `return` or `wait` and never ends.",
        Warn,
        Error,
        false,
    ),
    rule(
        extra_codes::STATIC_CONDITION,
        "A condition or assertion compares constants, so its value is known before simulation.",
        Info,
        Warn,
        false,
    ),
    rule(
        extra_codes::POSTPONED_DELTA,
        "A postponed process assigns a signal without a delay.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::PORT_BOUNDS,
        "An integer port is associated with an object whose range is wider than the port's.",
        Warn,
        Warn,
        false,
    ),
    rule(
        extra_codes::DEFAULT_ASSOCIATION,
        "An input port is left to its default value in an instantiation.",
        Off,
        Info,
        false,
    ),
    rule(
        extra_codes::STATE_TYPE,
        "A state register is a vector of named constants instead of an enumeration.",
        Off,
        Info,
        false,
    ),
    rule(
        extra_codes::UNNEEDED_OTHERS,
        "A `case` has `when others` though its choices cover every value.",
        Off,
        Off,
        true,
    ),
    rule(
        extra_codes::MODE_VIEW,
        "A VHDL-2019 mode view leaves out record elements or gives one mode `linkage`.",
        Error,
        Error,
        false,
    ),
    rule(
        extra_codes::SUPERFLUOUS_RESET,
        "A signal is reset but never assigned on the clock edge.",
        Info,
        Warn,
        true,
    ),
    rule(
        extra_codes::MULTI_BIT_SYNCHRONIZER,
        "A vector registered on one clock is copied into another clock domain bit by bit.",
        Warn,
        Warn,
        false,
    ),
    rule(
        extra_codes::UNREGISTERED_OUTPUT,
        "An output port is driven by combinational logic rather than a register.",
        Off,
        Info,
        false,
    ),
    rule(
        extra_codes::INTERNAL_TRISTATE,
        "An internal signal is assigned `'Z'`.",
        Warn,
        Warn,
        false,
    ),
    rule(
        extra_codes::METAVALUE_ASSIGNMENT,
        "RTL code assigns a metavalue: `'X'`, `'U'`, `'W'` or `'-'`.",
        Off,
        Info,
        false,
    ),
    rule(
        extra_codes::UNSAFE_FSM,
        "A state machine has no safe encoding attribute.",
        Off,
        Info,
        false,
    ),
    rule(
        extra_codes::ASSOCIATION_ORDER,
        "Named associations are not in the order of the declarations.",
        Off,
        Info,
        true,
    ),
    rule(
        crate::structure::NESTING_DEPTH,
        "Statements are nested deeper than `max` (5).",
        Off,
        Warn,
        false,
    ),
    rule(
        crate::structure::MULTIPLE_DECLARATIONS,
        "A declaration declares several objects.",
        Off,
        Info,
        true,
    ),
    rule(
        extra_codes::OTHERS_POSITION,
        "`others` is not the last choice, or is combined with other choices.",
        Error,
        Error,
        false,
    ),
    rule(
        crate::structure::UNNEEDED_LIBRARY,
        "A library clause names `work` or `std`, or a library nothing uses.",
        Warn,
        Warn,
        true,
    ),
    rule(
        crate::structure::DEPRECATED_PACKAGE,
        "A use clause names a deprecated or non-IEEE package of the `ieee` library, or one of a later standard.",
        Warn,
        Warn,
        true,
    ),
    rule(
        crate::structure::RESERVED_WORD,
        "A name is a reserved word of a later VHDL standard, or an entity or port name is a SystemVerilog keyword.",
        Info,
        Warn,
        false,
    ),
    rule(
        crate::structure::OPERATOR_PRECEDENCE,
        "An operator's precedence differs from what the expression suggests: `not a = b`, `a sll n + 1`.",
        Info,
        Warn,
        true,
    ),
    rule(
        crate::structure::NESTED_COMMENT,
        "A block comment contains `/*`.",
        Warn,
        Warn,
        false,
    ),
    rule(
        crate::structure::LITERAL_FORM,
        "An integer literal has a negative exponent, or a range is in parentheses.",
        Warn,
        Error,
        true,
    ),
    rule(
        crate::structure::RANGE_DIRECTION,
        "A vector's range goes in the other direction than the project's (`downto` by default).",
        Off,
        Info,
        true,
    ),
    rule(
        crate::structure::PROHIBITED,
        "The code uses a keyword, operator, attribute or pragma the `prohibited` options list.",
        Off,
        Off,
        false,
    ),
    rule(
        crate::structure::UNKNOWN_PRAGMA,
        "A `-- synthesis` or `-- pragma` comment has a directive tools do not know.",
        Warn,
        Warn,
        true,
    ),
    rule(
        crate::structure::MISSING_LABEL,
        "A statement of a kind the `statements` option lists has no label.",
        Off,
        Info,
        true,
    ),
    rule(
        crate::structure::ENCRYPTED_FILE,
        "A file contains encrypted (IEEE 1735) code, which is not checked.",
        Info,
        Info,
        false,
    ),
    rule(
        crate::structure::SECONDARY_UNIT_FILE,
        "An architecture or package body is away from its primary unit, in a file whose name does not name it.",
        Off,
        Info,
        false,
    ),
];

/// The kinds of declaration `naming/<kind>` rules apply to. They are off
/// until configured: setting options (`{ prefix = "s_" }`) turns one on
/// at `warn`.
pub const NAMING_KINDS: &[(&str, &str)] = &[
    ("entity", "entities"),
    ("architecture", "architectures"),
    ("package", "packages"),
    ("component", "components"),
    ("signal", "signals"),
    ("variable", "variables"),
    ("constant", "constants"),
    ("generic", "generics"),
    ("port", "ports (all modes)"),
    ("input-port", "ports of mode `in`"),
    ("output-port", "ports of mode `out` or `buffer`"),
    ("inout-port", "ports of mode `inout`"),
    ("type", "types"),
    ("subtype", "subtypes"),
    ("function", "functions"),
    ("procedure", "procedures"),
    ("alias", "aliases"),
    ("process", "process labels"),
    ("instance", "instance labels"),
    ("generate", "generate statement labels"),
    ("module", "Verilog modules, interfaces and programs"),
    ("parameter", "Verilog parameters"),
    ("task", "Verilog tasks"),
    (
        "interface",
        "Verilog interfaces (`naming/module` when not set)",
    ),
    ("enum-member", "Verilog names of an `enum`"),
    ("genvar", "Verilog genvars"),
    ("modport", "Verilog modports"),
    ("macro", "Verilog macros (`` `define ``)"),
];

/// Looks up a rule by id.
pub fn find(id: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.id == id)
}

/// Whether `id` names a rule (including `naming/<kind>`).
pub fn exists(id: &str) -> bool {
    find(id).is_some()
        || id
            .strip_prefix("naming/")
            .is_some_and(|kind| NAMING_KINDS.iter().any(|(k, _)| *k == kind))
}

/// The configured level of rule `id`.
pub fn level(config: &LintConfig, id: &str) -> Level {
    level_with(config, id, || preset_level(config.preset, id))
}

/// The level of a rule of [`RULES`], without looking it up by id.
pub(crate) fn rule_level(config: &LintConfig, rule: &Rule) -> Level {
    level_with(config, rule.id, || match config.preset {
        Preset::None if rule.id == "syntax/error" || rule.id == vfl_vendor::rules::SYNTAX => Error,
        Preset::None => Off,
        Preset::Recommended => rule.recommended,
        Preset::Strict => rule.strict,
    })
}

fn level_with(config: &LintConfig, id: &str, preset: impl Fn() -> Level) -> Level {
    if let Some(setting) = config.rules.get(id) {
        match setting {
            RuleSetting::Level(level) => return *level,
            RuleSetting::Detailed {
                level: Some(level), ..
            } => return *level,
            // Options without a level turn a rule on.
            RuleSetting::Detailed { level: None, .. } => {
                let default = preset();
                return if default == Off { Warn } else { default };
            }
        }
    }
    preset()
}

fn preset_level(preset: Preset, id: &str) -> Level {
    let Some(rule) = find(id) else {
        return Off;
    };
    match preset {
        Preset::None if id == "syntax/error" || id == vfl_vendor::rules::SYNTAX => Error,
        Preset::None => Off,
        Preset::Recommended => rule.recommended,
        Preset::Strict => rule.strict,
    }
}

/// The options table of rule `id`, if it has one.
pub fn options<'a>(config: &'a LintConfig, id: &str) -> Option<&'a toml::Table> {
    match config.rules.get(id)? {
        RuleSetting::Detailed { options, .. } => Some(options),
        RuleSetting::Level(_) => None,
    }
}

/// What a quick fix associates a port with when no object of its name is
/// declared: the `undeclared` option of `sema/unassociated-port`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undeclared {
    /// `open` (the default).
    Open,
    /// The port's own name, to be replaced, for the ports that must be
    /// associated.
    Name,
}

/// The `undeclared` option of `sema/unassociated-port` in `config`, or what
/// is wrong with it.
pub fn undeclared(config: &LintConfig) -> Result<Undeclared, String> {
    let value =
        options(config, vfl_sema::codes::UNASSOCIATED_PORT).and_then(|o| o.get("undeclared"));
    match value.map(|v| v.as_str()) {
        None | Some(Some("open")) => Ok(Undeclared::Open),
        Some(Some("name")) => Ok(Undeclared::Name),
        _ => Err(format!(
            "`undeclared` of `{}` must be \"open\" or \"name\"",
            vfl_sema::codes::UNASSOCIATED_PORT
        )),
    }
}

/// The `clocked` option of `sema/missing-branch-assignment`: whether the
/// clocked branch of clocked processes is checked too.
pub fn clocked_branches(config: &LintConfig) -> Result<bool, String> {
    let value = options(config, codes::MISSING_BRANCH_ASSIGNMENT).and_then(|o| o.get("clocked"));
    match value {
        None => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| {
            format!(
                "`clocked` of `{}` must be true or false",
                codes::MISSING_BRANCH_ASSIGNMENT
            )
        }),
    }
}

/// The `resolved` option of `sema/multiple-drivers`: which signals of a
/// resolved type (`std_logic`) are reported.
pub fn resolved_drivers(config: &LintConfig) -> Result<ResolvedDrivers, String> {
    let value = options(config, codes::MULTIPLE_DRIVERS).and_then(|o| o.get("resolved"));
    match value.map(|v| v.as_str()) {
        None | Some(Some("rtl")) => Ok(ResolvedDrivers::Rtl),
        Some(Some("always")) => Ok(ResolvedDrivers::Always),
        Some(Some("never")) => Ok(ResolvedDrivers::Never),
        _ => Err(format!(
            "`resolved` of `{}` must be \"rtl\", \"always\" or \"never\"",
            codes::MULTIPLE_DRIVERS
        )),
    }
}

/// A boolean option of rule `id`, or `default` when it is not set.
pub fn bool_option(
    config: &LintConfig,
    id: &str,
    key: &str,
    default: bool,
) -> Result<bool, String> {
    match options(config, id).and_then(|o| o.get(key)) {
        None => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| format!("`{key}` of `{id}` must be true or false")),
    }
}

/// A string option of rule `id`.
pub fn string_option<'a>(
    config: &'a LintConfig,
    id: &str,
    key: &str,
) -> Result<Option<&'a str>, String> {
    match options(config, id).and_then(|o| o.get(key)) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(Some)
            .ok_or_else(|| format!("`{key}` of `{id}` must be a string")),
    }
}

/// The `allow` option of `style/magic-number`: the numbers that may be
/// written as they are.
pub fn magic_number_allow(config: &LintConfig) -> Result<Vec<i64>, String> {
    let id = "style/magic-number";
    let error = || format!("`allow` of `{id}` must be a list of integers");
    match options(config, id).and_then(|o| o.get("allow")) {
        None => Ok(vec![0, 1, 2]),
        Some(toml::Value::Array(values)) => values
            .iter()
            .map(|v| v.as_integer().ok_or_else(error))
            .collect(),
        Some(_) => Err(error()),
    }
}

/// Rule ids in `config` that do not exist.
pub fn unknown_rules(config: &LintConfig) -> Vec<String> {
    config
        .rules
        .keys()
        .filter(|id| !exists(id))
        .cloned()
        .collect()
}

/// The options rule `id` reads, besides `level`. Kept in step with the config
/// schema by `the_config_schema_lists_every_rule_option`.
fn known_options(id: &str) -> &'static [&'static str] {
    if id.starts_with("naming/") {
        return &["prefix", "suffix", "case", "pattern"];
    }
    match id {
        "project/layering" => &["deny"],
        "sema/unassociated-port" => &["undeclared"],
        "sema/width-mismatch" | "sema/index-range" | "sema/comparison-width" => &["generics"],
        "sema/missing-branch-assignment" => &["clocked"],
        "sema/multiple-drivers" => &["resolved"],
        "sema/unbounded-wait" => &["timeout", "message"],
        "sema/constant-condition" => &["constants"],
        "sema/unused-subprogram" => &["public"],
        "sema/logic-depth" => &["family", "clocks", "level-delay"],
        "style/line-length" | "style/nesting-depth" => &["max"],
        "style/identifier-case" => &["libraries"],
        "style/magic-number" => &["allow"],
        "style/file-header" => &["pattern"],
        "style/port-order" => &["clocks", "resets"],
        "style/shared-variable" => &["protected"],
        "style/missing-label" => &["statements"],
        "style/prohibited" => &["keywords", "operators", "attributes", "pragmas"],
        "style/range-direction" => &["direction"],
        "vendor/unknown-command" => &["strict"],
        "vendor/inference" => &["family"],
        _ => &[],
    }
}

/// Messages for the options in `config` that their (existing) rule does not have.
pub fn unknown_options(config: &LintConfig) -> Vec<String> {
    let mut out = Vec::new();
    for (id, setting) in &config.rules {
        let RuleSetting::Detailed { options, .. } = setting else {
            continue;
        };
        if !exists(id) {
            continue; // reported by `unknown_rules`
        }
        let known = known_options(id);
        for key in options.keys().filter(|k| !known.contains(&k.as_str())) {
            out.push(if known.is_empty() {
                format!("lint rule `{id}` has no option `{key}`; it only takes `level`")
            } else {
                format!(
                    "lint rule `{id}` has no option `{key}`; expected `level`, `{}`",
                    known.join("`, `")
                )
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_undeclared_option_is_checked() {
        let config = |toml: &str| -> LintConfig { toml::from_str(toml).unwrap() };
        assert_eq!(undeclared(&config("")), Ok(Undeclared::Open));
        let named = config("[rules]\n\"sema/unassociated-port\" = { undeclared = \"name\" }");
        assert_eq!(undeclared(&named), Ok(Undeclared::Name));
        let bad = config("[rules]\n\"sema/unassociated-port\" = { undeclared = \"x\" }");
        assert!(undeclared(&bad).is_err());
    }

    use super::*;

    #[test]
    fn the_clocked_option_is_checked() {
        let config = |toml: &str| -> LintConfig { toml::from_str(toml).unwrap() };
        assert_eq!(clocked_branches(&config("")), Ok(false));
        let on = config("[rules]\n\"sema/missing-branch-assignment\" = { clocked = true }");
        assert_eq!(clocked_branches(&on), Ok(true));
        assert_eq!(level(&on, codes::MISSING_BRANCH_ASSIGNMENT), Warn);
        let bad = config("[rules]\n\"sema/missing-branch-assignment\" = { clocked = 1 }");
        assert!(clocked_branches(&bad).is_err());
    }

    #[test]
    fn the_resolved_option_is_checked() {
        let config = |toml: &str| -> LintConfig { toml::from_str(toml).unwrap() };
        assert_eq!(resolved_drivers(&config("")), Ok(ResolvedDrivers::Rtl));
        let always = config("[rules]\n\"sema/multiple-drivers\" = { resolved = \"always\" }");
        assert_eq!(resolved_drivers(&always), Ok(ResolvedDrivers::Always));
        assert_eq!(level(&always, codes::MULTIPLE_DRIVERS), Warn);
        let never = config("[rules]\n\"sema/multiple-drivers\" = { resolved = \"never\" }");
        assert_eq!(resolved_drivers(&never), Ok(ResolvedDrivers::Never));
        let bad = config("[rules]\n\"sema/multiple-drivers\" = { resolved = true }");
        assert!(resolved_drivers(&bad).is_err());
    }

    #[test]
    fn levels_follow_presets_and_overrides() {
        let mut config = LintConfig::default();
        assert_eq!(level(&config, codes::UNRESOLVED_NAME), Error);
        assert_eq!(level(&config, codes::UNUSED_PORT), Off);
        config.preset = Preset::Strict;
        assert_eq!(level(&config, codes::UNUSED_PORT), Warn);
        config.preset = Preset::None;
        assert_eq!(level(&config, codes::UNRESOLVED_NAME), Off);
        assert_eq!(level(&config, "syntax/error"), Error);
        config.rules.insert(
            "naming/signal".into(),
            RuleSetting::Detailed {
                level: None,
                options: toml::Table::new(),
            },
        );
        assert_eq!(level(&config, "naming/signal"), Warn);
        config
            .rules
            .insert("style/tabs".into(), RuleSetting::Level(Error));
        assert_eq!(level(&config, "style/tabs"), Error);
    }

    #[test]
    fn rule_ids_are_unique_and_well_formed() {
        for (i, rule) in RULES.iter().enumerate() {
            assert!(rule.id.contains('/'), "{}", rule.id);
            assert!(
                RULES[i + 1..].iter().all(|r| r.id != rule.id),
                "{}",
                rule.id
            );
        }
        assert!(exists("naming/signal"));
        assert!(!exists("naming/nothing"));
    }

    #[test]
    fn ai_guide_examples_are_valid_configs() {
        // Assistants copy these blocks, so a renamed key or rule must fail here.
        let doc = include_str!("../../../docs/ai.md").replace("\r\n", "\n");
        let blocks: Vec<&str> = doc
            .split("```toml\n")
            .skip(1)
            .map(|b| b.split("```").next().unwrap())
            .collect();
        assert!(blocks.len() >= 5, "docs/ai.md lost its examples");
        for block in blocks {
            // `root` and `extends` are read by the layering, not by `Config`.
            let block: String = block
                .lines()
                .filter(|l| !l.starts_with("root =") && !l.starts_with("extends ="))
                .map(|l| format!("{l}\n"))
                .collect();
            let config = vfl_config::Config::from_toml_str(&block)
                .unwrap_or_else(|e| panic!("docs/ai.md example does not load: {e}\n{block}"));
            assert_eq!(unknown_rules(&config.lint), Vec::<String>::new(), "{block}");
        }
        // Rule ids quoted in the key table, such as `"sema/unused-signal" = "off"`.
        for id in doc.split('"').skip(1).step_by(2) {
            if id.contains('/') && !id.contains(['*', ' ', '.']) && find(id).is_none() {
                assert!(
                    id.starts_with("naming/"),
                    "docs/ai.md names unknown rule {id}"
                );
            }
        }
    }

    /// The sources of the Verilog rules.
    const VERILOG_SOURCES: &[&str] = &[
        include_str!("verilog/mod.rs"),
        include_str!("verilog/clocks.rs"),
        include_str!("verilog/statements.rs"),
        include_str!("verilog/style.rs"),
        include_str!("verilog/fsm.rs"),
        include_str!("verilog/instances.rs"),
        include_str!("verilog/members.rs"),
        include_str!("verilog/names.rs"),
        include_str!("verilog/procedures.rs"),
        include_str!("verilog/width.rs"),
    ];

    #[test]
    fn the_rules_of_verilog_files_are_listed() {
        for rule in RULES.iter().filter(|r| !r.id.starts_with("verilog/")) {
            // Written as its id, or as the constant named after it.
            let name = rule.id.split('/').nth(1).unwrap();
            let name = name.to_uppercase().replace('-', "_");
            let constants = [format!("codes::{name}"), format!("structure::{name}")];
            let literal = format!("\"{}\"", rule.id);
            let reported = VERILOG_SOURCES
                .iter()
                .any(|s| constants.iter().any(|c| s.contains(c)) || s.contains(&literal));
            // Parse errors are reported for every language.
            let reported = reported || rule.id == "syntax/error";
            assert_eq!(rule.verilog(), reported, "{}", rule.id);
        }
        for id in VERILOG {
            assert!(find(id).is_some(), "{id}");
        }
        for kind in VERILOG_NAMING_KINDS {
            let literal = format!("\"{kind}\"");
            assert!(NAMING_KINDS.iter().any(|(k, _)| k == kind), "{kind}");
            let sources = [
                include_str!("verilog/names.rs"),
                include_str!("verilog/mod.rs"),
            ];
            assert!(
                sources.iter().any(|s| s.contains(&literal)),
                "naming/{kind}"
            );
        }
    }

    #[test]
    fn the_rules_of_verilog_files_say_what_they_report_there() {
        let doc = include_str!("../../../docs/lints.md").replace("\r\n", "\n");
        let section = doc
            .split("\n## Verilog and SystemVerilog\n")
            .nth(1)
            .unwrap();
        for id in VERILOG {
            assert!(
                section
                    .lines()
                    .any(|l| l.starts_with("| ") && l.contains(&format!("[`{id}`]"))),
                "the Verilog table of docs/lints.md has no row for {id}"
            );
        }
    }

    #[test]
    fn every_rule_is_documented_with_its_levels() {
        // Git may check the doc out with CRLF line endings on Windows.
        let doc = include_str!("../../../docs/lints.md").replace("\r\n", "\n");
        let name = |level: Level| format!("{level:?}").to_ascii_lowercase();
        for rule in RULES {
            assert!(
                doc.contains(&format!("\n### `{}`\n", rule.id)),
                "docs/lints.md has no section for {}",
                rule.id
            );
            let row = doc
                .lines()
                .find(|l| l.starts_with(&format!("| [`{}`]", rule.id)))
                .unwrap_or_else(|| panic!("docs/lints.md has no summary row for {}", rule.id));
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            assert_eq!(cells[2], name(rule.recommended), "{}", rule.id);
            assert_eq!(cells[3], name(rule.strict), "{}", rule.id);
            assert_eq!(cells[4].is_empty(), !rule.fixable, "{}", rule.id);
        }
        for (kind, _) in NAMING_KINDS {
            assert!(
                doc.contains(&format!("| `naming/{kind}` |")),
                "docs/lints.md does not list naming/{kind}"
            );
        }
    }

    #[test]
    fn the_config_schema_lists_every_rule_option() {
        let schema: serde_json::Value = serde_json::from_str(include_str!(
            "../../../editors/vscode/schemas/vfl.schema.json"
        ))
        .unwrap();
        let listed = schema["properties"]["lint"]["properties"]["rules"]["properties"]
            .as_object()
            .unwrap();
        for (id, rule) in listed {
            let table = rule["anyOf"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["type"] == "object")
                .unwrap();
            let mut options: Vec<&str> = table["properties"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .filter(|k| *k != "level")
                .collect();
            let mut known = known_options(id).to_vec();
            options.sort_unstable();
            known.sort_unstable();
            assert_eq!(options, known, "options of {id}");
        }
    }

    #[test]
    fn unknown_options_are_reported() {
        let config: LintConfig = toml::from_str(
            "[rules]\n\"naming/signal\" = { prefx = \"s_\" }\n\
             \"style/line-length\" = { level = \"error\", max = 100 }\n\
             \"sema/unused-signal\" = { level = \"warn\", max = 1 }\n\
             \"sema/nope\" = { x = 1 }",
        )
        .unwrap();
        let mut messages = unknown_options(&config);
        messages.sort();
        assert_eq!(
            messages,
            [
                "lint rule `naming/signal` has no option `prefx`; expected `level`, `prefix`, `suffix`, `case`, `pattern`",
                "lint rule `sema/unused-signal` has no option `max`; it only takes `level`",
            ]
        );
    }

    #[test]
    fn the_config_schema_lists_every_rule() {
        let schema: serde_json::Value = serde_json::from_str(include_str!(
            "../../../editors/vscode/schemas/vfl.schema.json"
        ))
        .unwrap();
        let listed = schema["properties"]["lint"]["properties"]["rules"]["properties"]
            .as_object()
            .unwrap();
        let ids: Vec<String> = RULES
            .iter()
            .map(|rule| rule.id.to_string())
            .chain(
                NAMING_KINDS
                    .iter()
                    .map(|(kind, _)| format!("naming/{kind}")),
            )
            .collect();
        for id in &ids {
            assert!(
                listed.contains_key(id),
                "editors/vscode/schemas/vfl.schema.json does not list {id}"
            );
        }
        for id in listed.keys() {
            assert!(
                ids.contains(id),
                "editors/vscode/schemas/vfl.schema.json lists {id}, which is not a rule"
            );
        }
    }
}
