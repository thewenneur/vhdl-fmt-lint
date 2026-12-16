//! Statements and names the language does not allow, which compilers
//! reject and the rest of the analysis does not report.

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_syntax::green_walk::ChildTokens;
use vfl_syntax::{SyntaxKind, SyntaxNode, TextRange};

use super::{Enabled, Unit, extra_codes as codes, token, trimmed};

use crate::analysis::Analysis;
use crate::decl::{Access, Decl, DeclId, DeclKind, FileId, Mode, Target};
use crate::diagnostic::{Diagnostic, Edit, Fix};

pub(super) fn check(u: &Unit, out: &mut Vec<Diagnostic>) {
    if u.on(codes::READ_ONLY_TARGET) {
        read_only_targets(u, out);
        call_actuals(u, out);
    }
    if u.on(codes::STANDARD_FEATURE) && u.standard < vfl_syntax::Standard::Vhdl2008 {
        output_reads(u, out);
        bit_conditions(u, out);
    }
    if u.on(codes::READ_ONLY_TARGET) || u.on(codes::STANDARD_FEATURE) {
        port_actuals(u, out);
    }
    if u.on(codes::OTHERS_POSITION) {
        others_positions(u, out);
    }
    if u.on(codes::ALIAS) {
        for node in u.nodes(SyntaxKind::ALIAS_DECL) {
            alias(u, node, out);
        }
    }
    if u.on(codes::STATIC_NAME) || u.on(codes::ASSOCIATION) {
        static_names(u, out);
    }
    if u.on(codes::ASSOCIATION) {
        call_classes(u, out);
    }
    let kind = u.on(codes::ASSIGNMENT_KIND);
    let misplaced = u.on(codes::MISPLACED_STATEMENT);
    let returns = u.on(codes::RETURN_VALUE);
    let impure = u.on(codes::IMPURE_FUNCTION);
    let association = u.on(codes::ASSOCIATION);
    let attributes = u.on(codes::ATTRIBUTE_SPECIFICATION);
    let constraint = u.on(codes::CONSTRAINT);
    let view = u.on(codes::MODE_VIEW);
    if kind || misplaced || returns || impure || association || attributes || constraint || view {
        use SyntaxKind::*;
        if kind {
            for node in u
                .nodes(VARIABLE_ASSIGN_STMT)
                .iter()
                .chain(u.nodes(SIGNAL_ASSIGN_STMT))
            {
                assignment_kind(u, node, out);
            }
        }
        if misplaced {
            misplaced_declarations(u, out);
        }
        if misplaced || returns {
            for node in u.nodes(RETURN_STMT) {
                return_statement(u, node, misplaced, returns, out);
            }
        }
        if misplaced {
            for node in u.nodes(EXIT_STMT).iter().chain(u.nodes(NEXT_STMT)) {
                loop_control(u, node, out);
            }
        }
        for node in u.nodes(SUBPROGRAM_BODY) {
            if returns {
                function_returns(u, node, out);
            }
            if impure {
                pure_function(u, node, out);
            }
        }
        if association {
            for node in u
                .nodes(PORT_MAP_ASPECT)
                .iter()
                .chain(u.nodes(GENERIC_MAP_ASPECT))
            {
                if let Some(list) = node.children().find(|n| n.kind() == ASSOCIATION_LIST) {
                    associations(u, &list, out);
                }
            }
        }
        if association {
            for node in u.nodes(AGGREGATE) {
                aggregate(u, node, out);
            }
        }
        if attributes {
            for node in u.nodes(ATTRIBUTE_SPEC) {
                attribute_spec(u, node, out);
            }
            attribute_order(u, out);
        }
        if constraint {
            for node in u.nodes(SUBTYPE_INDICATION) {
                constraints(u, node, out);
            }
            for node in u.nodes(RANGE_TYPE_DEF) {
                range_type(u, node, out);
            }
            for node in u.nodes(PHYSICAL_TYPE_DEF) {
                units(node, u, out);
            }
            for node in u.nodes(ARRAY_TYPE_DEF) {
                array_indexes(u, node, out);
            }
            if u.standard < vfl_syntax::Standard::Vhdl2008 {
                for node in u
                    .nodes(ARRAY_TYPE_DEF)
                    .iter()
                    .chain(u.nodes(RECORD_TYPE_DEF))
                {
                    unconstrained_elements(u, node, out);
                }
            }
        }
        if view {
            for node in u.nodes(MODE_VIEW_DECL) {
                mode_view(u, node, out);
            }
        }
    }
    if u.on(codes::COMPONENT_MISMATCH) {
        components(u, out);
    }
    if u.on(codes::MISSING_BODY) {
        missing_bodies(u, out);
        local_bodies(u, out);
        incomplete_types(u, out);
    }
    if u.on(codes::CONFORMANCE) {
        conformance(u, out);
    }
    if u.on(codes::TYPE_USE) {
        type_use(u, out);
    }
    if u.on(codes::NO_VALUE) {
        no_values(u, out);
    }
    if u.on(codes::INTERFACE_OBJECT) {
        interface_objects(u, out);
    }
    if u.on(codes::CONFLICTING_USE) {
        conflicting_uses(u, out);
    }
    if u.on(codes::CONFIGURATION) {
        configuration(u, out);
    }
    if u.on(codes::END_NAME) {
        end_names(u, out);
    }
}

// ---- The name after `end` ------------------------------------------------------

/// What `end_names` checks, all in [`super::COLLECTED`].
const END_NAMED: &[SyntaxKind] = &[
    SyntaxKind::ENTITY_DECL,
    SyntaxKind::ARCHITECTURE_BODY,
    SyntaxKind::PACKAGE_DECL,
    SyntaxKind::PACKAGE_BODY,
    SyntaxKind::CONFIGURATION_DECL,
    SyntaxKind::CONTEXT_DECL,
    SyntaxKind::COMPONENT_DECL,
    SyntaxKind::SUBPROGRAM_BODY,
    SyntaxKind::RECORD_TYPE_DEF,
    SyntaxKind::PROTECTED_TYPE_DEF,
    SyntaxKind::PROTECTED_TYPE_BODY,
    SyntaxKind::PHYSICAL_TYPE_DEF,
    SyntaxKind::PROCESS_STMT,
    SyntaxKind::BLOCK_STMT,
    SyntaxKind::FOR_GENERATE_STMT,
    SyntaxKind::IF_GENERATE_STMT,
    SyntaxKind::CASE_GENERATE_STMT,
    SyntaxKind::LOOP_STMT,
    SyntaxKind::IF_STMT,
    SyntaxKind::CASE_STMT,
    SyntaxKind::SEQUENTIAL_BLOCK_STMT,
];

/// `end architecture rtl;`, `end process p;`, `end function f;`: the name that
/// closes a construct is the one that opens it.
fn end_names(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let designator = |k: SyntaxKind| matches!(k, IDENT | EXT_IDENT | STRING_LITERAL);
    // From the walk the other checks share: a walk of its own costs every edit 3 to 6%.
    let mut constructs: Vec<&SyntaxNode> = END_NAMED.iter().flat_map(|&k| u.nodes(k)).collect();
    constructs.sort_by_key(|n| n.text_range().start());
    for node in constructs {
        // The designator after the last `end` of the construct itself, looked for in
        // the green node: most constructs have none.
        let green = node.green();
        let kinds = || green.children().map(|c| SyntaxKind::from_raw(c.kind().0));
        let Some(end) = kinds().rposition(|k| k == END_KW) else {
            continue;
        };
        let Some(at) = kinds().skip(end + 1).position(designator) else {
            continue;
        };
        let Some(closing) = node
            .children_with_tokens()
            .nth(end + 1 + at)
            .and_then(|e| e.into_token())
        else {
            continue;
        };
        let opening = match node.kind() {
            ENTITY_DECL | ARCHITECTURE_BODY | PACKAGE_DECL | PACKAGE_BODY | CONFIGURATION_DECL
            | CONTEXT_DECL | COMPONENT_DECL => crate::syntax::designator(node),
            SUBPROGRAM_BODY => node
                .children()
                .find(|c| matches!(c.kind(), FUNCTION_SPEC | PROCEDURE_SPEC))
                .and_then(|spec| crate::syntax::designator(&spec)),
            RECORD_TYPE_DEF | PROTECTED_TYPE_DEF | PROTECTED_TYPE_BODY | PHYSICAL_TYPE_DEF => {
                node.parent().and_then(|p| crate::syntax::designator(&p))
            }
            PROCESS_STMT
            | BLOCK_STMT
            | FOR_GENERATE_STMT
            | IF_GENERATE_STMT
            | CASE_GENERATE_STMT
            | LOOP_STMT
            | IF_STMT
            | CASE_STMT
            | SEQUENTIAL_BLOCK_STMT => node
                .children()
                .find(|c| c.kind() == LABEL)
                .and_then(|label| crate::syntax::designator(&label)),
            _ => continue,
        };
        let key = crate::syntax::designator_key(&closing);
        let message = match &opening {
            Some(name) if crate::syntax::designator_key(name) == key => continue,
            Some(name) => format!(
                "`{}` closes what `{}` opens: the names must be the same",
                closing.text(),
                name.text()
            ),
            None => format!("`{}` closes a statement that has no label", closing.text()),
        };
        u.push(out, codes::END_NAME, closing.text_range(), message);
    }
}

// ---- E1: read-only targets ---------------------------------------------------

fn read_only_targets(u: &Unit, out: &mut Vec<Diagnostic>) {
    // Assignment targets only: the resolver also marks names inside a
    // target's index and the actuals of unresolved calls as writes.
    let assignments = u
        .nodes(SyntaxKind::SIGNAL_ASSIGN_STMT)
        .iter()
        .chain(u.nodes(SyntaxKind::VARIABLE_ASSIGN_STMT))
        .chain(u.nodes(SyntaxKind::SELECTED_ASSIGN_STMT));
    for statement in assignments {
        let Some((target, _)) = crate::rtl::assignment_target(statement) else {
            continue;
        };
        let Some((_, decl)) = u.target_object(&target) else {
            continue;
        };
        let what = match decl.kind {
            DeclKind::Port { mode: Mode::In, .. } => "an input port",
            DeclKind::Parameter { mode: Mode::In, .. } => "a parameter of mode `in`",
            DeclKind::Constant => "a constant",
            DeclKind::Generic { .. } => "a generic",
            DeclKind::LoopParameter => "a loop parameter",
            DeclKind::GenerateParameter => "a generate parameter",
            _ => continue,
        };
        u.push(
            out,
            codes::READ_ONLY_TARGET,
            trimmed(&target),
            format!("`{}` is {what} and cannot be assigned", decl.spelling),
        );
    }
}

/// A constant, generic, loop parameter or `in` parameter as the actual of
/// an `out` or `inout` parameter of the procedure a call names.
fn call_actuals(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let read_only = |kind: DeclKind| {
        matches!(
            kind,
            DeclKind::Parameter { mode: Mode::In, .. }
                | DeclKind::Constant
                | DeclKind::Generic { .. }
                | DeclKind::LoopParameter
                | DeclKind::GenerateParameter
        )
    };
    for call in u.nodes(PROCEDURE_CALL_STMT) {
        // Most calls name no such object: they are skipped without a walk.
        // The resolver marks the actuals of `out` parameters, and of calls it
        // could not resolve, as written.
        let names_one = u.refs_in(call.text_range()).iter().any(|r| {
            matches!(r.access, Access::Write | Access::ReadWrite)
                && super::single_decl(r)
                    .and_then(|id| u.decl(id))
                    .is_some_and(|d| read_only(d.kind))
        });
        if !names_one {
            continue;
        }
        let Some(head) = call.children().next().filter(|h| h.kind() == CALL_EXPR) else {
            continue;
        };
        let Some((_, procedure)) = head.children().next().and_then(|h| u.named(&h)) else {
            continue;
        };
        let (DeclKind::Procedure, Some(params)) = (procedure.kind, &procedure.params) else {
            continue;
        };
        let Some(list) = head.children().find(|c| c.kind() == ASSOCIATION_LIST) else {
            continue;
        };
        for (i, element) in list.children().enumerate() {
            let parts: Vec<SyntaxNode> = element.children().collect();
            let (param, actual) = match parts.as_slice() {
                [actual] => (params.get(i).copied(), actual),
                [formal, actual] => {
                    let key =
                        vfl_syntax::identifier_key(formal.text().to_string().trim()).to_string();
                    let named = params
                        .iter()
                        .find(|&&p| u.decl(p).is_some_and(|d| d.name == key));
                    (named.copied(), actual)
                }
                _ => continue,
            };
            let written = param.and_then(|p| u.decl(p)).is_some_and(|p| {
                matches!(
                    p.kind,
                    DeclKind::Parameter {
                        mode: Mode::Out | Mode::InOut | Mode::Buffer,
                        ..
                    }
                )
            });
            if !written {
                continue;
            }
            let Some((_, decl)) = u.target_object(actual) else {
                continue;
            };
            let what = match decl.kind {
                // shortcut: input ports are left out: a VHDL-2019 mode view read as VHDL-2008 looks like one; add them with a check of the standard if a design needs it.
                DeclKind::Parameter { mode: Mode::In, .. } => "a parameter of mode `in`",
                DeclKind::Constant => "a constant",
                DeclKind::Generic { .. } => "a generic",
                DeclKind::LoopParameter => "a loop parameter",
                DeclKind::GenerateParameter => "a generate parameter",
                _ => continue,
            };
            let message = format!(
                "`{}` is {what} and cannot be the actual of an `out` or `inout` parameter",
                decl.spelling
            );
            u.push(out, codes::READ_ONLY_TARGET, trimmed(actual), message);
        }
    }
}

