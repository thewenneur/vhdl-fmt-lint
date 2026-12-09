//! The logic of a Verilog module as expression trees: its continuous
//! assignments, and the value each `always` block gives to what it
//! assigns.
//!
//! A variable given a value with `=` holds that value where it is read
//! further down the block; one given a value with `<=` is read as it was.
//! A clocked block is evaluated from its clock edge on: the branch of an
//! asynchronous reset is left out.

use std::collections::HashSet;

use vfl_syntax::identifier_key;
use vfl_verilog_syntax::summary::collapsed;
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode};

use super::{Cone, Env, Expr, MAX_NODES, Scope, Slot, associative, merge_case, merge_if, simplify};
use crate::verilog::body::{case_item, case_selector, clocking, if_parts, locals, procedure_body};
use crate::verilog::{child, items, name_of, simple_ref, tokens};

/// The cones of a module: its continuous assignments and its `always`
/// blocks, in source order.
pub(crate) fn cones(module: &SyntaxNode) -> Vec<Cone> {
    let mut out = Vec::new();
    items(module, &mut |item| match item.kind() {
        K::CONTINUOUS_ASSIGN => {
            for assign in item.children().filter(|n| n.kind() == K::ASSIGN_EXPR) {
                let mut env = Env::default();
                assignment(&assign, &mut env);
                out.extend(env.slots.into_iter().map(|slot| cone(slot, None)));
            }
        }
        // `wire full = count == DEPTH;`
        K::NET_DECL => {
            let env = Env::default();
            for d in item.children().filter(|n| n.kind() == K::DECLARATOR) {
                let value = tokens(&d).find(|t| t.kind() == K::EQ).and_then(|eq| {
                    d.children()
                        .find(|n| n.text_range().start() >= eq.text_range().end())
                });
                if let (Some(name), Some(value)) = (name_of(&d), value) {
                    let slot = (identifier_key(&name), name, expr(&value, &env));
                    out.push(cone(slot, None));
                }
            }
        }
        K::PROCEDURE => process(item, &mut out),
        _ => {}
    });
    out
}

fn cone((_, target, value): Slot, clock: Option<&(String, bool)>) -> Cone {
    Cone {
        target,
        expr: simplify(value),
        clock: clock.map(|c| c.0.clone()),
        falling: clock.is_some_and(|c| c.1),
    }
}

fn process(node: &SyntaxNode, out: &mut Vec<Cone>) {
    let keyword = tokens(node).next().map(|t| t.kind());
    if !matches!(
        keyword,
        Some(K::ALWAYS_KW | K::ALWAYS_COMB_KW | K::ALWAYS_FF_KW | K::ALWAYS_LATCH_KW)
    ) {
        return;
    }
    let clocking = clocking(node);
    let body = match &clocking {
        Some(c) => c.body.clone(),
        None => procedure_body(node),
    };
    let Some(body) = body else { return };
    let locals: HashSet<String> = locals(node).iter().map(|l| identifier_key(l)).collect();
    // What `=` assigns is read as assigned.
    let mut variables: Vec<String> = locals.iter().cloned().collect();
    for assign in node
        .descendants()
        .filter(|n| matches!(n.kind(), K::BLOCKING_ASSIGN | K::COMPOUND_ASSIGN))
    {
        if let Some((name, _)) = assign.first_child().and_then(|t| target(&t)) {
            variables.push(identifier_key(&name));
        }
    }
    let mut env = Env {
        slots: Vec::new(),
        scope: Scope {
            parent: None,
            variables: &variables,
        },
    };
    statement(&body, &mut env);
    let clock = clocking.map(|c| (c.clock, c.falling));
    for slot in env.slots {
        if !locals.contains(&slot.0) {
            out.push(cone(slot, clock.as_ref()));
        }
    }
}

/// The variable a target names, and the part of it that is written
/// (`[3]`, `.valid`) when it is not written whole.
fn target(node: &SyntaxNode) -> Option<(String, Option<String>)> {
    if let Some(name) = simple_ref(node) {
        return Some((name, None));
    }
    let mut base = node.clone();
    while matches!(base.kind(), K::INDEX_EXPR | K::FIELD_EXPR | K::PAREN_EXPR) {
        base = base.first_child()?;
    }
    let name = simple_ref(&base)?;
    let part = collapsed(node).get(name.len()..)?.trim().to_owned();
    Some((name, Some(part)))
}

fn set(target_node: &SyntaxNode, value: Expr, env: &mut Env) {
    // `{carry, sum} = a + b`: each takes its part of the value.
    if target_node.kind() == K::CONCAT_EXPR {
        let whole = collapsed(target_node);
        for part in target_node.children() {
            set(&part, Expr::Op(whole.clone(), vec![value.clone()]), env);
        }
        return;
    }
    let Some((name, part)) = target(target_node) else {
        return;
    };
    let key = identifier_key(&name);
    let value = match part {
        Some(part) => Expr::Op(format!("{part} :="), vec![env.current(&key, &name), value]),
        None => value,
    };
    env.set(key, name, value);
}

