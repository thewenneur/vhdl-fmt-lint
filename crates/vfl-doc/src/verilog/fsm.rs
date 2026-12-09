//! State machines of a module: a `case` on a state variable whose items
//! assign the next state, to the variable itself (one `always` block) or
//! to the variable its register takes its value from (two blocks). A
//! state is a member of the variable's enumeration, or a constant used as
//! a label of the `case` (`localparam IDLE = 0;`).

use std::collections::{HashMap, HashSet};

use vfl_syntax::green_walk::descendants_where;
use vfl_verilog_syntax::summary;
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode};

use super::body::{case_item, case_selector, if_parts, is_assignment, procedure_body};
use super::{File, Known, block_label, child, enum_members, name_of, simple_ref, tokens};
use crate::fsm::{Fsm, Transition};

/// A variable that can hold a state.
struct Variable {
    /// Its type as written.
    type_name: String,
    /// The members of its enumeration, if it has one.
    members: Option<Vec<String>>,
    default: Option<SyntaxNode>,
    description: String,
}

/// The name of an expression that is one name, in parentheses or not:
/// `state`, `pkg::IDLE` (as `IDLE`).
fn name(expr: &SyntaxNode) -> Option<String> {
    match expr.kind() {
        K::PAREN_EXPR => name(&expr.first_child()?),
        K::NAME_REF if tokens(expr).any(|t| t.kind() == K::DOT) => None,
        K::NAME_REF => tokens(expr)
            .last()
            .filter(|t| matches!(t.kind(), K::IDENT | K::ESC_IDENT))
            .map(|t| t.text().to_owned()),
        _ => None,
    }
}

/// The states an expression gives, each with the condition it is given
/// under: `S`, or `c ? S : T`. Empty for anything else.
fn state_values(expr: &SyntaxNode, states: &[String]) -> Vec<(String, Option<String>)> {
    match expr.kind() {
        K::PAREN_EXPR => expr
            .first_child()
            .map(|e| state_values(&e, states))
            .unwrap_or_default(),
        K::CONDITIONAL_EXPR => {
            let parts: Vec<SyntaxNode> = expr.children().collect();
            let [condition, then, otherwise] = parts.as_slice() else {
                return Vec::new();
            };
            let condition = term(condition);
            let mut out = Vec::new();
            for (value, inner) in state_values(then, states) {
                out.push((value, Some(and(Some(condition.clone()), inner))));
            }
            for (value, inner) in state_values(otherwise, states) {
                out.push((value, Some(and(Some("else".to_owned()), inner))));
            }
            out
        }
        _ => name(expr)
            .filter(|n| states.contains(n))
            .map(|n| vec![(n, None)])
            .unwrap_or_default(),
    }
}

/// A condition as one term of an `&&`: in parentheses when an operator
/// outside any bracket binds less tightly.
fn term(condition: &SyntaxNode) -> String {
    let text = summary::collapsed(condition);
    let mut depth = 0usize;
    let bytes = text.as_bytes();
    let loose = bytes.iter().enumerate().any(|(i, b)| {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && (*b == b'?' || (*b == b'|' && bytes.get(i + 1) == Some(&b'|')))
    });
    if loose { format!("({text})") } else { text }
}

fn and(outer: Option<String>, inner: Option<String>) -> String {
    match (outer, inner) {
        (Some(a), Some(b)) => format!("{a} && {b}"),
        (a, b) => a.or(b).unwrap_or_default(),
    }
}