/// A port of the unit as the actual of an instance's port whose mode it
/// cannot serve: an input for a port that is written, and before
/// VHDL-2008 an output for an `inout` or `buffer` port.
fn port_actuals(u: &Unit, out: &mut Vec<Diagnostic>) {
    let earlier = u.standard < vfl_syntax::Standard::Vhdl2008;
    for map in u.nodes(SyntaxKind::PORT_MAP_ASPECT) {
        // Not the port map of a binding indication, whose actuals are the
        // ports of a component.
        if map.parent().map(|p| p.kind()) != Some(SyntaxKind::COMPONENT_INSTANTIATION_STMT) {
            continue;
        }
        for r in u.refs_in(map.text_range()) {
            if !matches!(r.access, Access::Write | Access::ReadWrite) {
                continue;
            }
            let Some(decl) = super::single_decl(r).and_then(|id| u.decl(id)) else {
                continue;
            };
            let (code, message) = match decl.kind {
                DeclKind::Port { mode: Mode::In, .. } => (
                    codes::READ_ONLY_TARGET,
                    "is an input port and cannot be connected to a port that is written",
                ),
                DeclKind::Constant => (
                    codes::READ_ONLY_TARGET,
                    "is a constant and cannot be connected to a port that is written",
                ),
                DeclKind::Generic { .. } => (
                    codes::READ_ONLY_TARGET,
                    "is a generic and cannot be connected to a port that is written",
                ),
                DeclKind::LoopParameter => (
                    codes::READ_ONLY_TARGET,
                    "is a loop parameter and cannot be connected to a port that is written",
                ),
                DeclKind::GenerateParameter => (
                    codes::READ_ONLY_TARGET,
                    "is a generate parameter and cannot be connected to a port that is written",
                ),
                DeclKind::Port {
                    mode: Mode::Out, ..
                } if earlier && r.access == Access::ReadWrite => (
                    codes::STANDARD_FEATURE,
                    "is an output port: connecting it to an `inout` or `buffer` port requires VHDL-2008",
                ),
                _ => continue,
            };
            // The actual itself, not a name in its index: `arr(n)`.
            let before =
                &u.text[usize::from(map.text_range().start())..usize::from(r.range.start())];
            // shortcut: a unit with a `linkage` port, which takes any actual, is skipped whole; match formals to actuals if a design needs it.
            let linkage = |id: &DeclId| {
                u.decl(*id).is_none_or(|d| {
                    matches!(
                        d.kind,
                        DeclKind::Port {
                            mode: Mode::Linkage,
                            ..
                        }
                    )
                })
            };
            if u.on(code)
                && before.matches('(').count() == before.matches(')').count() + 1
                && map_interface(u, map).is_some_and(|ports| !ports.iter().any(linkage))
            {
                u.push(out, code, r.range, format!("`{}` {message}", decl.spelling));
            }
        }
        if u.on(codes::READ_ONLY_TARGET) {
            literal_actuals(u, map, out);
        }
    }
}

/// A literal as the actual of an instance's port that is written:
/// `o => '0'`.
fn literal_actuals(u: &Unit, map: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let Some(list) = map.children().find(|c| c.kind() == ASSOCIATION_LIST) else {
        return;
    };
    let literal = |n: &SyntaxNode| matches!(n.kind(), LITERAL | PHYSICAL_LITERAL);
    // Most port maps have no literal: they are skipped before the lookup
    // of the instantiated unit.
    if !list
        .children()
        .any(|e| e.children().last().is_some_and(|a| literal(&a)))
    {
        return;
    }
    let Some(ports) = map_interface(u, map) else {
        return;
    };
    for (i, element) in list.children().enumerate() {
        let parts: Vec<SyntaxNode> = element.children().collect();
        let (port, actual) = match parts.as_slice() {
            [actual] => (ports.get(i).copied(), actual),
            [formal, actual] => {
                let Some(name) = formal
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| matches!(t.kind(), IDENT | EXT_IDENT))
                else {
                    continue;
                };
                let key = vfl_syntax::identifier_key(name.text()).to_string();
                let named = ports
                    .iter()
                    .find(|&&p| u.decl(p).is_some_and(|d| d.name == key));
                (named.copied(), actual)
            }
            _ => continue,
        };
        if !literal(actual) {
            continue;
        }
        let written = port.and_then(|p| u.decl(p)).is_some_and(|p| {
            matches!(
                p.kind,
                DeclKind::Port {
                    mode: Mode::Out | Mode::InOut | Mode::Buffer,
                    ..
                }
            )
        });
        if written {
            let message = format!(
                "`{}` is a literal and cannot be connected to a port that is written",
                actual.text().to_string().trim()
            );
            u.push(out, codes::READ_ONLY_TARGET, trimmed(actual), message);
        }
    }
}

// ---- E16: features of a later standard ---------------------------------------

/// Conditions that are a `bit` or `std_ulogic` object: VHDL-2008 applies
/// `??` to them, earlier standards want a boolean.
// shortcut: only a condition that is a name; an expression of such a type (`a and b`) is not typed here.
fn bit_conditions(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let mut conditions = Vec::new();
    for node in u.nodes(IF_STMT) {
        let mut after = false;
        for e in node.children_with_tokens() {
            match e {
                rowan::NodeOrToken::Token(t) => after = matches!(t.kind(), IF_KW | ELSIF_KW),
                rowan::NodeOrToken::Node(n) if after => {
                    conditions.push(n);
                    after = false;
                }
                _ => {}
            }
        }
    }
    let first = |n: &SyntaxNode| n.children().next();
    conditions.extend(u.nodes(ASSERT_STMT).iter().filter_map(first));
    conditions.extend(u.nodes(WHILE_SCHEME).iter().filter_map(first));
    for condition in conditions.iter().filter(|c| c.kind() == NAME) {
        let Some((_, decl)) = u.named(condition) else {
            continue;
        };
        if !decl.kind.is_object() {
            continue;
        }
        let Some(base) = decl
            .subtype
            .and_then(|t| base_type(u, t))
            .and_then(|t| u.decl(t))
        else {
            continue;
        };
        if matches!(base.name.as_str(), "bit" | "std_ulogic")
            && u.analysis.files()[base.file as usize].builtin
        {
            let message = format!(
                "`{}` is of type `{}`: a condition of that type requires VHDL-2008",
                decl.spelling, base.spelling
            );
            u.push(out, codes::STANDARD_FEATURE, trimmed(condition), message);
        }
    }
}

/// Reads of `out` ports, which VHDL-2008 allows and earlier standards
/// do not.
fn output_reads(u: &Unit, out: &mut Vec<Diagnostic>) {
    for r in u.refs {
        // An actual whose direction is not known (the port map of a binding
        // indication) may only be written.
        if r.access != Access::Read {
            continue;
        }
        let Some(decl) = super::single_decl(r).and_then(|id| u.decl(id)) else {
            continue;
        };
        if matches!(
            decl.kind,
            DeclKind::Port {
                mode: Mode::Out,
                ..
            }
        ) {
            u.push(
                out,
                codes::STANDARD_FEATURE,
                r.range,
                format!(
                    "`{}` is an output port: reading it requires VHDL-2008",
                    decl.spelling
                ),
            );
        }
    }
}

// ---- E2: `:=` to a signal, `<=` to a variable --------------------------------

/// Actuals of the wrong class for a `signal` or `variable` parameter: a
/// signal given to a variable parameter, or a variable to a signal one.
// shortcut: only procedures declared in the same design unit, whose
// parameter classes can be read from the tree; widen if the class is ever
// kept on `Decl`.
fn call_classes(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    // Only calls by the name of a procedure of this unit are resolved.
    let local: Vec<String> = u
        .nodes(SUBPROGRAM_BODY)
        .iter()
        .filter_map(|b| b.first_child().filter(|s| s.kind() == PROCEDURE_SPEC))
        .filter_map(|spec| crate::syntax::designator(&spec))
        .map(|t| t.text().to_owned())
        .collect();
    if local.is_empty() {
        return;
    }
    let here = u.node.text_range();
    // Reading a class walks the tree: the same parameters come back often.
    let mut classes: FxHashMap<DeclId, &'static str> = FxHashMap::default();
    let mut class_of = |id: DeclId, decl: &Decl, mode: Mode| {
        *classes
            .entry(id)
            .or_insert_with(|| parameter_class(u, decl, mode))
    };
    for call in u.nodes(PROCEDURE_CALL_STMT) {
        let Some(head) = call.children().next().filter(|h| h.kind() == CALL_EXPR) else {
            continue;
        };
        let Some(name) = head.children().next() else {
            continue;
        };
        let called = name.first_token();
        if !called.is_some_and(|t| local.iter().any(|l| l.eq_ignore_ascii_case(t.text()))) {
            continue;
        }
        let Some((_, procedure)) = u.named(&name) else {
            continue;
        };
        let (DeclKind::Procedure, Some(params)) = (procedure.kind, &procedure.params) else {
            continue;
        };
        if procedure.file != u.file || !here.contains_range(procedure.range) {
            continue;
        }
        let Some(list) = head.children().find(|c| c.kind() == ASSOCIATION_LIST) else {
            continue;
        };
        for (i, element) in list.children().enumerate() {
            let parts: Vec<SyntaxNode> = element.children().collect();
            let (param, actual) = match parts.as_slice() {
                [actual] => (params.get(i).copied(), actual),
                [formal, actual] => {
                    let key =
                        vfl_syntax::identifier_key(formal.text().to_string().trim()).to_string();
                    let named = params
                        .iter()
                        .find(|&&p| u.decl(p).is_some_and(|d| d.name == key));
                    (named.copied(), actual)
                }
                _ => continue,
            };
            let Some((param_id, param)) = param.and_then(|p| Some((p, u.decl(p)?))) else {
                continue;
            };
            let DeclKind::Parameter { mode, .. } = param.kind else {
                continue;
            };
            let Some((id, decl)) = u.target_object(actual) else {
                continue;
            };
            let actual_class = match decl.kind {
                DeclKind::Signal | DeclKind::Port { .. } => "signal",
                DeclKind::Variable => "variable",
                DeclKind::Parameter { mode, .. } => class_of(id, decl, mode),
                _ => continue,
            };
            let formal = class_of(param_id, param, mode);
            if formal != "signal" && formal != "variable" {
                continue;
            }
            if actual_class.is_empty() || actual_class == formal {
                continue;
            }
            let message = format!(
                "`{}` is a {actual_class} and cannot be the actual of {formal} parameter `{}`",
                decl.spelling, param.spelling
            );
            u.push(out, codes::ASSOCIATION, trimmed(actual), message);
        }
    }
}

/// The class of a parameter of this file: the word that starts its
/// declaration, else `constant` for mode `in` and `variable` for the
/// others; empty when not known.
fn parameter_class(u: &Unit, decl: &Decl, mode: Mode) -> &'static str {
    use SyntaxKind::*;
    if decl.file != u.file {
        return "";
    }
    let Some(node) = interface_decl(u, decl) else {
        return "";
    };
    let word = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find_map(|t| match t.kind() {
            SIGNAL_KW => Some("signal"),
            VARIABLE_KW => Some("variable"),
            CONSTANT_KW => Some("constant"),
            FILE_KW => Some("file"),
            _ => None,
        });
    word.unwrap_or(if mode == Mode::In {
        "constant"
    } else {
        "variable"
    })
}

fn assignment_kind(u: &Unit, node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let Some(target) = node.children().find(|n| n.kind() != SyntaxKind::LABEL) else {
        return;
    };
    let Some((_, decl)) = u.target_object(&target) else {
        return;
    };
    let variable = node.kind() == SyntaxKind::VARIABLE_ASSIGN_STMT;
    let class = match decl.kind {
        DeclKind::Parameter { mode, .. } => parameter_class(u, decl, mode),
        _ => "",
    };
    let (wrong, right, what) = match decl.kind {
        DeclKind::Signal | DeclKind::Port { .. } if variable => {
            (SyntaxKind::COLON_EQ, "<=", "a signal")
        }
        DeclKind::Parameter { .. } if variable && class == "signal" => {
            (SyntaxKind::COLON_EQ, "<=", "a signal parameter")
        }
        DeclKind::Variable if !variable => (SyntaxKind::LTE, ":=", "a variable"),
        DeclKind::Parameter { .. } if !variable && class == "variable" => {
            (SyntaxKind::LTE, ":=", "a variable parameter")
        }
        _ => return,
    };
    let Some(op) = token(node, wrong) else {
        return;
    };
    // A signal assignment with a delay or several waveform elements has
    // no variable form.
    let fixable = variable
        || node
            .children()
            .find(|n| n.kind() == SyntaxKind::WAVEFORM)
            .is_some_and(|w| {
                w.children().count() == 1
                    && !w
                        .descendants_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::AFTER_KW)
            })
            && !node.has_child(|k| {
                matches!(
                    k,
                    SyntaxKind::DELAY_MECHANISM | SyntaxKind::CONDITIONAL_WAVEFORMS
                )
            });
    let message = format!("`{}` is {what}: assign it with `{right}`", decl.spelling);
    if fixable {
        u.push_fix(
            out,
            codes::ASSIGNMENT_KIND,
            op.text_range(),
            message,
            Fix {
                title: format!("Use `{right}`"),
                edits: vec![Edit {
                    range: op.text_range(),
                    text: right.into(),
                }],
                safe: true,
            },
        );
    } else {
        u.push(out, codes::ASSIGNMENT_KIND, op.text_range(), message);
    }
}

// ---- E3, E4: return, exit and next -------------------------------------------

/// The innermost subprogram body or process around a statement.
fn enclosing_body(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.ancestors().skip(1).find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::SUBPROGRAM_BODY | SyntaxKind::PROCESS_STMT
        )
    })
}

fn is_function(body: &SyntaxNode) -> bool {
    body.has_child(|k| k == SyntaxKind::FUNCTION_SPEC)
}

fn return_statement(
    u: &Unit,
    node: &SyntaxNode,
    misplaced: bool,
    returns: bool,
    out: &mut Vec<Diagnostic>,
) {
    let range = trimmed(node);
    match enclosing_body(node) {
        Some(body) if body.kind() == SyntaxKind::SUBPROGRAM_BODY => {
            if !returns {
                return;
            }
            let value = node.children().next().is_some();
            if is_function(&body) && !value {
                u.push(
                    out,
                    codes::RETURN_VALUE,
                    range,
                    "a function's `return` must give a value".into(),
                );
            } else if !is_function(&body) && value {
                u.push(
                    out,
                    codes::RETURN_VALUE,
                    range,
                    "a procedure's `return` cannot give a value".into(),
                );
            }
        }
        _ if misplaced => u.push(
            out,
            codes::MISPLACED_STATEMENT,
            range,
            "`return` outside a function or procedure".into(),
        ),
        _ => {}
    }
}