/// `a = b`, `a <= b`, `a += b`.
fn assignment(assign: &SyntaxNode, env: &mut Env) {
    let mut operands = assign.children();
    let (Some(target_node), Some(value)) = (operands.next(), operands.last()) else {
        return;
    };
    let mut value = expr(&value, env);
    if assign.kind() == K::COMPOUND_ASSIGN
        && let Some(operator) = tokens(assign).next()
    {
        let operator = operator.text().trim_end_matches('=').to_owned();
        value = Expr::Op(operator, vec![expr(&target_node, env), value]);
    }
    set(&target_node, value, env);
}

fn statement(stmt: &SyntaxNode, env: &mut Env) {
    match stmt.kind() {
        K::BLOCK_STMT => {
            for child in stmt.children() {
                statement(&child, env);
            }
        }
        K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN | K::COMPOUND_ASSIGN => assignment(stmt, env),
        K::IF_STMT => {
            let Some((condition, then, otherwise)) = if_parts(stmt) else {
                return;
            };
            let mut branches = Vec::new();
            for (condition, body) in [(Some(condition), then), (None, otherwise)] {
                let Some(body) = body else { continue };
                let mut e = env.child();
                statement(&body, &mut e);
                branches.push((condition.map(|c| expr(&c, env)), e.slots));
            }
            merge_if(branches, env);
        }
        K::CASE_STMT => {
            let Some(select) = case_selector(stmt).map(|s| expr(&s, env)) else {
                return;
            };
            let mut branches: Vec<(String, Vec<Slot>)> = Vec::new();
            for item in stmt.children().filter(|n| n.kind() == K::CASE_ITEM) {
                let (labels, body) = case_item(&item);
                let labels: Vec<String> = labels.iter().map(collapsed).collect();
                let mut e = env.child();
                if let Some(body) = body {
                    statement(&body, &mut e);
                }
                branches.push((
                    if labels.is_empty() {
                        "default".to_owned()
                    } else {
                        labels.join(", ")
                    },
                    e.slots,
                ));
            }
            // shortcut: without a `default`, a value no item matches keeps
            // what the variable held; add that input if diagrams need it.
            merge_case(&select, &branches, env);
        }
        // shortcut: a loop body is evaluated once, with the loop variable
        // as a name; unroll it if diagrams need the bits.
        K::FOR_STMT | K::FOREACH_STMT | K::WHILE_STMT | K::REPEAT_STMT | K::DO_WHILE_STMT => {
            // The body is the last part, but for `do ... while (c)`.
            let body = match stmt.kind() {
                K::DO_WHILE_STMT => stmt.first_child(),
                _ => stmt.last_child(),
            };
            if let Some(body) = body {
                statement(&body, env);
            }
        }
        K::LOCAL_DECL => {
            for d in stmt.children().filter(|n| n.kind() == K::DECLARATOR) {
                let value = tokens(&d).find(|t| t.kind() == K::EQ).and_then(|eq| {
                    d.children()
                        .find(|n| n.text_range().start() >= eq.text_range().end())
                });
                if let (Some(name), Some(value)) = (name_of(&d), value) {
                    let value = expr(&value, env);
                    env.set(identifier_key(&name), name, value);
                }
            }
        }
        _ => {}
    }
}

/// The operator of an expression, as the gate it is drawn as when it is
/// one.
fn operator(node: &SyntaxNode, unary: bool) -> String {
    let Some(token) = tokens(node).next() else {
        return String::new();
    };
    match token.kind() {
        K::AMP | K::AMP2 => "and",
        K::PIPE | K::PIPE2 => "or",
        K::CARET => "xor",
        K::TILDE | K::BANG if unary => "not",
        _ => match token.text() {
            "~&" => "nand",
            "~|" => "nor",
            "~^" | "^~" => "xnor",
            text => return text.to_owned(),
        },
    }
    .to_owned()
}