/// The conditions under which `node` runs inside `item`: the tests of
/// the `if` statements and the labels of the `case` items between them.
fn conditions(node: &SyntaxNode, item: &SyntaxNode) -> Option<String> {
    let mut parts = Vec::new();
    let mut inner = node.clone();
    while let Some(parent) = inner.parent() {
        if parent == *item {
            break;
        }
        match parent.kind() {
            K::IF_STMT => {
                if let Some((condition, then, _)) = if_parts(&parent)
                    && then.as_ref() == Some(&inner)
                {
                    parts.push(term(&condition));
                }
            }
            // `else if (c)` is under `c` alone.
            K::ELSE_CLAUSE if inner.kind() != K::IF_STMT => parts.push("else".to_owned()),
            K::CASE_ITEM => {
                let selector = parent.parent().as_ref().and_then(case_selector);
                let labels: Vec<String> = (case_item(&parent).0.iter())
                    .map(summary::collapsed)
                    .collect();
                if let Some(selector) = selector
                    && !labels.is_empty()
                {
                    parts.push(format!(
                        "{} == {}",
                        summary::collapsed(&selector),
                        labels.join(", ")
                    ));
                }
            }
            _ => {}
        }
        inner = parent;
    }
    parts.reverse();
    (!parts.is_empty()).then(|| parts.join(" && "))
}

/// The variable an assignment writes whole, and the value it gives it.
fn assignment(assign: &SyntaxNode) -> Option<(String, SyntaxNode)> {
    if !matches!(assign.kind(), K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN) {
        return None;
    }
    let target = simple_ref(&assign.first_child()?)?;
    Some((target, assign.children().last()?))
}