/// A declaration in a declarative part that allows none of its kind, and
/// a statement an entity cannot hold.
fn misplaced_declarations(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    for (region, place) in [
        (ENTITY_DECL, "an entity"),
        (ARCHITECTURE_BODY, "an architecture"),
        (BLOCK_STMT, "a block"),
        (GENERATE_BODY, "a generate statement"),
        (PACKAGE_DECL, "a package"),
        (PACKAGE_BODY, "a package body"),
        (PROCESS_STMT, "a process"),
        (SUBPROGRAM_BODY, "a subprogram"),
    ] {
        let sequential = matches!(region, PROCESS_STMT | SUBPROGRAM_BODY);
        for node in u.nodes(region) {
            for child in node.children() {
                let has = |kind| child.children_with_tokens().any(|t| t.kind() == kind);
                let message = match child.kind() {
                    VARIABLE_DECL if sequential == has(SHARED_KW) => {
                        if sequential {
                            format!("a shared variable cannot be declared in {place}")
                        } else {
                            format!("a variable declared in {place} must be `shared`")
                        }
                    }
                    SIGNAL_DECL if sequential || region == PACKAGE_BODY => {
                        format!("a signal cannot be declared in {place}")
                    }
                    COMPONENT_DECL
                        if sequential || matches!(region, ENTITY_DECL | PACKAGE_BODY) =>
                    {
                        format!("a component cannot be declared in {place}")
                    }
                    CONSTANT_DECL if region != PACKAGE_DECL && !has(COLON_EQ) => {
                        "a constant without value is declared in a package".to_owned()
                    }
                    SIGNAL_ASSIGN_STMT
                    | SELECTED_ASSIGN_STMT
                    | COMPONENT_INSTANTIATION_STMT
                    | BLOCK_STMT
                    | FOR_GENERATE_STMT
                    | IF_GENERATE_STMT
                    | CASE_GENERATE_STMT
                        if region == ENTITY_DECL =>
                    {
                        "an entity holds only assertions, passive procedure calls and \
                         passive processes"
                            .to_owned()
                    }
                    _ => continue,
                };
                u.push(out, codes::MISPLACED_STATEMENT, trimmed(&child), message);
            }
        }
    }
}

fn loop_control(u: &Unit, node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let in_loop = node
        .ancestors()
        .skip(1)
        .take_while(|n| {
            !matches!(
                n.kind(),
                SyntaxKind::SUBPROGRAM_BODY | SyntaxKind::PROCESS_STMT
            )
        })
        .any(|n| n.kind() == SyntaxKind::LOOP_STMT);
    if !in_loop {
        let what = if node.kind() == SyntaxKind::EXIT_STMT {
            "exit"
        } else {
            "next"
        };
        u.push(
            out,
            codes::MISPLACED_STATEMENT,
            trimmed(node),
            format!("`{what}` outside a loop"),
        );
    }
}

/// A function whose statements have no `return`.
fn function_returns(u: &Unit, body: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if !is_function(body) {
        return;
    }
    let has_return = u
        .nodes_in(SyntaxKind::RETURN_STMT, body.text_range())
        .iter()
        .any(|n| enclosing_body(n).as_ref() == Some(body));
    if !has_return {
        let range = body
            .children()
            .find(|n| n.kind() == SyntaxKind::FUNCTION_SPEC)
            .map_or_else(|| trimmed(body), |s| trimmed(&s));
        u.push(
            out,
            codes::RETURN_VALUE,
            range,
            "this function has no `return` statement".into(),
        );
    }
}

/// Declaring the function of `spec` `impure`, in its body and in its
/// declaration when that is in the same file (`None` when it is in
/// another: the two must agree).
fn impure_fix(u: &Unit, spec: &SyntaxNode, name: TextRange) -> Option<Fix> {
    let keyword = |text: &str, from: usize| -> Option<Edit> {
        let lower = text.get(from..)?.to_ascii_lowercase();
        let at = lower.find("function")?;
        let before = lower[..at].trim_end();
        Some(if before.ends_with("pure") && !before.ends_with("impure") {
            let start = from + before.len() - 4;
            Edit {
                range: TextRange::new((start as u32).into(), ((start + 4) as u32).into()),
                text: "impure".into(),
            }
        } else {
            Edit {
                range: TextRange::empty(((from + at) as u32).into()),
                text: "impure ".into(),
            }
        })
    };
    let text = &u.analysis.files().get(u.file as usize)?.text;
    let mut edits = vec![keyword(text, usize::from(spec.text_range().start()))?];
    // The body's name refers to the declaration of the package.
    for r in u.refs_in(name) {
        let Some(decl) = super::single_decl(r).and_then(|id| u.decl(id)) else {
            continue;
        };
        if decl.full_range.contains_range(name) {
            continue;
        }
        if decl.file != u.file {
            return None;
        }
        edits.push(keyword(text, usize::from(decl.full_range.start()))?);
    }
    Some(Fix {
        title: "Declare it `impure`".into(),
        edits,
        safe: true,
    })
}

// ---- E5: pure functions --------------------------------------------------------

fn pure_function(u: &Unit, body: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let Some(spec) = body
        .children()
        .find(|n| n.kind() == SyntaxKind::FUNCTION_SPEC)
    else {
        return;
    };
    if spec.has_child(|k| k == SyntaxKind::IMPURE_KW) {
        return;
    }
    // The function's own declaration, and the declarations inside it.
    let Some(name) = spec
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
    else {
        return;
    };
    let Some(function) = u.decl_at(name.text_range()) else {
        return;
    };
    let inside = |mut id: DeclId| {
        for _ in 0..32 {
            if id == function {
                return true;
            }
            let Some(parent) = u.decl(id).and_then(|d| d.parent) else {
                return false;
            };
            id = parent;
        }
        false
    };
    let mut reported = FxHashSet::default();
    let fix = std::cell::OnceCell::new();
    let fix = || {
        fix.get_or_init(|| impure_fix(u, &spec, name.text_range()))
            .clone()
    };
    let push = |out: &mut Vec<Diagnostic>, range, message| match fix() {
        Some(fix) => u.push_fix(out, codes::IMPURE_FUNCTION, range, message, fix),
        None => u.push(out, codes::IMPURE_FUNCTION, range, message),
    };
    // Not the parameter list: defaults are evaluated by the caller.
    let after_spec = TextRange::new(spec.text_range().end(), body.text_range().end());
    for r in u.refs_in(after_spec) {
        let Some(id) = super::single_decl(r) else {
            continue;
        };
        let Some(decl) = u.decl(id) else {
            continue;
        };
        let what = match decl.kind {
            DeclKind::Signal | DeclKind::Port { .. } => "signal",
            DeclKind::Variable => "variable",
            DeclKind::File => "file",
            DeclKind::Function => {
                // Calls of impure functions.
                let impure = u.analysis.files().get(decl.file as usize).is_some_and(|f| {
                    let start = usize::from(decl.full_range.start());
                    let end = usize::from(decl.range.start());
                    f.text
                        .get(start..end)
                        .is_some_and(|t| t.to_ascii_lowercase().contains("impure"))
                });
                if impure && !inside(id) && reported.insert(id) {
                    push(
                        out,
                        r.range,
                        format!(
                            "pure function `{}` calls the impure function `{}`",
                            function_name(u, function),
                            decl.spelling
                        ),
                    );
                }
                continue;
            }
            _ => continue,
        };
        if inside(id) || decl.kind == DeclKind::Variable && is_protected_member(u, decl) {
            continue;
        }
        if reported.insert(id) {
            push(
                out,
                r.range,
                format!(
                    "pure function `{}` uses the {what} `{}` declared outside it; declare it `impure`",
                    function_name(u, function),
                    decl.spelling
                ),
            );
        }
    }
}

fn function_name(u: &Unit, id: DeclId) -> String {
    u.decl(id).map_or_else(String::new, |d| d.spelling.clone())
}

fn is_protected_member(u: &Unit, decl: &Decl) -> bool {
    let mut parent = decl.parent;
    while let Some(id) = parent {
        let Some(p) = u.decl(id) else {
            return false;
        };
        if p.kind == DeclKind::ProtectedBody {
            return true;
        }
        parent = p.parent;
    }
    false
}

// ---- E8: associations ----------------------------------------------------------

/// The form of an aggregate: positional associations first, `others` last and
/// alone, and no choice written twice.
fn aggregate(u: &Unit, node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut report = |at: &SyntaxNode, message: &str| {
        u.push(out, codes::ASSOCIATION, trimmed(at), message.into());
    };
    let (mut named_seen, mut others_seen, mut positional_seen) = (false, false, false);
    let mut written: FxHashSet<String> = FxHashSet::default();
    for element in node
        .children()
        .filter(|n| n.kind() == SyntaxKind::ELEMENT_ASSOCIATION)
    {
        if others_seen {
            return report(&element, "no association can follow `others`");
        }
        let Some(choices) = element.children().find(|n| n.kind() == SyntaxKind::CHOICES) else {
            if named_seen {
                report(
                    &element,
                    "a positional association cannot follow a named one",
                );
                return;
            }
            positional_seen = true;
            continue;
        };
        named_seen = true;
        let others = choices.has_child(|k| k == SyntaxKind::OTHERS_KW);
        // A number, character or range cannot name a record element: this is
        // an array aggregate, whose associations are all positional or all named.
        if positional_seen
            && !others
            && choices
                .children()
                .any(|c| matches!(c.kind(), SyntaxKind::LITERAL | SyntaxKind::RANGE_EXPR))
        {
            return report(
                &choices,
                "an array aggregate is all positional or all named: only `others` can follow a positional association",
            );
        }
        if others && choices.has_child(|k| k == SyntaxKind::BAR) {
            return report(
                &choices,
                "`others` must be the only choice of its association",
            );
        }
        others_seen = others;
        for choice in choices.children() {
            // What is written the same way names the same element.
            let simple = matches!(choice.kind(), SyntaxKind::NAME | SyntaxKind::LITERAL);
            if simple && !written.insert(choice.text().to_string().trim().to_ascii_lowercase()) {
                return report(&choice, "this choice is written twice in the aggregate");
            }
        }
    }
}

fn associations(u: &Unit, list: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let Some(parent) = list.parent() else {
        return;
    };
    // Port and generic maps, and calls of subprograms.
    let interface = match parent.kind() {
        SyntaxKind::PORT_MAP_ASPECT | SyntaxKind::GENERIC_MAP_ASPECT => map_interface(u, &parent),
        _ => return,
    };
    let elements: Vec<SyntaxNode> = list
        .children()
        .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
        .collect();
    let mut named_seen = false;
    let mut positional = 0;
    for element in &elements {
        let named = element.has_child(|k| k == SyntaxKind::ARROW);
        if named {
            named_seen = true;
        } else if named_seen {
            u.push(
                out,
                codes::ASSOCIATION,
                trimmed(element),
                "a positional association cannot follow a named one".into(),
            );
            return;
        } else {
            positional += 1;
        }
    }
    if let Some(interface) = interface
        && positional > interface.len()
    {
        let what = if parent.kind() == SyntaxKind::PORT_MAP_ASPECT {
            "ports"
        } else {
            "generics"
        };
        u.push(
            out,
            codes::ASSOCIATION,
            trimmed(&elements[interface.len()]),
            format!(
                "{positional} positional associations, but the unit has {} {what}",
                interface.len()
            ),
        );
    }
}

/// The ports or generics of the unit a map's instantiation names.
pub(super) fn map_interface(u: &Unit, map: &SyntaxNode) -> Option<Vec<DeclId>> {
    let statement = map.parent()?;
    if statement.kind() != SyntaxKind::COMPONENT_INSTANTIATION_STMT {
        return None;
    }
    let ports = map.kind() == SyntaxKind::PORT_MAP_ASPECT;
    let unit = statement
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.text_range().end() <= map.text_range().start())
        .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
        .filter_map(|t| u.target(t.text_range()))
        .find(|&id| {
            u.decl(id)
                .is_some_and(|d| matches!(d.kind, DeclKind::Entity | DeclKind::Component))
        })?;
    let decl = u.decl(unit)?;
    if u.analysis.files()[decl.file as usize].builtin {
        return None;
    }
    Some(
        decl.members
            .as_ref()?
            .iter()
            .filter(|&id| {
                u.decl(id).is_some_and(|d| match d.kind {
                    DeclKind::Port { .. } => ports,
                    DeclKind::Generic { .. }
                    | DeclKind::GenericType
                    | DeclKind::GenericSubprogram
                    | DeclKind::GenericPackage => !ports,
                    _ => false,
                })
            })
            .collect(),
    )
}

// ---- E10: components and entities -------------------------------------------

/// The entity a component binds to by default: the one of its name in
/// the libraries of the file.
fn default_entity(u: &Unit, name: &str) -> Option<DeclId> {
    let libraries = &u.analysis.files()[u.file as usize].libraries;
    u.analysis
        .units()
        .iter()
        .enumerate()
        .find(|(_, info)| {
            info.kind == DeclKind::Entity
                && info.name == name
                && (libraries.contains(&info.library) || info.library == "work")
        })
        .map(|(i, _)| DeclId {
            unit: i as u32,
            index: 0,
        })
}

fn interface(u: &Unit, unit: &Decl) -> Vec<(DeclId, &'static str)> {
    unit.members
        .iter()
        .flat_map(|m| m.iter())
        .filter_map(|id| {
            let kind = match u.decl(id)?.kind {
                DeclKind::Port { .. } => "port",
                DeclKind::Generic { .. } => "generic",
                _ => return None,
            };
            Some((id, kind))
        })
        .collect()
}

