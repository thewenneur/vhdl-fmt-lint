//! The body of a module: its declarations, `always` blocks and
//! continuous assignments.

use std::collections::HashSet;

use vfl_config::DocConfig;
use vfl_syntax::green_walk::descendants_where;
use vfl_verilog_syntax::summary::{self, Module};
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, TextRange};

use super::{File, Known, block_label, child, first_name, items, name_of, simple_ref, tokens};
use crate::model::{Architecture, Assignment, Object, Process, Reset, Subprogram, TypeInfo};

#[derive(Default)]
pub(super) struct Declarations {
    pub signals: Vec<Object>,
    pub constants: Vec<Object>,
    pub types: Vec<TypeInfo>,
    pub subprograms: Vec<Subprogram>,
}

/// The value after `=` in a declarator.
fn initial_value(declarator: &SyntaxNode) -> Option<SyntaxNode> {
    let eq = tokens(declarator).find(|t| t.kind() == K::EQ)?;
    declarator
        .children()
        .find(|n| n.text_range().start() >= eq.text_range().end())
}

/// The unpacked dimensions after a declared name, as written.
fn unpacked(node: &SyntaxNode) -> String {
    node.children()
        .filter(|n| n.kind() == K::DIMENSION)
        .map(|n| summary::collapsed(&n))
        .collect()
}

/// The type of a declaration as written, with the unpacked dimensions of
/// `declarator`.
fn type_text(decl: &SyntaxNode, declarator: &SyntaxNode) -> String {
    let ty = child(decl, K::DATA_TYPE)
        .map(|t| summary::collapsed(&t))
        .unwrap_or_default();
    format!("{ty} {}", unpacked(declarator)).trim().to_owned()
}

/// The text of `node` up to its first `;`: the heading of a function.
fn heading(node: &SyntaxNode) -> String {
    let end = tokens(node)
        .find(|t| t.kind() == K::SEMI)
        .map_or(node.text_range().end(), |t| t.text_range().start());
    let mut out = String::new();
    let mut space = false;
    for token in node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.text_range().end() <= end)
    {
        if token.kind().is_trivia() {
            space = !out.is_empty();
            continue;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
        }
        out.push_str(token.text());
    }
    out
}

/// The declarations among the items of `node` (a module, an interface or
/// a package), but for the names `skip` takes: the ports and parameters,
/// which are documented with the unit.
pub(super) fn declarations(
    file: &File,
    node: &SyntaxNode,
    skip: &dyn Fn(&str) -> bool,
    out: &mut Declarations,
) {
    items(node, &mut |item| match item.kind() {
        K::NET_DECL | K::DATA_DECL | K::PARAM_DECL => {
            let target = if item.kind() == K::PARAM_DECL {
                &mut out.constants
            } else {
                &mut out.signals
            };
            for d in item.children().filter(|n| n.kind() == K::DECLARATOR) {
                let Some(name) = name_of(&d).filter(|n| !skip(n)) else {
                    continue;
                };
                target.push(Object {
                    name,
                    ty: type_text(item, &d),
                    value: initial_value(&d).map(|v| summary::collapsed(&v)),
                    description: file.describe(&d, item),
                });
            }
        }
        K::TYPEDEF_DECL => {
            let (Some(name), Some(ty)) = (name_of(item), child(item, K::DATA_TYPE)) else {
                return;
            };
            let first = ty.first_child();
            let kind = match first.as_ref().map(|n| n.kind()) {
                Some(K::ENUM_TYPE) => "enum",
                Some(K::STRUCT_TYPE) => match first.and_then(|n| n.first_token()) {
                    Some(t) if t.kind() == K::UNION_KW => "union",
                    _ => "struct",
                },
                _ => "typedef",
            };
            out.types.push(TypeInfo {
                name,
                kind,
                definition: type_text(item, item),
                description: file.describe(item, item),
                fields: Vec::new(),
            });
        }
        K::FUNCTION_DECL | K::TASK_DECL => {
            if let Some(name) = name_of(item) {
                out.subprograms.push(Subprogram {
                    name,
                    signature: heading(item),
                    description: file.describe(item, item),
                });
            }
        }
        _ => {}
    });
}

/// The statement a procedure runs, past its event control.
pub(crate) fn procedure_body(procedure: &SyntaxNode) -> Option<SyntaxNode> {
    let mut statement = procedure.children().next()?;
    while statement.kind() == K::TIMED_STMT {
        statement = statement
            .children()
            .find(|n| !matches!(n.kind(), K::EVENT_CONTROL | K::DELAY))?;
    }
    Some(statement)
}