fn expr(node: &SyntaxNode, env: &Env) -> Expr {
    let operands = || node.children().map(|c| expr(&c, env)).collect::<Vec<_>>();
    match node.kind() {
        K::BINARY_EXPR => {
            let op = operator(node, false);
            let mut args = Vec::new();
            for operand in operands() {
                match operand {
                    Expr::Op(inner, more) if inner == op && associative(&op) => args.extend(more),
                    e => args.push(e),
                }
            }
            Expr::Op(op, args)
        }
        K::UNARY_EXPR | K::POSTFIX_EXPR => Expr::Op(operator(node, true), operands()),
        K::PAREN_EXPR | K::CAST_EXPR => node
            .children()
            .last()
            .map_or_else(|| Expr::Value(collapsed(node)), |c| expr(&c, env)),
        K::NAME_REF => {
            let text = collapsed(node);
            let key = identifier_key(&text);
            match env.get(&key) {
                // A variable built on itself (`v = v + v`) would double each
                // time: past the size of a drawable tree it stays a name.
                Some(value) if env.is_variable(&key) && value.size() <= MAX_NODES => value.clone(),
                _ => Expr::Name(text),
            }
        }
        K::FIELD_EXPR => Expr::Name(collapsed(node)),
        K::INDEX_EXPR | K::CALL_EXPR => {
            let Some(callee) = node.first_child() else {
                return Expr::Value(collapsed(node));
            };
            let args = match child(node, K::ARG_LIST) {
                Some(list) => list.children().map(|a| expr(&a, env)).collect(),
                None => node.children().skip(1).map(|a| expr(&a, env)).collect(),
            };
            Expr::Call(collapsed(&callee), args, collapsed(node))
        }
        K::CONDITIONAL_EXPR => {
            let mut parts = operands().into_iter();
            match (parts.next(), parts.next(), parts.next()) {
                (Some(select), Some(then), Some(otherwise)) => Expr::Mux(
                    Box::new(select),
                    vec![("1".into(), then), ("0".into(), otherwise)],
                ),
                _ => Expr::Value(collapsed(node)),
            }
        }
        K::CONCAT_EXPR => Expr::Op("{ }".into(), operands()),
        K::REPLICATION_EXPR => Expr::Op("{n{ }}".into(), operands()),
        _ => Expr::Value(collapsed(node)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vfl_verilog_syntax::{Standard, parse};

    fn cones_of(body: &str) -> Vec<Cone> {
        let text = format!("module m;\n{body}\nendmodule\n");
        let parse = parse(&text, Standard::Sv2017);
        assert!(parse.errors().is_empty(), "{:?}", parse.errors());
        cones(&parse.syntax().first_child().unwrap())
    }

    fn name(s: &str) -> Expr {
        Expr::Name(s.into())
    }

    fn op(o: &str, args: Vec<Expr>) -> Expr {
        Expr::Op(o.into(), args)
    }

    fn mux2(s: Expr, a: Expr, b: Expr) -> Expr {
        Expr::Mux(Box::new(s), vec![("1".into(), a), ("0".into(), b)])
    }

    #[test]
    fn continuous_assignments_become_trees() {
        let c = cones_of(
            "assign y = (a & b & c) | ~d;\n\
             assign z = t ? a : b[3];\n\
             wire full = count == DEPTH;\n\
             assign r[0] = a ^ b;",
        );
        assert_eq!(c[0].target, "y");
        assert_eq!(
            c[0].expr,
            op(
                "or",
                vec![
                    op("and", vec![name("a"), name("b"), name("c")]),
                    op("not", vec![name("d")])
                ]
            )
        );
        assert_eq!(
            c[1].expr,
            mux2(
                name("t"),
                name("a"),
                Expr::Call("b".into(), vec![Expr::Value("3".into())], "b[3]".into())
            )
        );
        assert_eq!(c[2].target, "full");
        assert_eq!(c[2].expr, op("==", vec![name("count"), name("DEPTH")]));
        assert_eq!(c[3].target, "r");
        assert_eq!(
            c[3].expr,
            op(
                "[0] :=",
                vec![name("r"), op("xor", vec![name("a"), name("b")])]
            )
        );
    }

    #[test]
    fn always_blocks_give_multiplexers_and_registers() {
        let c = cones_of(
            "always_comb begin\n\
               y = a;\n\
               if (s) y = b;\n\
               case (k)\n\
                 2'd0, 2'd1: z = y;\n\
                 default: z = c;\n\
               endcase\n\
             end\n\
             always_ff @(posedge clk or negedge rst_n)\n\
               if (!rst_n) q <= '0;\n\
               else if (en) q <= q + d;",
        );
        assert_eq!(c[0].target, "y");
        assert_eq!(c[0].expr, mux2(name("s"), name("b"), name("a")));
        assert!(c[0].clock.is_none());
        // `z` reads `y` as the block left it.
        assert_eq!(
            c[1].expr,
            Expr::Mux(
                Box::new(name("k")),
                vec![
                    ("2'd0, 2'd1".into(), mux2(name("s"), name("b"), name("a"))),
                    ("default".into(), name("c"))
                ]
            )
        );
        // The reset branch is left out; `q` keeps its value without `en`.
        assert_eq!(c[2].target, "q");
        assert_eq!(c[2].clock.as_deref(), Some("clk"));
        assert!(!c[2].falling);
        assert_eq!(
            c[2].expr,
            mux2(name("en"), op("+", vec![name("q"), name("d")]), name("q"))
        );
    }
}