fn components(u: &Unit, out: &mut Vec<Diagnostic>) {
    for component in u.decls.iter().filter(|d| d.kind == DeclKind::Component) {
        let Some(entity) = default_entity(u, &component.name) else {
            continue;
        };
        let Some(entity) = u.decl(entity) else {
            continue;
        };
        if u.analysis.files()[entity.file as usize].builtin {
            continue;
        }
        let theirs = interface(u, entity);
        let ours = interface(u, component);
        let find = |list: &[(DeclId, &'static str)], name: &str, kind: &str| {
            list.iter()
                .find(|(id, k)| *k == kind && u.decl(*id).is_some_and(|d| d.name == name))
                .map(|(id, _)| *id)
        };
        let mut problems = Vec::new();
        for &(id, kind) in &ours {
            let Some(decl) = u.decl(id) else { continue };
            let Some(other) = find(&theirs, &decl.name, kind).and_then(|o| u.decl(o)) else {
                problems.push(format!("{kind} `{}` is not in the entity", decl.spelling));
                continue;
            };
            if let (DeclKind::Port { mode: a, .. }, DeclKind::Port { mode: b, .. }) =
                (decl.kind, other.kind)
                && a != b
            {
                problems.push(format!(
                    "port `{}` is `{}` here but `{}` in the entity",
                    decl.spelling,
                    a.as_str(),
                    b.as_str()
                ));
            }
            if let (Some(a), Some(b)) = (u.base_type(decl), u.base_type(other))
                && a != b
            {
                let name = |id| u.decl(id).map_or_else(String::new, |d| d.spelling.clone());
                problems.push(format!(
                    "{kind} `{}` has type `{}` here but `{}` in the entity",
                    decl.spelling,
                    name(a),
                    name(b)
                ));
            }
        }
        for &(id, kind) in &theirs {
            let Some(decl) = u.decl(id) else { continue };
            let has_default = matches!(
                decl.kind,
                DeclKind::Port {
                    has_default: true,
                    ..
                } | DeclKind::Generic { has_default: true }
            );
            let output = matches!(decl.kind, DeclKind::Port { mode, .. } if mode != Mode::In);
            if !has_default && !output && find(&ours, &decl.name, kind).is_none() {
                problems.push(format!(
                    "the entity's {kind} `{}` is missing and has no default",
                    decl.spelling
                ));
            }
        }
        if !problems.is_empty() {
            u.push(
                out,
                codes::COMPONENT_MISMATCH,
                component.range,
                format!(
                    "component `{}` does not match its entity: {}",
                    component.spelling,
                    problems.join("; ")
                ),
            );
        }
    }
}

// ---- E7: missing bodies --------------------------------------------------------

fn missing_bodies(u: &Unit, out: &mut Vec<Diagnostic>) {
    let info = &u.analysis.units()[u.unit as usize];
    if info.kind != DeclKind::Package {
        return;
    }
    let root = u.decls.first();
    // Generic packages are instantiated, and their body may be elsewhere.
    let package = DeclId {
        unit: u.unit,
        index: 0,
    };
    let top: Vec<(usize, &Decl)> = u
        .decls
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, d)| d.parent == Some(package))
        .collect();
    // What needs a body: subprogram declarations, deferred constants,
    // protected types.
    let mut needs: Vec<(&Decl, &'static str)> = Vec::new();
    for (_, decl) in &top {
        let node = u
            .node
            .covering_element(decl.full_range)
            .into_node()
            .filter(|n| n.text_range() == decl.full_range);
        match decl.kind {
            DeclKind::Function | DeclKind::Procedure => {
                let declared = node
                    .as_ref()
                    .is_some_and(|n| n.kind() == SyntaxKind::SUBPROGRAM_DECL)
                    || u.text
                        .get(
                            usize::from(decl.full_range.start())
                                ..usize::from(decl.full_range.end()),
                        )
                        .is_some_and(|t| !t.to_ascii_lowercase().contains(" is"));
                if declared {
                    needs.push((decl, "subprogram"));
                }
            }
            DeclKind::Constant => {
                let text = u
                    .text
                    .get(usize::from(decl.full_range.start())..usize::from(decl.full_range.end()))
                    .unwrap_or("");
                if !text.contains(":=") {
                    needs.push((decl, "constant"));
                }
            }
            DeclKind::Type
                if node.is_some_and(|n| {
                    n.descendants()
                        .any(|d| d.kind() == SyntaxKind::PROTECTED_TYPE_DEF)
                }) =>
            {
                needs.push((decl, "protected type"));
            }
            _ => {}
        }
    }
    if needs.is_empty() || root.is_none() {
        return;
    }
    // A generic package: its body is checked where it is.
    if u.decls.iter().any(|d| {
        matches!(d.kind, DeclKind::Generic { .. } | DeclKind::GenericType)
            && d.parent == Some(package)
    }) {
        return;
    }
    // Projects may hold several bodies of one package (alternatives
    // chosen at compile time): a definition in any of them counts.
    let bodies: Vec<usize> = u
        .analysis
        .units()
        .iter()
        .enumerate()
        .filter(|(_, b)| {
            b.kind == DeclKind::PackageBody
                && b.primary.as_deref() == Some(info.name.as_str())
                && b.library == info.library
        })
        .map(|(index, _)| index)
        .collect();
    let body = bodies.first();
    let mut defined: FxHashMap<(String, &'static str), usize> = FxHashMap::default();
    for &index in &bodies {
        let body_id = DeclId {
            unit: index as u32,
            index: 0,
        };
        for d in u
            .analysis
            .unit_decls(index as u32)
            .iter()
            .skip(1)
            .filter(|d| d.parent == Some(body_id))
        {
            let kind = match d.kind {
                DeclKind::Function | DeclKind::Procedure => "subprogram",
                DeclKind::Constant => "constant",
                DeclKind::ProtectedBody => "protected type",
                _ => continue,
            };
            *defined.entry((d.name.clone(), kind)).or_default() += 1;
        }
    }
    // Subprograms given by a `foreign` attribute have no VHDL body.
    let foreign: FxHashSet<String> = u
        .node
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ATTRIBUTE_SPEC)
        .filter(|n| {
            n.text()
                .to_string()
                .to_ascii_lowercase()
                .contains("foreign")
        })
        .filter_map(|n| {
            n.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .nth(1)
                .map(|t| vfl_syntax::identifier_key(t.text()))
        })
        .collect();
    for (decl, kind) in needs {
        if defined.contains_key(&(decl.name.clone(), kind)) || foreign.contains(&decl.name) {
            continue;
        }
        let message = match (kind, body.is_some()) {
            ("subprogram", true) => format!("the package body does not define `{}`", decl.spelling),
            ("subprogram", false) => format!(
                "`{}` is declared but the package `{}` has no body",
                decl.spelling, info.name
            ),
            ("constant", _) => format!(
                "deferred constant `{}` has no full declaration in a package body",
                decl.spelling
            ),
            _ => format!("protected type `{}` has no body", decl.spelling),
        };
        u.push(out, codes::MISSING_BODY, decl.range, message);
    }
}

/// The specification of a subprogram declaration or body.
fn subprogram_spec(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::FUNCTION_SPEC | SyntaxKind::PROCEDURE_SPEC
        )
    })
}

/// The subprograms that `region` declares itself, by name: the specifications
/// of the declarations, and those of the bodies.
type Specs = FxHashMap<String, Vec<SyntaxNode>>;
fn specs_of(region: &SyntaxNode) -> (Specs, Specs) {
    let (mut declared, mut bodies) = (Specs::default(), Specs::default());
    for child in region.children() {
        let into = match child.kind() {
            SyntaxKind::SUBPROGRAM_DECL => &mut declared,
            SyntaxKind::SUBPROGRAM_BODY => &mut bodies,
            _ => continue,
        };
        if let Some(spec) = subprogram_spec(&child)
            && let Some(name) = crate::syntax::designator(&spec)
        {
            let key = crate::syntax::designator_key(&name);
            into.entry(key).or_default().push(spec);
        }
    }
    (declared, bodies)
}

/// The declarative parts that declare a subprogram, from the walk the checks
/// share: a walk of their own cost each edit 10% on OSVVM.
fn subprogram_regions<'a>(u: &'a Unit<'_>) -> impl Iterator<Item = &'a SyntaxNode> {
    use SyntaxKind::*;
    [
        ENTITY_DECL,
        ARCHITECTURE_BODY,
        PACKAGE_BODY,
        PROCESS_STMT,
        BLOCK_STMT,
        GENERATE_BODY,
        SUBPROGRAM_BODY,
        PROTECTED_TYPE_BODY,
    ]
    .into_iter()
    .flat_map(|k| u.nodes(k))
    .filter(|n| n.has_child(|k| k == SUBPROGRAM_DECL))
}

/// A subprogram declared outside a package declaration has its body in the
/// same declarative part.
fn local_bodies(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    for region in subprogram_regions(u) {
        let (declared, bodies) = specs_of(region);
        if declared.is_empty() {
            continue;
        }
        // Subprograms given by a `foreign` attribute have no VHDL body.
        let foreign = region.children().any(|n| {
            n.kind() == ATTRIBUTE_SPEC
                && n.text()
                    .to_string()
                    .to_ascii_lowercase()
                    .contains("foreign")
        });
        for (name, specs) in &declared {
            if foreign || bodies.contains_key(name) {
                continue;
            }
            for spec in specs {
                let Some(token) = crate::syntax::designator(spec) else {
                    continue;
                };
                let message = format!("`{}` is declared but has no body here", token.text());
                u.push(out, codes::MISSING_BODY, token.text_range(), message);
            }
        }
    }
}

/// The text of a specification or subtype as its lexical elements, for a
/// comparison: without comments, spaces or case.
// shortcut: a string or an extended identifier loses its spaces and its case
// too; compare tokens if two specifications ever differ only there.
fn lexical(node: &SyntaxNode) -> String {
    let text = node.text().to_string();
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let code = line.find("--").map_or(line, |at| &line[..at]);
        out.extend(code.chars().filter(|c| !c.is_whitespace()));
    }
    out.to_ascii_lowercase()
}

/// A subprogram body repeats the specification of its declaration, and the
/// full declaration of a deferred constant its subtype, element for element.
fn conformance(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let report = |out: &mut Vec<Diagnostic>, body: &SyntaxNode, what: &str| {
        let Some(token) = crate::syntax::designator(body) else {
            return;
        };
        let message = format!(
            "the {what} of `{}` is not written as in its declaration",
            token.text()
        );
        u.push(out, codes::CONFORMANCE, token.text_range(), message);
    };
    let compare = |out: &mut Vec<Diagnostic>, declared: &Specs, bodies: &Specs| {
        for (name, specs) in declared {
            // Overloads are told apart by their parameters: not compared.
            if let ([spec], Some([body])) = (specs.as_slice(), bodies.get(name).map(Vec::as_slice))
                && lexical(spec) != lexical(body)
            {
                report(out, body, "specification");
            }
        }
    };
    for region in subprogram_regions(u) {
        let (declared, bodies) = specs_of(region);
        compare(out, &declared, &bodies);
    }
    // A package body against its package.
    let info = &u.analysis.units()[u.unit as usize];
    if info.kind != DeclKind::PackageBody {
        return;
    }
    let named = |p: &&crate::analysis::UnitInfo| {
        p.kind == DeclKind::Package
            && Some(p.name.as_str()) == info.primary.as_deref()
            && p.library == info.library
    };
    // A project may hold several packages of one name (alternatives chosen at
    // compile time): the one of the file of the body, or the only one.
    let mut packages = u.analysis.units().iter().filter(named);
    let package = (u.analysis.units().iter())
        .find(|p| named(p) && p.file == info.file)
        .or_else(|| packages.next().filter(|_| packages.next().is_none()));
    let package = package.and_then(|p| {
        let root = u.analysis.files().get(p.file as usize)?.syntax();
        let unit = root
            .children()
            .filter(|n| n.kind() == DESIGN_UNIT)
            .nth(p.index)?;
        unit.children().find(|n| n.kind() == PACKAGE_DECL)
    });
    let body = u.nodes(PACKAGE_BODY).first();
    let (Some(package), Some(body)) = (package, body) else {
        return;
    };
    compare(out, &specs_of(&package).0, &specs_of(body).1);
    // Deferred constants: the subtype of the full declaration.
    let constants = |region: &SyntaxNode| -> FxHashMap<String, SyntaxNode> {
        let mut found = FxHashMap::default();
        for decl in region.children().filter(|n| n.kind() == CONSTANT_DECL) {
            let names = decl.children().find(|n| n.kind() == IDENT_LIST);
            for name in names.iter().flat_map(crate::syntax::idents) {
                found.insert(vfl_syntax::identifier_key(name.text()), decl.clone());
            }
        }
        found
    };
    let subtype = |decl: &SyntaxNode| decl.children().find(|n| n.kind() == SUBTYPE_INDICATION);
    let full = constants(body);
    for (name, deferred) in constants(&package) {
        if deferred.has_child(|k| k == COLON_EQ) {
            continue;
        }
        if let Some(decl) = full.get(&name)
            && let (Some(a), Some(b)) = (subtype(&deferred), subtype(decl))
            && lexical(&a) != lexical(&b)
            && let Some(names) = decl.children().find(|n| n.kind() == IDENT_LIST)
        {
            report(out, &names, "subtype");
        }
    }
}

// ---- E12: attribute specifications ---------------------------------------

/// The attribute a specification names: its token and its text in lower
/// case.
fn designator(node: &SyntaxNode) -> Option<(vfl_syntax::SyntaxToken, String)> {
    let token = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))?;
    let key = token.text().to_ascii_lowercase();
    Some((token, key))
}