/// An `if` statement: its condition, its statement and the statement of
/// its `else`.
pub(crate) fn if_parts(
    node: &SyntaxNode,
) -> Option<(SyntaxNode, Option<SyntaxNode>, Option<SyntaxNode>)> {
    let mut children = node.children().filter(|n| n.kind() != K::LABEL);
    let condition = children.next()?;
    let then = children.next().filter(|n| n.kind() != K::ELSE_CLAUSE);
    let otherwise = child(node, K::ELSE_CLAUSE).and_then(|e| e.children().next());
    Some((condition, then, otherwise))
}

/// A `case` item: its labels (none for `default`) and its statement.
pub(crate) fn case_item(item: &SyntaxNode) -> (Vec<SyntaxNode>, Option<SyntaxNode>) {
    let colon = tokens(item)
        .find(|t| t.kind() == K::COLON)
        .map(|t| t.text_range().start());
    let mut labels = Vec::new();
    let mut statement = None;
    for child in item.children() {
        match colon {
            Some(colon) if child.text_range().start() < colon => labels.push(child),
            _ => statement = Some(child),
        }
    }
    (labels, statement)
}

/// The expression a `case` statement selects on.
pub(crate) fn case_selector(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children()
        .find(|n| !matches!(n.kind(), K::CASE_ITEM | K::LABEL))
}

/// The statements of a block, or the statement itself.
pub(crate) fn statements(statement: &SyntaxNode) -> Vec<SyntaxNode> {
    match statement.kind() {
        K::BLOCK_STMT => statement
            .children()
            .filter(|n| !matches!(n.kind(), K::END_LABEL | K::LOCAL_DECL | K::LABEL))
            .collect(),
        _ => vec![statement.clone()],
    }
}

/// The `NAME_REF`s an assignment target writes, and whether each is
/// written whole.
pub(crate) fn targets(target: &SyntaxNode, out: &mut Vec<(SyntaxNode, bool)>) {
    match target.kind() {
        K::NAME_REF => out.push((target.clone(), true)),
        K::INDEX_EXPR | K::FIELD_EXPR => {
            let mut base = target.clone();
            while matches!(base.kind(), K::INDEX_EXPR | K::FIELD_EXPR) {
                match base.first_child() {
                    Some(b) => base = b,
                    None => return,
                }
            }
            if base.kind() == K::NAME_REF {
                out.push((base, false));
            }
        }
        K::CONCAT_EXPR | K::ASSIGNMENT_PATTERN | K::PATTERN_ITEM | K::PAREN_EXPR => {
            for child in target.children() {
                targets(&child, out);
            }
        }
        // `{<< 8 {a, b}} = p`: the slice size is read, not written.
        K::STREAMING_EXPR => {
            for child in target.children().filter(|c| c.kind() == K::CONCAT_EXPR) {
                targets(&child, out);
            }
        }
        _ => {}
    }
}

/// Whether a statement assigns: `a = b`, `a <= b`, `a += b`.
pub(crate) fn is_assignment(kind: K) -> bool {
    matches!(
        kind,
        K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN | K::COMPOUND_ASSIGN
    )
}