/// The state machines of a module.
pub(super) fn detect(file: &File, module: &SyntaxNode, known: &Known) -> Vec<Fsm> {
    let cases = descendants_where(module, |k| k == K::CASE_STMT);
    if cases.is_empty() {
        return Vec::new();
    }
    // The enumerations the module declares, then those of the packages.
    let mut enums: HashMap<String, Vec<String>> = HashMap::new();
    let mut constants: HashSet<String> = HashSet::new();
    let mut variables: HashMap<String, Variable> = HashMap::new();
    for decl in descendants_where(module, |k| {
        matches!(
            k,
            K::TYPEDEF_DECL | K::PARAM_DECL | K::DATA_DECL | K::NET_DECL | K::PORT_DECL | K::PORT
        )
    }) {
        let ty = child(&decl, K::DATA_TYPE);
        let declarators = || decl.children().filter(|n| n.kind() == K::DECLARATOR);
        match decl.kind() {
            K::TYPEDEF_DECL => {
                if let (Some(name), Some(members)) =
                    (name_of(&decl), ty.as_ref().and_then(enum_members))
                {
                    enums.insert(name, members);
                }
            }
            K::PARAM_DECL => constants.extend(declarators().filter_map(|d| name_of(&d))),
            _ => {
                let Some(ty) = ty else { continue };
                // `state_e`, or `pkg::state_e`.
                let named = child(&ty, K::NAME_REF).and_then(|n| name(&n));
                let members = enum_members(&ty).or_else(|| {
                    let named = named.as_ref()?;
                    enums.get(named).or_else(|| known.enums.get(named)).cloned()
                });
                let type_name = named.unwrap_or_else(|| summary::collapsed(&ty));
                // A port of the list holds its own name.
                let holders: Vec<SyntaxNode> = if decl.kind() == K::PORT {
                    vec![decl.clone()]
                } else {
                    declarators().collect()
                };
                for holder in holders {
                    let Some(name) = name_of(&holder) else {
                        continue;
                    };
                    let eq = tokens(&holder).find(|t| t.kind() == K::EQ);
                    variables.entry(name).or_insert(Variable {
                        type_name: type_name.clone(),
                        members: members.clone(),
                        default: eq.and_then(|eq| {
                            holder
                                .children()
                                .find(|n| n.text_range().start() >= eq.text_range().end())
                        }),
                        description: file.describe(&holder, &decl),
                    });
                }
            }
        }
    }
    // Every assignment of the module's blocks, with the variable it
    // writes; and the variables each register takes its value from
    // (`state_q <= state_d`).
    let assignments: Vec<(SyntaxNode, String, SyntaxNode)> =
        descendants_where(module, |k| k == K::PROCEDURE)
            .iter()
            .flat_map(|p| descendants_where(p, is_assignment))
            .filter_map(|a| assignment(&a).map(|(target, value)| (a, target, value)))
            .collect();
    let next_of = |state: &str| -> Vec<String> {
        assignments
            .iter()
            .filter(|(_, target, _)| target == state)
            .filter_map(|(_, _, value)| name(value))
            .filter(|n| n != state && variables.contains_key(n))
            .collect()
    };

    let mut machines: Vec<Fsm> = Vec::new();
    for case in &cases {
        let Some(state) = case_selector(case).and_then(|s| name(&s)) else {
            continue;
        };
        let items: Vec<(Vec<SyntaxNode>, SyntaxNode)> = case
            .children()
            .filter(|n| n.kind() == K::CASE_ITEM)
            .map(|item| (case_item(&item).0, item))
            .collect();
        let variable = variables.get(&state);
        let states: Vec<String> = match variable.and_then(|v| v.members.clone()) {
            Some(members) => members,
            // Constants as labels: every label is one.
            None => {
                let labels: Vec<Option<String>> = items
                    .iter()
                    .flat_map(|(labels, _)| labels.iter().map(name))
                    .collect();
                let mut states = Vec::new();
                for label in &labels {
                    match label {
                        Some(l) if constants.contains(l) => {
                            if !states.contains(l) {
                                states.push(l.clone());
                            }
                        }
                        _ => {
                            states.clear();
                            break;
                        }
                    }
                }
                states
            }
        };
        if states.len() < 2 {
            continue;
        }
        let index = match machines.iter().position(|m| m.signal == state) {
            Some(index) => index,
            None => {
                machines.push(Fsm {
                    signal: state.clone(),
                    type_name: variable.map(|v| v.type_name.clone()).unwrap_or_default(),
                    states: states.clone(),
                    process: case
                        .ancestors()
                        .find(|n| n.kind() == K::PROCEDURE)
                        .and_then(|p| procedure_body(&p))
                        .and_then(|b| block_label(&b)),
                    description: variable.map(|v| v.description.clone()).unwrap_or_default(),
                    ..Fsm::default()
                });
                machines.len() - 1
            }
        };
        let next = next_of(&state);
        let mut covered: Vec<String> = Vec::new();
        for (labels, item) in &items {
            let from: Vec<String> = if labels.is_empty() {
                // `default`: the states no item before it names.
                (states.iter())
                    .filter(|s| !covered.contains(s))
                    .cloned()
                    .collect()
            } else {
                (labels.iter())
                    .filter_map(name)
                    .filter(|l| states.contains(l))
                    .collect()
            };
            covered.extend(from.iter().cloned());
            for (assign, target, value) in &assignments {
                if !item.text_range().contains_range(assign.text_range())
                    || !(*target == state || next.contains(target))
                {
                    continue;
                }
                let fsm = &mut machines[index];
                if *target != state && fsm.next.is_none() {
                    fsm.next = Some(target.clone());
                }
                let outer = conditions(assign, item);
                for (to, inner) in state_values(value, &states) {
                    let condition = match (&outer, inner) {
                        (None, None) => None,
                        (outer, inner) => Some(and(outer.clone(), inner)),
                    };
                    for from in &from {
                        let transition = Transition {
                            from: from.clone(),
                            to: to.clone(),
                            condition: condition.clone(),
                        };
                        if !fsm.transitions.contains(&transition) {
                            fsm.transitions.push(transition);
                        }
                    }
                }
            }
        }
    }

    // The initial state: a state given to the variable outside of the
    // `case` (the reset branch), else its initial value.
    for fsm in &mut machines {
        let outside = |assign: &SyntaxNode| {
            !assign.ancestors().any(|a| {
                a.kind() == K::CASE_STMT
                    && case_selector(&a).and_then(|s| name(&s)).as_ref() == Some(&fsm.signal)
            })
        };
        let reset = assignments
            .iter()
            .filter(|(assign, target, _)| *target == fsm.signal && outside(assign))
            .find_map(|(_, _, value)| state_values(value, &fsm.states).into_iter().next());
        let default = variables
            .get(&fsm.signal)
            .and_then(|v| v.default.as_ref())
            .and_then(|d| state_values(d, &fsm.states).into_iter().next());
        fsm.initial = reset.or(default).map(|(state, _)| state);
    }
    machines.retain(|fsm| !fsm.transitions.is_empty());
    machines
}