/// A specification after one of the same attribute and class for `others`
/// or `all` in the same declarative part.
fn attribute_order(u: &Unit, out: &mut Vec<Diagnostic>) {
    // (declarative part, attribute, class) of each `others` or `all` seen.
    let mut closed: Vec<(TextRange, String, String)> = Vec::new();
    for node in u.nodes(SyntaxKind::ATTRIBUTE_SPEC) {
        let (Some(part), Some((token, attribute)), Some(spec)) = (
            node.parent().map(|p| p.text_range()),
            designator(node),
            node.children()
                .find(|n| n.kind() == SyntaxKind::ENTITY_SPEC),
        ) else {
            continue;
        };
        let class = spec
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .skip_while(|t| t.kind() != SyntaxKind::COLON)
            .find(|t| !t.kind().is_trivia() && t.kind() != SyntaxKind::COLON)
            .map_or_else(String::new, |t| t.text().to_ascii_lowercase());
        let key = (part, attribute, class);
        if closed.contains(&key) {
            u.push(
                out,
                codes::ATTRIBUTE_SPECIFICATION,
                token.text_range(),
                format!(
                    "`{}` is already specified for `others` or `all` of this class: that specification is the last",
                    token.text()
                ),
            );
        } else if spec
            .child_token(|k| matches!(k, SyntaxKind::OTHERS_KW | SyntaxKind::ALL_KW))
            .is_some()
        {
            closed.push(key);
        }
    }
}

fn attribute_spec(u: &Unit, node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    // The designator is a declared attribute, and a literal value is of
    // its type.
    if let Some((token, _)) = designator(node) {
        // A name not found at all is reported by the resolver.
        let attribute = u.target(token.text_range()).and_then(|id| u.decl(id));
        match attribute.filter(|d| d.kind == DeclKind::Attribute) {
            None if attribute.is_none() => {}
            None => u.push(
                out,
                codes::ATTRIBUTE_SPECIFICATION,
                token.text_range(),
                format!("`{}` is not a declared attribute", token.text()),
            ),
            Some(attribute) => {
                // shortcut: the type is read from the text of the declaration, for the standard numeric types only; ask the resolver for the subtype of an attribute if more is needed.
                let expected = (attribute.file == u.file)
                    .then(|| {
                        u.text[usize::from(attribute.range.end())..]
                            .trim_start()
                            .strip_prefix(':')
                    })
                    .flatten()
                    .and_then(|rest| {
                        let mark = rest.trim_start();
                        let end = mark
                            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                            .unwrap_or(mark.len());
                        match mark[..end].to_ascii_lowercase().as_str() {
                            "integer" | "natural" | "positive" => Some("integer"),
                            "real" => Some("real"),
                            _ => None,
                        }
                    });
                let value = node
                    .children()
                    .last()
                    .filter(|n| n.kind() == SyntaxKind::LITERAL);
                if let (Some(expected), Some(value)) = (expected, value)
                    && let Some(found @ ("integer" | "real")) = bound_kind(u, &value)
                    && found != expected
                {
                    u.push(
                        out,
                        codes::ATTRIBUTE_SPECIFICATION,
                        trimmed(&value),
                        format!(
                            "`{}` is of type {expected}: this value is {} {found}",
                            token.text(),
                            if found == "integer" { "an" } else { "a" }
                        ),
                    );
                }
            }
        }
    }
    let Some(spec) = node
        .children()
        .find(|n| n.kind() == SyntaxKind::ENTITY_SPEC)
    else {
        return;
    };
    let tokens: Vec<_> = spec
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .collect();
    let Some(colon) = tokens.iter().position(|t| t.kind() == SyntaxKind::COLON) else {
        return;
    };
    let Some(class) = tokens.get(colon + 1) else {
        return;
    };
    let class = class.text().to_ascii_lowercase();
    for name in &tokens[..colon] {
        if !matches!(name.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT) {
            continue;
        }
        let Some(id) = u.target(name.text_range()) else {
            continue;
        };
        let Some(decl) = u.decl(id) else {
            continue;
        };
        let actual = match decl.kind {
            DeclKind::Entity => "entity",
            DeclKind::Architecture => "architecture",
            DeclKind::Package => "package",
            DeclKind::Configuration => "configuration",
            DeclKind::Component => "component",
            DeclKind::Signal => "signal",
            DeclKind::Port { .. } => "signal",
            DeclKind::Variable => "variable",
            DeclKind::Constant | DeclKind::Generic { .. } => "constant",
            DeclKind::Type | DeclKind::IncompleteType => "type",
            DeclKind::Subtype => "subtype",
            DeclKind::Function => "function",
            DeclKind::Procedure => "procedure",
            DeclKind::EnumLiteral => "literal",
            DeclKind::PhysicalUnit => "units",
            DeclKind::Label => "label",
            DeclKind::File => "file",
            DeclKind::Group => "group",
            _ => continue,
        };
        let ok = actual == class
            || (class == "label" && decl.kind == DeclKind::Label)
            || (class == "constant" && matches!(decl.kind, DeclKind::Generic { .. }));
        if !ok {
            u.push(
                out,
                codes::ATTRIBUTE_SPECIFICATION,
                name.text_range(),
                format!("`{}` is a {actual}, not a {class}", decl.spelling),
            );
            continue;
        }
        // The attribute of a design unit is specified in that unit itself.
        if super::is_unit_kind(decl.kind)
            && node.parent().is_some_and(|p| {
                decl.file != u.file
                    || !decl.full_range.contains_range(trimmed(&p))
                    || !matches!(
                        p.kind(),
                        SyntaxKind::ENTITY_DECL
                            | SyntaxKind::ARCHITECTURE_BODY
                            | SyntaxKind::PACKAGE_DECL
                            | SyntaxKind::PACKAGE_BODY
                            | SyntaxKind::CONFIGURATION_DECL
                    )
            })
        {
            u.push(
                out,
                codes::ATTRIBUTE_SPECIFICATION,
                name.text_range(),
                format!(
                    "the attribute of `{}` is specified in the declarative part of that unit",
                    decl.spelling
                ),
            );
            continue;
        }
        // The specification must be in the region that declares the name
        // (or, for a design unit, in it).
        let here = node
            .ancestors()
            .skip(1)
            .find(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::ENTITY_DECL
                        | SyntaxKind::ARCHITECTURE_BODY
                        | SyntaxKind::PACKAGE_DECL
                        | SyntaxKind::PACKAGE_BODY
                        | SyntaxKind::PROCESS_STMT
                        | SyntaxKind::SUBPROGRAM_BODY
                        | SyntaxKind::BLOCK_STMT
                        | SyntaxKind::GENERATE_BODY
                        | SyntaxKind::COMPONENT_DECL
                )
            })
            .map(|n| n.text_range());
        let declared_in = if super::is_unit_kind(decl.kind) {
            None
        } else {
            decl.parent.and_then(|p| u.decl(p))
        };
        if let (Some(here), Some(parent)) = (here, declared_in)
            && parent.file == u.file
            && id.unit == u.unit
            && !parent.full_range.contains_range(here)
            && !matches!(parent.kind, DeclKind::Entity)
            && !matches!(decl.kind, DeclKind::Port { .. })
        {
            u.push(
                out,
                codes::ATTRIBUTE_SPECIFICATION,
                name.text_range(),
                format!(
                    "the attribute of `{}` must be specified where it is declared",
                    decl.spelling
                ),
            );
        }
    }
}

// ---- E13: constraints ----------------------------------------------------------

fn constraints(u: &Unit, indication: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    // `t(a to b, c to d)`: as many index ranges as the array type has
    // indexes; a range constraint on an array, an index constraint on a
    // scalar.
    let Some(mark) = indication.children().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::CALL_EXPR | SyntaxKind::NAME | SyntaxKind::SELECTED_NAME
        )
    }) else {
        return;
    };
    let resolution = indication
        .children()
        .find(|n| n.kind() == SyntaxKind::RESOLUTION_INDICATION);
    if let Some(r) = &resolution
        && indication
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::ALLOCATOR)
    {
        u.push(
            out,
            codes::CONSTRAINT,
            trimmed(r),
            "the subtype of an allocator takes no resolution function".into(),
        );
    }
    let Some((id, decl)) = u.named(&mark) else {
        return;
    };
    if !matches!(decl.kind, DeclKind::Type | DeclKind::Subtype) {
        return;
    }
    let Some(def) = u
        .analysis
        .base_type(id)
        .and_then(|b| u.decl(b))
        .and_then(|b| b.type_def.clone())
    else {
        return;
    };
    if let Some(r) = &resolution
        && matches!(
            &*def,
            crate::decl::TypeDef::Access(_) | crate::decl::TypeDef::File(_)
        )
    {
        u.push(
            out,
            codes::CONSTRAINT,
            trimmed(r),
            format!(
                "`{}` is an access or file type: it takes no resolution function",
                mark_text(&mark)
            ),
        );
    }
    let range_constraint = indication.has_child(|k| k == SyntaxKind::RANGE_CONSTRAINT);
    match &*def {
        crate::decl::TypeDef::Array { indexes, .. } => {
            if range_constraint {
                u.push(
                    out,
                    codes::CONSTRAINT,
                    trimmed(indication),
                    format!(
                        "`{}` is an array type: constrain it with an index range in parentheses",
                        mark_text(&mark)
                    ),
                );
            }
            if mark.kind() == SyntaxKind::CALL_EXPR
                && let Some(list) = mark
                    .children()
                    .find(|n| n.kind() == SyntaxKind::ASSOCIATION_LIST)
                && mark
                    .children()
                    .next()
                    .is_some_and(|p| p.kind() != SyntaxKind::CALL_EXPR)
            {
                let count = list
                    .children()
                    .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
                    .count();
                // A subtype already constrained cannot be constrained again
                // (bar VHDL-2008 element constraints, not checked here).
                if decl.kind == DeclKind::Type && unconstrained(u, decl) == Some(false) {
                    u.push(
                        out,
                        codes::CONSTRAINT,
                        trimmed(&list),
                        format!(
                            "`{}` is a constrained array type: it takes no index constraint",
                            mark_text(&mark)
                        ),
                    );
                } else if count != indexes.len() && decl.kind == DeclKind::Type {
                    u.push(
                        out,
                        codes::CONSTRAINT,
                        trimmed(&list),
                        format!(
                            "`{}` has {} index{}, but {count} index range{} given",
                            mark_text(&mark),
                            indexes.len(),
                            if indexes.len() == 1 { "" } else { "es" },
                            if count == 1 { " is" } else { "s are" }
                        ),
                    );
                }
            }
        }
        crate::decl::TypeDef::Enum(_)
        | crate::decl::TypeDef::Integer
        | crate::decl::TypeDef::Real
        | crate::decl::TypeDef::Physical
            if mark.kind() == SyntaxKind::CALL_EXPR =>
        {
            u.push(
                out,
                codes::CONSTRAINT,
                trimmed(&mark),
                format!(
                    "`{}` is a scalar type: constrain it with `range`",
                    mark_text(&mark)
                ),
            );
        }
        _ => {}
    }
}

// ---- access, file and protected types where none is allowed -----------------------

/// The kind of type (`access`, `file`, `protected`) that `mark` is, or
/// holds as a subelement, among those `wanted`.
/// Whether an array type is declared with `<>`, from its declaration in this
/// design unit; `None` for another type or a declaration elsewhere.
// shortcut: only types declared in the same design unit, whose syntax is at hand; keep the
// fact on `TypeDef::Array` if a design needs more.
fn unconstrained(u: &Unit, decl: &Decl) -> Option<bool> {
    if decl.file != u.file || !u.node.text_range().contains_range(decl.full_range) {
        return None;
    }
    let at = u.node.covering_element(decl.full_range);
    let node = at.as_node().cloned().or_else(|| at.parent())?;
    let def = node
        .descendants()
        .find(|n| n.kind() == SyntaxKind::ARRAY_TYPE_DEF)?;
    let indexes = def
        .descendants_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::OF_KW);
    Some(indexes.into_iter().any(|e| e.kind() == SyntaxKind::BOX))
}

/// Before VHDL-2008, the element of an array or a record is constrained:
/// `record e : bit_vector; end record` is refused.
fn unconstrained_elements(u: &Unit, def: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let elements: Vec<SyntaxNode> = match def.kind() {
        ARRAY_TYPE_DEF => def
            .children()
            .filter(|n| n.kind() == SUBTYPE_INDICATION)
            .last()
            .into_iter()
            .collect(),
        _ => def
            .children()
            .filter(|n| n.kind() == ELEMENT_DECL)
            .filter_map(|e| e.children().find(|n| n.kind() == SUBTYPE_INDICATION))
            .collect(),
    };
    for indication in elements {
        // A constraint, or a resolution function before the mark, is left out.
        let mut parts = indication.children();
        let (Some(mark), None) = (parts.next(), parts.next()) else {
            continue;
        };
        if !matches!(mark.kind(), NAME | SELECTED_NAME) {
            continue;
        }
        let Some((_, decl)) = u.named(&mark) else {
            continue;
        };
        if decl.kind == DeclKind::Type && unconstrained(u, decl) == Some(true) {
            u.push(
                out,
                codes::CONSTRAINT,
                trimmed(&indication),
                format!(
                    "`{}` is an unconstrained array type: an element is constrained before VHDL-2008",
                    decl.spelling
                ),
            );
        }
    }
}