/// The value of a one-bit literal: `1'b0`, `0`, `'1`.
fn bit_literal(node: &SyntaxNode) -> Option<bool> {
    if node.kind() != K::LITERAL {
        return None;
    }
    let text = node.text().to_string();
    let digits = text
        .rsplit(['b', 'B', 'h', 'H', 'd', 'D', '\''])
        .next()?
        .trim();
    match digits {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

/// A test of one signal: `rst`, `!rst_n`, `~rst_n`, `rst == 1'b1`,
/// `rst_n == 0`. The signal and whether the test is true when it is high
/// (`None` when compared with a parameter).
fn signal_test(node: &SyntaxNode) -> Option<(String, Option<bool>)> {
    match node.kind() {
        K::NAME_REF => Some((simple_ref(node)?, Some(true))),
        K::PAREN_EXPR => signal_test(&node.first_child()?),
        K::UNARY_EXPR if tokens(node).any(|t| matches!(t.kind(), K::BANG | K::TILDE)) => {
            let (name, high) = signal_test(&node.first_child()?)?;
            Some((name, high.map(|h| !h)))
        }
        K::BINARY_EXPR => {
            let equal = match tokens(node).next()?.kind() {
                K::EQ2 | K::EQ3 => true,
                K::NEQ | K::NEQ2 => false,
                _ => return None,
            };
            let mut operands = node.children();
            let (a, b) = (operands.next()?, operands.next()?);
            let (signal, value) = match (simple_ref(&a), simple_ref(&b)) {
                // `rst == RESET_LEVEL`.
                (Some(signal), Some(_)) => return Some((signal, None)),
                (Some(signal), None) => (signal, b),
                (None, Some(signal)) => (signal, a),
                (None, None) => return None,
            };
            Some((signal, Some(bit_literal(&value)? == equal)))
        }
        _ => None,
    }
}

/// How an `always` block is clocked.
pub(crate) struct Clocking {
    pub clock: String,
    pub falling: bool,
    pub reset: Option<Reset>,
    /// What runs on the clock edge: the block's statement, or the `else`
    /// of the test of its asynchronous reset.
    pub body: Option<SyntaxNode>,
}

/// One signal of an event control: its name as written, its edge and the
/// event as written (`posedge clk`).
struct Event {
    signal: String,
    edge: Option<K>,
    text: String,
}

fn events(procedure: &SyntaxNode) -> (Vec<Event>, bool) {
    let control = procedure
        .children()
        .next()
        .filter(|n| n.kind() == K::TIMED_STMT)
        .and_then(|t| child(&t, K::EVENT_CONTROL));
    let Some(control) = control else {
        return (Vec::new(), false);
    };
    // `@*` or `@(*)`.
    let star = tokens(&control).any(|t| t.kind() == K::STAR);
    let events = control
        .children()
        .filter(|n| n.kind() == K::EVENT_EXPR)
        .filter_map(|e| {
            let edge = tokens(&e)
                .map(|t| t.kind())
                .find(|k| matches!(k, K::POSEDGE_KW | K::NEGEDGE_KW | K::EDGE_KW));
            let mut signal = e.children().next()?;
            // `posedge (clk)`, as macros write it.
            while signal.kind() == K::PAREN_EXPR {
                signal = signal.first_child()?;
            }
            Some(Event {
                signal: summary::collapsed(&signal),
                edge,
                text: summary::collapsed(&e),
            })
        })
        .collect();
    (events, star)
}

fn is_always(procedure: &SyntaxNode) -> bool {
    tokens(procedure).next().is_some_and(|t| {
        matches!(
            t.kind(),
            K::ALWAYS_KW | K::ALWAYS_COMB_KW | K::ALWAYS_FF_KW | K::ALWAYS_LATCH_KW
        )
    })
}

/// The clock of an `always` block on edges, with its reset: the signal
/// its one `if` tests first, when that is another edge of the event list
/// (asynchronous) or is named like a reset (synchronous).
pub(crate) fn clocking(procedure: &SyntaxNode) -> Option<Clocking> {
    let (events, _) = events(procedure);
    if events.is_empty() || events.iter().any(|e| e.edge.is_none()) {
        return None;
    }
    let body = procedure_body(procedure);
    let test = body
        .as_ref()
        .map(statements)
        .filter(|s| s.len() == 1 && s[0].kind() == K::IF_STMT)
        .and_then(|s| if_parts(&s[0]))
        .and_then(|(condition, _, otherwise)| Some((signal_test(&condition)?, otherwise)));
    let resets = |name: &str| {
        let lower = name.to_ascii_lowercase();
        lower.contains("rst") || lower.contains("reset")
    };
    let mut reset = None;
    let mut edge_body = body;
    if let Some(((signal, active_high), otherwise)) = test {
        match events.iter().find(|e| e.signal == signal) {
            Some(event) if events.len() > 1 => {
                reset = Some(Reset {
                    signal,
                    asynchronous: true,
                    active_high: active_high.or(match event.edge {
                        Some(K::POSEDGE_KW) => Some(true),
                        Some(K::NEGEDGE_KW) => Some(false),
                        _ => None,
                    }),
                });
                edge_body = otherwise;
            }
            None if resets(&signal) => {
                reset = Some(Reset {
                    signal,
                    asynchronous: false,
                    active_high,
                });
            }
            _ => {}
        }
    }
    // The clock is the edge that is not the reset; without a reset found,
    // the first one not named like a reset.
    let clock = events
        .iter()
        .find(|e| match &reset {
            Some(r) => e.signal != r.signal,
            None => !resets(&e.signal),
        })
        .or(events.first())?;
    Some(Clocking {
        clock: clock.signal.clone(),
        falling: clock.edge == Some(K::NEGEDGE_KW),
        reset,
        body: edge_body,
    })
}

/// The names declared in a block: its local variables, and those of its
/// loops.
pub(crate) fn locals(node: &SyntaxNode) -> HashSet<String> {
    descendants_where(node, |k| k == K::LOCAL_DECL)
        .iter()
        .flat_map(|decl| decl.children())
        .filter(|n| n.kind() == K::DECLARATOR)
        .filter_map(|d| name_of(&d))
        .collect()
}

/// The names read under `node`, each once, in order: every name but the
/// `written` ones, the local ones, and the names of functions and types.
fn reads(node: &SyntaxNode, written: &[TextRange], locals: &HashSet<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in descendants_where(node, |k| k == K::NAME_REF) {
        let callee = name.parent().is_some_and(|p| {
            matches!(p.kind(), K::CALL_EXPR | K::CAST_EXPR | K::DATA_TYPE)
                && p.first_child().as_ref() == Some(&name)
        });
        // `'{valid: busy}` names a member, it does not read `valid`.
        let key = name.parent().is_some_and(|p| {
            p.kind() == K::PATTERN_ITEM
                && p.first_child().as_ref() == Some(&name)
                && tokens(&p).any(|t| t.kind() == K::COLON)
        });
        if callee
            || key
            || written.contains(&name.text_range())
            || tokens(&name).any(|t| t.kind() == K::COLON2)
        {
            continue;
        }
        if let Some(first) = first_name(&name)
            && !locals.contains(&first)
            && !out.contains(&first)
        {
            out.push(first);
        }
    }
    out
}

/// The names the assignments under `node` write, each once, in order;
/// and the `NAME_REF`s they write whole without reading them.
fn drives(node: &SyntaxNode, locals: &HashSet<String>) -> (Vec<String>, Vec<TextRange>) {
    let mut names: Vec<String> = Vec::new();
    let mut written = Vec::new();
    for assign in descendants_where(node, |k| is_assignment(k) || k == K::ASSIGN_EXPR) {
        let mut found = Vec::new();
        if let Some(target) = assign.first_child() {
            targets(&target, &mut found);
        }
        for (name, _) in found {
            // `a += b` reads `a`.
            if assign.kind() != K::COMPOUND_ASSIGN {
                written.push(name.text_range());
            }
            if let Some(first) = first_name(&name)
                && !locals.contains(&first)
                && !names.contains(&first)
            {
                names.push(first);
            }
        }
    }
    (names, written)
}

fn process(file: &File, node: &SyntaxNode) -> Process {
    let (events, star) = events(node);
    let combinational = star
        || tokens(node)
            .next()
            .is_some_and(|t| matches!(t.kind(), K::ALWAYS_COMB_KW | K::ALWAYS_LATCH_KW));
    let clocking = clocking(node);
    let locals = locals(node);
    let (drives, written) = drives(node, &locals);
    Process {
        label: procedure_body(node).and_then(|b| block_label(&b)),
        line: file.line(node),
        sensitivity: if combinational {
            vec!["*".to_owned()]
        } else {
            events.into_iter().map(|e| e.text).collect()
        },
        falling: clocking.as_ref().is_some_and(|c| c.falling),
        reset: clocking.as_ref().and_then(|c| c.reset.clone()),
        clock: clocking.map(|c| c.clock),
        drives,
        reads: reads(node, &written, &locals),
        description: file.clean(&summary::leading_comment(node)),
    }
}

/// The body of a module or an interface, but for its instances.
pub(super) fn architecture(
    file: &File,
    node: &SyntaxNode,
    m: &Module,
    known: &Known,
    config: &DocConfig,
) -> Architecture {
    let mut arch = Architecture::default();
    let mut found = Declarations::default();
    let interface = |name: &str| {
        m.ports.iter().any(|p| p.name == name) || m.parameters.iter().any(|p| p.name == name)
    };
    declarations(file, node, &interface, &mut found);
    let none = HashSet::new();
    items(node, &mut |item| match item.kind() {
        K::CONTINUOUS_ASSIGN => {
            for assign in item.children().filter(|n| n.kind() == K::ASSIGN_EXPR) {
                let (targets, written) = drives(&assign, &none);
                let reads = reads(&assign, &written, &none);
                for target in targets {
                    arch.assignments.push(Assignment {
                        label: None,
                        line: file.line(&assign),
                        target,
                        reads: reads.clone(),
                    });
                }
            }
        }
        // `wire full = count == DEPTH;`
        K::NET_DECL => {
            for d in item.children().filter(|n| n.kind() == K::DECLARATOR) {
                if let (Some(target), Some(value)) = (name_of(&d), initial_value(&d)) {
                    arch.assignments.push(Assignment {
                        label: None,
                        line: file.line(&d),
                        target,
                        reads: reads(&value, &[], &none),
                    });
                }
            }
        }
        K::PROCEDURE if config.processes && is_always(item) => {
            arch.processes.push(process(file, item));
        }
        _ => {}
    });
    if config.fsm {
        arch.fsms = super::fsm::detect(file, node, known);
    }
    if config.processes && config.diagrams.combinational {
        arch.cones = crate::logic::verilog::cones(node);
    }
    if config.signals {
        arch.signals = found.signals;
    }
    if config.constants {
        arch.constants = found.constants;
    }
    if config.types {
        arch.types = found.types;
    }
    if config.subprograms {
        arch.subprograms = found.subprograms;
    }
    arch
}