fn holds(u: &Unit, mark: DeclId, wanted: &[&'static str], depth: u8) -> Option<&'static str> {
    use crate::decl::TypeDef;
    let def = u.decl(u.analysis.base_type(mark)?)?.type_def.clone()?;
    let found = match &*def {
        TypeDef::Access(_) => "access",
        TypeDef::File(_) => "file",
        TypeDef::Protected => "protected",
        TypeDef::Array { element, .. } if depth < 8 => {
            return holds(u, (*element)?, wanted, depth + 1);
        }
        TypeDef::Record(elements) if depth < 8 => {
            return elements
                .iter()
                .filter_map(|e| holds(u, e.subtype?, wanted, depth + 1))
                .next();
        }
        _ => return None,
    };
    wanted.contains(&found).then_some(found)
}

fn type_use(u: &Unit, out: &mut Vec<Diagnostic>) {
    use crate::decl::TypeDef;
    const ALL: &[&str] = &["access", "file", "protected"];
    let mut report = |decl: &Decl, message: String| {
        u.push(out, codes::TYPE_USE, decl.range, message);
    };
    for decl in u.decls {
        let class = match decl.kind {
            DeclKind::Constant => "constant",
            DeclKind::Generic { .. } => "generic",
            DeclKind::Signal => "signal",
            DeclKind::Port { .. } => "port",
            DeclKind::Attribute => "attribute",
            DeclKind::Type => {
                match decl.type_def.as_deref() {
                    // `file of t`: `t` holds no access, file or protected type.
                    Some(TypeDef::File(Some(e))) => {
                        let def = u.decl(u.analysis.base_type(*e).unwrap_or(*e));
                        let def = def.and_then(|d| d.type_def.as_deref());
                        if let Some(TypeDef::Array { indexes, .. }) = def
                            && indexes.len() > 1
                        {
                            report(
                                decl,
                                format!(
                                    "the elements of the file type `{}` are of a \
                                     multidimensional array type",
                                    decl.spelling
                                ),
                            );
                        }
                        if let Some(found) = holds(u, *e, ALL, 0) {
                            report(
                                decl,
                                format!(
                                    "the elements of the file type `{}` are of, or hold, \
                                     {} type",
                                    decl.spelling,
                                    a(found)
                                ),
                            );
                        }
                    }
                    Some(TypeDef::Access(Some(e))) => {
                        if holds(u, *e, &["file"], 8).is_some() {
                            report(
                                decl,
                                format!(
                                    "the access type `{}` designates a file type",
                                    decl.spelling
                                ),
                            );
                        }
                    }
                    // Allowed since VHDL-2019.
                    Some(def @ (TypeDef::Array { .. } | TypeDef::Record(_)))
                        if u.standard < vfl_syntax::Standard::Vhdl2019 =>
                    {
                        let mut elements = Vec::new();
                        def.decl_ids(|id| elements.push(id));
                        if elements
                            .iter()
                            .any(|e| holds(u, *e, &["file"], 8).is_some())
                        {
                            report(
                                decl,
                                format!("`{}` has an element of a file type", decl.spelling),
                            );
                        }
                    }
                    _ => {}
                }
                continue;
            }
            _ => continue,
        };
        // An attribute declaration keeps no subtype: read its type mark.
        let subtype = decl.subtype.or_else(|| {
            let node = u.node.covering_element(decl.full_range).into_node()?;
            let mark = node
                .children()
                .find(|n| matches!(n.kind(), SyntaxKind::NAME | SyntaxKind::SELECTED_NAME))?;
            Some(u.named(&mark)?.0)
        });
        if let Some(found) = subtype.and_then(|t| holds(u, t, ALL, 0)) {
            let instead = match found {
                "file" => "declare it with `file`",
                "protected" => "only a shared variable can be",
                _ => "only a variable can be",
            };
            report(
                decl,
                format!(
                    "the {class} `{}` is of, or holds, {} type: {instead}",
                    decl.spelling,
                    a(found)
                ),
            );
        }
    }
}

/// `an access`, `a file`, `a protected`.
fn a(kind: &str) -> String {
    format!("{} {kind}", if kind == "access" { "an" } else { "a" })
}

// ---- classes and modes of interface objects, and their attributes ----------------

/// The interface declaration (`signal a, b : in bit`) of a port, generic
/// or parameter.
fn interface_decl(u: &Unit, decl: &Decl) -> Option<SyntaxNode> {
    let at = u.node.covering_element(decl.range);
    let node = at.as_node().cloned().or_else(|| at.parent())?;
    node.ancestors()
        .find(|n| n.kind() == SyntaxKind::INTERFACE_OBJECT_DECL)
}

/// Whether a type is known to hold no access or protected type: a scalar,
/// or an array of such.
fn plain(u: &Unit, mark: DeclId, depth: u8) -> bool {
    use crate::decl::TypeDef;
    let def = u
        .analysis
        .base_type(mark)
        .and_then(|t| u.decl(t)?.type_def.as_deref());
    match def {
        Some(
            TypeDef::Enum(_)
            | TypeDef::Integer
            | TypeDef::Real
            | TypeDef::Physical
            | TypeDef::Scalar,
        ) => true,
        Some(TypeDef::Array {
            element: Some(e), ..
        }) if depth < 8 => plain(u, *e, depth + 1),
        _ => false,
    }
}

/// What `kind` is when it has no value: a unit or a label.
fn valueless(kind: DeclKind) -> Option<&'static str> {
    Some(match kind {
        DeclKind::Label => "a label",
        DeclKind::Architecture => "an architecture",
        DeclKind::Entity => "an entity",
        DeclKind::Package => "a package",
        DeclKind::Configuration => "a configuration",
        DeclKind::Component => "a component",
        _ => return None,
    })
}

/// A unit or a label read as a value.
fn no_values(u: &Unit, out: &mut Vec<Diagnostic>) {
    for r in u.refs {
        if r.access == crate::decl::Access::Read
            && let Some(decl) = super::single_decl(r).and_then(|id| u.decl(id))
            && let Some(what) = valueless(decl.kind)
            // Not the prefix of an expanded name or of an attribute, nor the
            // name of a record element in an aggregate (`(a => 1)` in an
            // architecture `a`).
            && {
                let after = u.text[usize::from(r.range.end())..].trim_start();
                !after.starts_with(['.', '\'']) && !after.starts_with("=>")
            }
        {
            u.push(
                out,
                codes::NO_VALUE,
                r.range,
                format!("`{}` is {what}: it has no value", decl.spelling),
            );
        }
    }
}

fn interface_objects(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let has = |node: &SyntaxNode, kinds: &[SyntaxKind]| {
        node.child_token(|k| kinds.contains(&k))
            .map(|t| t.text().to_ascii_lowercase())
    };
    for decl in u.decls {
        let problem = match decl.kind {
            DeclKind::Port { .. } => interface_decl(u, decl)
                .and_then(|n| has(&n, &[CONSTANT_KW, VARIABLE_KW, FILE_KW]))
                .map(|class| format!("a port is a signal, not a {class}")),
            DeclKind::Generic { .. } => interface_decl(u, decl).and_then(|n| {
                has(&n, &[SIGNAL_KW, VARIABLE_KW, FILE_KW])
                    .map(|class| format!("a generic is a constant, not a {class}"))
                    .or_else(|| {
                        has(&n, &[OUT_KW, INOUT_KW, BUFFER_KW, LINKAGE_KW])
                            .map(|mode| format!("a generic is of mode `in`, not `{mode}`"))
                    })
            }),
            DeclKind::Parameter { mode, .. } => {
                let function = decl
                    .parent
                    .and_then(|p| u.decl(p))
                    .is_some_and(|p| p.kind == DeclKind::Function);
                if mode == Mode::Linkage {
                    Some("a parameter cannot be of mode `linkage`".to_string())
                } else if mode == Mode::Buffer {
                    Some("a parameter cannot be of mode `buffer`".to_string())
                } else if function
                    && !matches!(mode, Mode::In | Mode::View)
                    && u.standard < vfl_syntax::Standard::Vhdl2019
                    // Not a VHDL-2019 file read under an earlier standard,
                    // where a parameter of a protected or access type, or
                    // holding one, can be `inout`.
                    && decl.subtype.is_some_and(|t| plain(u, t, 0))
                {
                    Some("a function parameter is of mode `in`".to_string())
                } else if mode != Mode::In
                    && interface_decl(u, decl).is_some_and(|n| has(&n, &[CONSTANT_KW]).is_some())
                {
                    Some("a constant parameter is of mode `in`".to_string())
                } else if function
                    && u.standard < vfl_syntax::Standard::Vhdl2019
                    && decl.subtype.is_some_and(|t| plain(u, t, 0))
                    && {
                        // The text from the `(` or `;` before the name: no
                        // search of the tree for each parameter.
                        let before = &u.text[..usize::from(decl.range.start())];
                        let from = before.rfind(['(', ';']).map_or(0, |i| i + 1);
                        before[from..]
                            .trim_start()
                            .get(..8)
                            .is_some_and(|w| w.eq_ignore_ascii_case("variable"))
                    }
                {
                    Some("a function parameter is a constant, a signal or a file".to_string())
                } else {
                    None
                }
            }
            DeclKind::Procedure if decl.name.starts_with('"') => {
                Some("a procedure is named by an identifier, not an operator symbol".to_string())
            }
            DeclKind::Function if decl.name.starts_with('"') => {
                operator(u, &decl.name, decl.params.as_ref().map_or(0, |p| p.len()))
            }
            _ => None,
        };
        if let Some(problem) = problem {
            u.push(
                out,
                codes::INTERFACE_OBJECT,
                decl.range,
                format!("`{}`: {problem}", decl.spelling),
            );
        }
    }
    // `p'stable`, `p'quiet`, `p'delayed`, `p'transaction`: not of a signal
    // parameter; not of an `out` port before VHDL-2008, nor of a `linkage`
    // port.
    // shortcut: the prefix is a whole name (`p'stable`, not `p(1)'stable`); upgrade if a design needs it.
    for r in u.refs {
        let rest = u.text[usize::from(r.range.end())..].trim_start();
        let Some(rest) = rest.strip_prefix('\'') else {
            continue;
        };
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        let attribute = rest[..end].to_ascii_lowercase();
        if !matches!(
            attribute.as_str(),
            "stable" | "quiet" | "delayed" | "transaction"
        ) {
            continue;
        }
        let Some(decl) = super::single_decl(r).and_then(|id| u.decl(id)) else {
            continue;
        };
        let problem = match decl.kind {
            DeclKind::Parameter { .. }
                if interface_decl(u, decl)
                    .is_some_and(|n| n.child_token(|k| k == SIGNAL_KW).is_some()) =>
            {
                "is a signal parameter: this attribute of it cannot be read"
            }
            DeclKind::Port {
                mode: Mode::Linkage,
                ..
            } => "is a port of mode `linkage`: this attribute of it cannot be read",
            DeclKind::Port {
                mode: Mode::Out, ..
            } if u.standard < vfl_syntax::Standard::Vhdl2008 => {
                "is an output port: reading this attribute of it requires VHDL-2008"
            }
            _ => continue,
        };
        u.push(
            out,
            codes::INTERFACE_OBJECT,
            r.range,
            format!("`{}'{attribute}`: `{0}` {problem}", decl.spelling),
        );
    }
}

/// What is wrong with a function named by the string `name` that has
/// `count` parameters.
fn operator(u: &Unit, name: &str, count: usize) -> Option<String> {
    let symbol = name.trim_matches('"').to_ascii_lowercase();
    let later = u.standard >= vfl_syntax::Standard::Vhdl2008;
    let counts: &[usize] = match symbol.as_str() {
        "abs" | "not" | "??" => &[1],
        "+" | "-" => &[1, 2],
        // Reduction operators have one operand.
        "and" | "or" | "nand" | "nor" | "xor" | "xnor" if later => &[1, 2],
        "and" | "or" | "nand" | "nor" | "xor" | "xnor" | "=" | "/=" | "<" | "<=" | ">" | ">="
        | "sll" | "srl" | "sla" | "sra" | "rol" | "ror" | "&" | "*" | "/" | "mod" | "rem"
        | "**" | "?=" | "?/=" | "?<" | "?<=" | "?>" | "?>=" => &[2],
        _ => return Some("this string is not an operator symbol".to_string()),
    };
    (!counts.contains(&count)).then(|| {
        format!(
            "this operator has {}, not {count}",
            match counts {
                [1] => "one parameter",
                [2] => "two parameters",
                _ => "one or two parameters",
            }
        )
    })
}

// ---- the bounds of range and array type definitions -------------------------------

/// What a bound is, where its form tells: `integer`, `real`, `string`,
/// `character`, `enumeration`, or `type` for the name of a type.
fn bound_kind(u: &Unit, bound: &SyntaxNode) -> Option<&'static str> {
    use crate::decl::TypeDef;
    use SyntaxKind::*;
    match bound.kind() {
        LITERAL => match bound.first_token()?.kind() {
            DECIMAL_LITERAL | BASED_LITERAL => Some(if bound.text().contains_char('.') {
                "real"
            } else {
                "integer"
            }),
            STRING_LITERAL | BIT_STRING_LITERAL => Some("string"),
            CHAR_LITERAL => Some("character"),
            _ => None,
        },
        PAREN_EXPR | UNARY_EXPR => bound_kind(u, &bound.children().next()?),
        BINARY_EXPR => {
            let mut operands = bound.children();
            let (left, right) = (operands.next()?, operands.next()?);
            let arithmetic = bound
                .child_token(|k| matches!(k, PLUS | MINUS | STAR | SLASH))
                .is_some();
            let kind = bound_kind(u, &left)?;
            (arithmetic && bound_kind(u, &right)? == kind).then_some(kind)
        }
        NAME => {
            let (_, decl) = u.named(bound)?;
            match decl.kind {
                DeclKind::Type | DeclKind::Subtype => Some("type"),
                kind if valueless(kind).is_some() => Some("unit or label"),
                DeclKind::EnumLiteral => Some("enumeration"),
                DeclKind::Constant => {
                    let base = u.analysis.base_type(decl.subtype?)?;
                    match u.decl(base)?.type_def.as_deref()? {
                        TypeDef::Integer => Some("integer"),
                        TypeDef::Real => Some("real"),
                        TypeDef::Enum(_) => Some("enumeration"),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The two bounds of `l to r`.
fn bounds(range: &SyntaxNode) -> Option<(SyntaxNode, SyntaxNode)> {
    let mut bounds = range.children();
    Some((bounds.next()?, bounds.next()?))
}

/// `type t is range l to r`: two integers or two reals.
/// `units fs; ps = 1000 fs; ...`: the value of a secondary unit is an
/// integer number of a unit declared before it in the same type.
fn units(def: &SyntaxNode, u: &Unit, out: &mut Vec<Diagnostic>) {
    let mut known: Vec<String> = Vec::new();
    for unit in def.children().filter(|n| n.kind() == SyntaxKind::UNIT_DECL) {
        let Some(name) = unit.first_token() else {
            continue;
        };
        if let Some(value) = unit.children().next() {
            let (literal, mark) = match value.kind() {
                SyntaxKind::PHYSICAL_LITERAL => (
                    value.children().find(|n| n.kind() == SyntaxKind::LITERAL),
                    value.children().find(|n| n.kind() == SyntaxKind::NAME),
                ),
                SyntaxKind::NAME => (None, Some(value.clone())),
                _ => (None, None),
            };
            let message = if mark.is_none() {
                Some("the value of a secondary unit is a physical literal such as `1000 fs`".into())
            } else if literal.is_some_and(|l| l.text().to_string().contains('.')) {
                Some("the value of a secondary unit is an integer number of a unit".into())
            } else {
                mark.map(|m| trimmed_text(&m))
                    .filter(|m| !known.iter().any(|k| key(k) == key(m)))
                    .map(|m| format!("`{m}` is not a unit of this type declared before"))
            };
            if let Some(message) = message {
                u.push(out, codes::CONSTRAINT, trimmed(&value), message);
            }
        }
        known.push(name.text().to_string());
    }
}

/// Unit names compare without case, extended identifiers as written.
fn key(name: &str) -> String {
    if name.starts_with('\\') {
        name.to_string()
    } else {
        name.to_ascii_lowercase()
    }
}

/// `type cell;` with no full `type cell is ...` later in the same region.
fn incomplete_types(u: &Unit, out: &mut Vec<Diagnostic>) {
    for decl in u.decls.iter() {
        if decl.kind == DeclKind::IncompleteType && decl.subtype.is_none() {
            u.push(
                out,
                codes::MISSING_BODY,
                decl.range,
                format!(
                    "the incomplete type `{}` has no full declaration in the same declarative part",
                    decl.name
                ),
            );
        }
    }
}

fn range_type(u: &Unit, def: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let Some((left, right)) = def
        .children()
        .find(|n| n.kind() == SyntaxKind::RANGE_EXPR)
        .and_then(|r| bounds(&r))
    else {
        return;
    };
    let kinds = (bound_kind(u, &left), bound_kind(u, &right));
    let numeric = |k: &str| matches!(k, "integer" | "real");
    for (bound, kind) in [(&left, kinds.0), (&right, kinds.1)] {
        if let Some(kind) = kind.filter(|k| !numeric(k)) {
            u.push(
                out,
                codes::CONSTRAINT,
                trimmed(bound),
                format!(
                    "a bound of a range type is an integer or a real, not {} {kind}",
                    if kind == "enumeration" { "an" } else { "a" }
                ),
            );
        }
    }
    if let (Some(l), Some(r)) = kinds
        && l != r
        && numeric(l)
        && numeric(r)
    {
        u.push(
            out,
            codes::CONSTRAINT,
            trimmed(def),
            format!("the bounds of a range type are of one type: `{l}` and `{r}` are mixed"),
        );
    }
}

/// `array (l to r, t range <>) of e`: discrete index ranges, all constrained
/// or all unconstrained.
fn array_indexes(u: &Unit, def: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let indexes: Vec<SyntaxNode> = def
        .children_with_tokens()
        .take_while(|e| e.kind() != OF_KW)
        .filter_map(|e| e.into_node())
        .collect();
    let open = indexes
        .iter()
        .filter(|n| n.kind() == INDEX_SUBTYPE_DEF)
        .count();
    if open != 0 && open != indexes.len() {
        u.push(
            out,
            codes::CONSTRAINT,
            trimmed(def),
            "an array type has all its indexes unconstrained (`range <>`) or none".to_string(),
        );
    }
    // A character literal may be one of an enumeration type.
    let class = |k: &'static str| if k == "character" { "enumeration" } else { k };
    for index in &indexes {
        match index.kind() {
            RANGE_EXPR => {
                let Some((left, right)) = bounds(index) else {
                    continue;
                };
                let kinds = (bound_kind(u, &left), bound_kind(u, &right));
                let wrong = [kinds.0, kinds.1]
                    .into_iter()
                    .flatten()
                    .find(|k| matches!(*k, "real" | "string" | "type"));
                let message = if let Some(kind) = wrong {
                    format!("a bound of an index range is a discrete value, not a {kind}")
                } else if let (Some(l), Some(r)) = kinds
                    && class(l) != class(r)
                {
                    format!(
                        "the bounds of an index range are of one type: `{l}` and `{r}` are mixed"
                    )
                } else if let (Some(l), Some(r)) =
                    (literal_types(u, &left), literal_types(u, &right))
                    && l.iter().filter(|t| r.contains(t)).count() != 1
                {
                    "the bounds of this index range do not name one enumeration type".to_string()
                } else {
                    continue;
                };
                u.push(out, codes::CONSTRAINT, trimmed(index), message);
            }
            LITERAL | PAREN_EXPR | BINARY_EXPR => u.push(
                out,
                codes::CONSTRAINT,
                trimmed(index),
                "an index is a range or a discrete type, not a value".to_string(),
            ),
            _ => {}
        }
    }
}

/// The enumeration types that a name which is only an enumeration literal
/// (of one type or of several) may belong to.
fn literal_types(u: &Unit, name: &SyntaxNode) -> Option<Vec<DeclId>> {
    if name.kind() != SyntaxKind::NAME {
        return None;
    }
    let r = u.reference(crate::resolver::mark_token(name)?.text_range())?;
    r.targets
        .iter()
        .map(|t| match t {
            Target::Decl(id) => {
                let decl = u.decl(*id)?;
                (decl.kind == DeclKind::EnumLiteral).then_some(decl.subtype?)
            }
            Target::Library(_) => None,
        })
        .collect()
}

/// A type mark as written.
fn mark_text(mark: &SyntaxNode) -> String {
    crate::resolver::mark_token(mark).map_or_else(String::new, |t| t.text().to_string())
}

// ---- E44: mode views --------------------------------------------------------------

fn mode_view(u: &Unit, node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    // `view v of rec is a : in; b : out; end view;`
    let Some(record) = node.children().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::NAME | SyntaxKind::SELECTED_NAME | SyntaxKind::SUBTYPE_INDICATION
        )
    }) else {
        return;
    };
    let record = if record.kind() == SyntaxKind::SUBTYPE_INDICATION {
        match record.children().next() {
            Some(r) => r,
            None => return,
        }
    } else {
        record
    };
    let Some((id, _)) = u.named(&record) else {
        return;
    };
    let Some(def) = u
        .analysis
        .base_type(id)
        .and_then(|b| u.decl(b))
        .and_then(|b| b.type_def.clone())
    else {
        return;
    };
    let crate::decl::TypeDef::Record(elements) = &*def else {
        return;
    };
    let mut named = FxHashSet::default();
    for element in node
        .children()
        .filter(|n| n.kind() == SyntaxKind::MODE_VIEW_ELEMENT)
    {
        for t in element
            .children()
            .filter(|n| n.kind() == SyntaxKind::IDENT_LIST)
            .flat_map(|l| l.children_with_tokens())
            .filter_map(|e| e.into_token())
            .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
        {
            named.insert(vfl_syntax::identifier_key(t.text()));
        }
        if let Some(mode) = element
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| matches!(t.kind(), SyntaxKind::LINKAGE_KW))
        {
            u.push(
                out,
                codes::MODE_VIEW,
                mode.text_range(),
                "a mode view element cannot have mode `linkage`".into(),
            );
        }
    }
    let missing: Vec<&str> = elements
        .iter()
        .filter(|e| !named.contains(&e.name))
        .map(|e| e.spelling.as_str())
        .collect();
    if !missing.is_empty() {
        u.push(
            out,
            codes::MODE_VIEW,
            trimmed(&record),
            format!(
                "the mode view gives no mode to {}",
                missing
                    .iter()
                    .map(|m| format!("`{m}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
}

// ---- E14: conflicting use clauses -----------------------------------------------

fn conflicting_uses(u: &Unit, out: &mut Vec<Diagnostic>) {
    // Two `use p.all` clauses make two non-overloadable declarations of
    // the same name visible: neither is, and the resolver gives both.
    let mut reported = FxHashSet::default();
    for r in u.refs {
        if r.targets.len() < 2 || r.access == Access::Other {
            continue;
        }
        let mut owners: Vec<(u32, &Decl)> = Vec::new();
        for t in &r.targets {
            let Target::Decl(id) = t else { continue };
            let Some(decl) = u.decl(*id) else { continue };
            // Use-visible: declared in a package, not in this unit.
            let in_package =
                u.analysis.units().get(id.unit as usize).is_some_and(|i| {
                    matches!(i.kind, DeclKind::Package | DeclKind::PackageInstance)
                });
            if decl.kind.is_overloadable() || id.unit == u.unit || !in_package {
                continue;
            }
            if !owners.iter().any(|(unit, _)| *unit == id.unit) {
                owners.push((id.unit, decl));
            }
        }
        let [(a, decl), (b, _), ..] = owners.as_slice() else {
            continue;
        };
        if !reported.insert(decl.name.clone()) {
            continue;
        }
        let name = |unit: u32| u.analysis.units()[unit as usize].name.clone();
        let text = u
            .text
            .get(usize::from(r.range.start())..usize::from(r.range.end()))
            .unwrap_or(&decl.spelling);
        u.push(
            out,
            codes::CONFLICTING_USE,
            r.range,
            format!(
                "`{text}` is not visible: both `{}` and `{}` declare it; select it (`{}.{text}`)",
                name(*a),
                name(*b),
                name(*a),
            ),
        );
    }
}

// ---- E11: configurations ----------------------------------------------------------

fn configuration(u: &Unit, out: &mut Vec<Diagnostic>) {
    let info = &u.analysis.units()[u.unit as usize];
    if info.kind != DeclKind::Configuration {
        return;
    }
    let Some(decl) = u
        .node
        .descendants()
        .find(|n| n.kind() == SyntaxKind::CONFIGURATION_DECL)
    else {
        return;
    };
    let Some(entity) = decl
        .children()
        .find(|n| matches!(n.kind(), SyntaxKind::NAME | SyntaxKind::SELECTED_NAME))
        .and_then(|n| crate::resolver::mark_token(&n))
        .map(|t| t.text().to_ascii_lowercase())
    else {
        return;
    };
    let entity = entity.as_str();
    // The configured entity must be in the configuration's library.
    let entity_unit =
        u.analysis.units().iter().position(|i| {
            i.kind == DeclKind::Entity && i.name == entity && i.library == info.library
        });
    let Some(entity_unit) = entity_unit else {
        if u.analysis
            .units()
            .iter()
            .any(|i| i.kind == DeclKind::Entity && i.name == entity)
        {
            u.push(
                out,
                codes::CONFIGURATION,
                info.name_range,
                format!(
                    "entity `{entity}` is not in library `{}`, the configuration's",
                    info.library
                ),
            );
        }
        return;
    };
    // `for arch` names an architecture of the entity; `for label : comp`
    // names an instance of that architecture.
    let Some(block) = u
        .node
        .descendants()
        .find(|n| n.kind() == SyntaxKind::BLOCK_CONFIGURATION)
    else {
        return;
    };
    let Some(arch_token) = block
        .children()
        .find(|n| matches!(n.kind(), SyntaxKind::NAME | SyntaxKind::SELECTED_NAME))
        .and_then(|n| crate::resolver::mark_token(&n))
    else {
        return;
    };
    let arch = arch_token.text().to_ascii_lowercase();
    let arch_unit = u.analysis.units().iter().position(|i| {
        i.kind == DeclKind::Architecture
            && i.name == arch
            && i.primary.as_deref() == Some(entity)
            && i.library == info.library
    });
    let Some(arch_unit) = arch_unit else {
        u.push(
            out,
            codes::CONFIGURATION,
            arch_token.text_range(),
            format!(
                "entity `{entity}` has no architecture `{}`",
                arch_token.text()
            ),
        );
        return;
    };
    let _ = entity_unit;
    let arch_info = &u.analysis.units()[arch_unit];
    let arch_root = u.analysis.files()[arch_info.file as usize].syntax();
    let Some(arch_node) = arch_root
        .children()
        .filter(|n| n.kind() == SyntaxKind::DESIGN_UNIT)
        .nth(arch_info.index)
    else {
        return;
    };
    // Instances of the architecture, by label, with the unit they name.
    let mut instances: FxHashMap<String, String> = FxHashMap::default();
    for inst in arch_node
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::COMPONENT_INSTANTIATION_STMT)
    {
        let label = inst
            .children()
            .find(|n| n.kind() == SyntaxKind::LABEL)
            .and_then(|l| l.first_token())
            .map(|t| t.text().to_ascii_lowercase());
        let unit = inst
            .children()
            .find(|n| matches!(n.kind(), SyntaxKind::NAME | SyntaxKind::SELECTED_NAME))
            .and_then(|n| crate::resolver::mark_token(&n))
            .map(|t| t.text().to_ascii_lowercase());
        if let (Some(label), Some(unit)) = (label, unit) {
            instances.insert(label, unit);
        }
    }
    for component in block
        .children()
        .filter(|n| n.kind() == SyntaxKind::COMPONENT_CONFIGURATION)
    {
        let tokens: Vec<_> = component
            .children()
            .find(|n| n.kind() == SyntaxKind::IDENT_LIST)
            .map(|l| {
                l.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
                    .collect()
            })
            .unwrap_or_default();
        let colon = tokens.len();
        let comp = component
            .children()
            .find(|n| matches!(n.kind(), SyntaxKind::NAME | SyntaxKind::SELECTED_NAME))
            .and_then(|n| crate::resolver::mark_token(&n));
        let Some(comp) = comp else { continue };
        let comp_name = comp.text().to_ascii_lowercase();
        for label in &tokens[..colon] {
            if !matches!(label.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT) {
                continue;
            }
            let key = label.text().to_ascii_lowercase();
            match instances.get(&key) {
                None => u.push(
                    out,
                    codes::CONFIGURATION,
                    label.text_range(),
                    format!(
                        "architecture `{}` has no instance labeled `{}`",
                        arch_token.text(),
                        label.text()
                    ),
                ),
                Some(unit) if *unit != comp_name => u.push(
                    out,
                    codes::CONFIGURATION,
                    comp.text_range(),
                    format!(
                        "instance `{}` is of `{unit}`, not `{}`",
                        label.text(),
                        comp.text()
                    ),
                ),
                Some(_) => {}
            }
        }
    }
}

// ---- E15, E6: unit order in a file and circular dependencies ----------------

pub(super) fn file_order(
    analysis: &Analysis,
    file: FileId,
    enabled: Enabled,
    out: &mut Vec<Diagnostic>,
) {
    let units = analysis.units();
    let mine: Vec<usize> = analysis.file_units(file).map(|u| u as usize).collect();
    if enabled(codes::DECLARED_BEFORE) {
        for &i in &mine {
            let info = &units[i];
            let Some(primary) = info.primary.as_deref() else {
                continue;
            };
            let kind = match info.kind {
                DeclKind::Architecture => DeclKind::Entity,
                DeclKind::PackageBody => DeclKind::Package,
                _ => continue,
            };
            // Its primary unit later in the same file, and nowhere else.
            let later = mine.iter().any(|&j| {
                units[j].kind == kind
                    && units[j].name == primary
                    && units[j].library == info.library
                    && units[j].index > info.index
            });
            let elsewhere = units.iter().any(|j| {
                j.kind == kind && j.name == primary && j.library == info.library && j.file != file
            });
            if later && !elsewhere {
                out.push(Diagnostic {
                    code: codes::DECLARED_BEFORE,
                    file,
                    range: info.name_range,
                    message: format!(
                        "`{}` comes before its {} `{primary}` in this file; it must be analyzed after it",
                        info.name,
                        if kind == DeclKind::Entity { "entity" } else { "package" }
                    ),
                    fix: None,
                    also: Vec::new(),
                });
            }
        }
    }
    if enabled(codes::CIRCULAR_DEPENDENCY) {
        // Packages that use each other, through use clauses of their
        // declarations (bodies may depend on anything).
        let package_deps = |unit: usize| -> Vec<usize> {
            let info = &units[unit];
            let root = analysis.files()[info.file as usize].syntax();
            let Some(node) = root
                .children()
                .filter(|n| n.kind() == SyntaxKind::DESIGN_UNIT)
                .nth(info.index)
            else {
                return Vec::new();
            };
            let mut deps = Vec::new();
            for clause in node
                .children()
                .filter(|n| n.kind() == SyntaxKind::CONTEXT_CLAUSE)
                .flat_map(|c| c.children())
                .filter(|n| n.kind() == SyntaxKind::USE_CLAUSE)
            {
                for item in clause.children() {
                    let text = item.text().to_string().to_ascii_lowercase();
                    let mut parts = text.split('.').map(str::trim);
                    let (Some(library), Some(name)) = (parts.next(), parts.next()) else {
                        continue;
                    };
                    let library = if library == "work" {
                        info.library.as_str()
                    } else {
                        library
                    };
                    if let Some(dep) = units.iter().position(|u| {
                        u.kind == DeclKind::Package && u.name == name && u.library == library
                    }) && dep != unit
                        && !deps.contains(&dep)
                    {
                        deps.push(dep);
                    }
                }
            }
            deps
        };
        for &start in &mine {
            if units[start].kind != DeclKind::Package {
                continue;
            }
            // Depth-first search back to `start`.
            let mut stack = vec![(start, vec![start])];
            let mut seen = FxHashSet::default();
            let mut cycle = None;
            while let Some((unit, path)) = stack.pop() {
                for dep in package_deps(unit) {
                    if dep == start {
                        cycle = Some(path.clone());
                        break;
                    }
                    if seen.insert(dep) && path.len() < 32 {
                        let mut p = path.clone();
                        p.push(dep);
                        stack.push((dep, p));
                    }
                }
                if cycle.is_some() {
                    break;
                }
            }
            if let Some(path) = cycle {
                let names: Vec<String> = path
                    .iter()
                    .chain(std::iter::once(&start))
                    .map(|&i| format!("`{}`", units[i].name))
                    .collect();
                out.push(Diagnostic {
                    code: codes::CIRCULAR_DEPENDENCY,
                    file,
                    range: units[start].name_range,
                    message: format!("circular dependency: {}", names.join(" -> ")),
                    fix: None,
                    also: Vec::new(),
                });
            }
        }
    }
}

/// `others` must be alone in its choices and the last case alternative,
/// aggregate association or selected choice.
fn others_positions(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let choices = |n: &SyntaxNode| n.children().find(|c| c.kind() == CHOICES);
    for node in u.nodes(CASE_STMT) {
        let items = node.children().filter(|n| n.kind() == CASE_ALTERNATIVE);
        others_position(u, items.map(|n| choices(&n)), "case alternative", out);
    }
    for node in u.nodes(AGGREGATE) {
        let items = node.children().filter(|n| n.kind() == ELEMENT_ASSOCIATION);
        others_position(u, items.map(|n| choices(&n)), "association", out);
    }
    for node in u.nodes(SELECTED_ASSIGN_STMT) {
        // `with s select x <= a when others, b when c;`
        let Some(waveforms) = node.children().find(|n| n.kind() == SELECTED_WAVEFORMS) else {
            continue;
        };
        let items = waveforms.children().filter(|n| n.kind() == CHOICES);
        others_position(u, items.map(Some), "choice", out);
    }
}

fn others_position(
    u: &Unit,
    items: impl Iterator<Item = Option<SyntaxNode>>,
    what: &str,
    out: &mut Vec<Diagnostic>,
) {
    let mut items = items.peekable();
    while let Some(choices) = items.next() {
        let Some(choices) = choices else { continue };
        let Some(others) = choices.child_token(|k| k == SyntaxKind::OTHERS_KW) else {
            continue;
        };
        let alone = choices
            .children_with_tokens()
            .filter(|e| !e.kind().is_trivia())
            .count()
            == 1;
        let message = if !alone {
            "`others` cannot be combined with other choices".to_string()
        } else if items.peek().is_some() {
            format!("`others` must be the last {what}")
        } else {
            continue;
        };
        u.push(out, codes::OTHERS_POSITION, others.text_range(), message);
    }
}

// ---- aliases -----------------------------------------------------------------------

/// The type a type or subtype declaration is of.
fn base_type(u: &Unit, mut id: DeclId) -> Option<DeclId> {
    for _ in 0..32 {
        let decl = u.decl(id)?;
        match decl.kind {
            DeclKind::Type => return Some(id),
            DeclKind::Subtype => id = decl.subtype?,
            _ => return None,
        }
    }
    None
}

/// `alias a : t is n;`: a subtype indication only for an object, and of
/// the type of the object.
// shortcut: an alias of an element or a slice (`is s(3)`) is not checked; read the element type when a design needs it.
fn alias(u: &Unit, node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let Some(indication) = node.children().find(|c| c.kind() == SUBTYPE_INDICATION) else {
        return;
    };
    let Some(named) = node
        .children()
        .last()
        .filter(|n| matches!(n.kind(), NAME | SELECTED_NAME))
    else {
        return;
    };
    let Some((object, decl)) = u.named(&named) else {
        return;
    };
    if !decl.kind.is_object() {
        if !matches!(decl.kind, DeclKind::Alias) {
            let message = format!(
                "`{}` is not an object: its alias cannot have a subtype indication",
                decl.spelling
            );
            u.push(out, codes::ALIAS, trimmed(&indication), message);
        }
        return;
    }
    let mut mark = indication
        .children()
        .find(|c| c.kind() != RESOLUTION_INDICATION);
    while let Some(m) = mark.clone().filter(|m| m.kind() == CALL_EXPR) {
        mark = m.children().next();
    }
    let Some((mark, _)) = mark.and_then(|m| u.named(&m)) else {
        return;
    };
    let given = base_type(u, mark);
    let of_object = u
        .decl(object)
        .and_then(|d| d.subtype)
        .and_then(|t| base_type(u, t));
    if let (Some(given), Some(of_object)) = (given, of_object)
        && given != of_object
        && let Some(t) = u.decl(of_object)
    {
        let message = format!(
            "`{}` is of type `{}`: the subtype of its alias must be of that type",
            decl.spelling, t.spelling
        );
        u.push(out, codes::ALIAS, trimmed(&indication), message);
    }
    // VHDL-93 aliases an object with a subtype only when it is one-dimensional.
    if u.standard < vfl_syntax::Standard::Vhdl2008
        && let Some(def) = of_object
            .and_then(|t| u.decl(t))
            .and_then(|t| t.type_def.clone())
        && let crate::decl::TypeDef::Array { indexes, .. } = &*def
        && indexes.len() > 1
    {
        let message = format!(
            "`{}` is a multidimensional array: before VHDL-2008 its alias takes no subtype indication",
            decl.spelling
        );
        u.push(out, codes::ALIAS, trimmed(&indication), message);
    }
}

// ---- static names ----------------------------------------------------------------

/// Names that must be static: those of sensitivity lists, the actuals of
/// ports (before VHDL-2008, which allows expressions) and the elements of
/// an aggregate target, which also may not name an element twice.
fn static_names(u: &Unit, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let on = u.on(codes::STATIC_NAME);
    let lists = u.nodes(PROCESS_STMT).iter().chain(u.nodes(WAIT_STMT));
    for list in lists.filter_map(|n| n.children().find(|c| c.kind() == SENSITIVITY_LIST)) {
        for name in list.children() {
            if on {
                static_name(u, &name, "a name in a sensitivity list", out);
            }
        }
    }
    if on && u.standard < vfl_syntax::Standard::Vhdl2008 {
        for map in u.nodes(PORT_MAP_ASPECT) {
            let Some(list) = map.children().find(|c| c.kind() == ASSOCIATION_LIST) else {
                continue;
            };
            for element in list.children() {
                if let Some(actual) = element.children().last() {
                    static_name(u, &actual, "the actual of a port", out);
                }
            }
        }
    }
    // `generic map (s)`: the actual of a generic is globally static, never an
    // object that changes (its attributes, `s'length`, are another name).
    if on {
        for map in u.nodes(GENERIC_MAP_ASPECT) {
            let Some(list) = map.children().find(|c| c.kind() == ASSOCIATION_LIST) else {
                continue;
            };
            for actual in list.children().filter_map(|e| e.children().last()) {
                let kind = match u.named(&actual).map(|(_, d)| d.kind) {
                    _ if actual.kind() != NAME => continue,
                    Some(DeclKind::Signal) => "signal",
                    Some(DeclKind::Variable) => "variable",
                    Some(DeclKind::Port { .. }) => "port",
                    _ => continue,
                };
                let message = format!(
                    "the actual of a generic is a static expression: `{}` is a {kind}",
                    trimmed_text(&actual)
                );
                u.push(out, codes::STATIC_NAME, trimmed(&actual), message);
            }
        }
    }
    for statement in u
        .nodes(SIGNAL_ASSIGN_STMT)
        .iter()
        .chain(u.nodes(VARIABLE_ASSIGN_STMT))
    {
        let Some(target) = statement
            .children()
            .next()
            .filter(|t| t.kind() == AGGREGATE)
        else {
            continue;
        };
        let mut seen: Vec<String> = Vec::new();
        for element in target
            .children()
            .filter(|e| e.kind() == ELEMENT_ASSOCIATION)
        {
            let Some(name) = element.children().last() else {
                continue;
            };
            if on {
                static_name(u, &name, "an element of an aggregate target", out);
            }
            let key: String = name
                .text()
                .to_string()
                .chars()
                .filter(|c| !c.is_whitespace())
                .flat_map(char::to_lowercase)
                .collect();
            if seen.contains(&key) {
                if u.on(codes::ASSOCIATION) {
                    let message = format!(
                        "`{}` is assigned twice by this aggregate",
                        trimmed_text(&name)
                    );
                    u.push(out, codes::ASSOCIATION, trimmed(&name), message);
                }
            } else {
                seen.push(key);
            }
        }
    }
}

fn trimmed_text(n: &SyntaxNode) -> String {
    n.text().to_string().trim().to_string()
}

/// Reports an index or a slice bound of a name of an object (`s(k)`,
/// `m(0 to n)`) that reads a variable, a signal, a port or the parameter of a
/// loop statement (a generate parameter is static).
// shortcut: parameters, attributes and function calls in an index are taken as static; check them when a design needs it.
fn static_name(u: &Unit, name: &SyntaxNode, what: &str, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let mut layers = Vec::new();
    let mut root = name.clone();
    while matches!(root.kind(), CALL_EXPR | SELECTED_NAME) {
        if root.kind() == CALL_EXPR {
            layers.extend(root.children().find(|c| c.kind() == ASSOCIATION_LIST));
        }
        let Some(prefix) = root.children().next() else {
            return;
        };
        root = prefix;
    }
    let object = |n: &SyntaxNode| {
        u.named(n).is_some_and(|(_, d)| {
            matches!(
                d.kind,
                DeclKind::Signal | DeclKind::Variable | DeclKind::Port { .. }
            )
        })
    };
    if layers.is_empty() || root.kind() != NAME || !object(&root) {
        return;
    }
    for list in layers {
        for r in u.refs_in(list.text_range()) {
            let Some(decl) = super::single_decl(r).and_then(|id| u.decl(id)) else {
                continue;
            };
            // The prefix of an attribute (`s(s'high)`) is not read.
            if u.text[usize::from(r.range.end())..]
                .trim_start()
                .starts_with('\'')
            {
                continue;
            }
            let kind = match decl.kind {
                DeclKind::Signal => "signal",
                DeclKind::Variable => "variable",
                DeclKind::Port { .. } => "port",
                DeclKind::LoopParameter => "loop parameter",
                _ => continue,
            };
            let message = format!(
                "{what} must be a static name: its index reads `{}`, a {kind}",
                decl.spelling
            );
            u.push(out, codes::STATIC_NAME, r.range, message);
            return;
        }
    }
}
