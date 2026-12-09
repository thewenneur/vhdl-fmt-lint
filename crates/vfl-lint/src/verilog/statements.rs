//! Statements that are legal but wrong or not synthesizable: `case` items
//! written twice or with `x`, `casex`, comparisons with `x`, `defparam`,
//! delays, initial values and loops in a module with ports, loops that
//! never end, and stray `;`.

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_sema::resets::is_reset_name;
use vfl_sema::{Edit, Fix, codes, extra_codes};
use vfl_syntax::green_walk::descendants_where;
use vfl_verilog_syntax::summary::Direction;
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, TextRange};

use super::procedures::{self, Model, Procedure};
use super::scope::{self, Kind, has_token, ident, tokens};
use super::{Unit, width};
use crate::Finding;

const CASEX: &str = "verilog/casex";
const DEFPARAM: &str = "verilog/defparam";
const EMPTY_STATEMENT: &str = "verilog/empty-statement";

/// A unit and whether it is a module with ports: taken to be RTL, as a
/// testbench has none.
struct Rtl<'u, 'a> {
    unit: &'u Unit<'a>,
    ports: bool,
}

impl Rtl<'_, '_> {
    /// Whether the code at `range` is synthesized.
    fn synthesized(&self, range: TextRange) -> bool {
        self.ports && !self.unit.translated_off(range)
    }
}

pub fn check(
    unit: &Unit,
    procedures: &[Procedure],
    enabled: &impl Fn(&str) -> bool,
    out: &mut Vec<Finding>,
) {
    let duplicates = enabled(codes::DUPLICATE_CHOICE);
    let dont_care = enabled(codes::DONT_CARE_COMPARE);
    let casex = enabled(CASEX);
    let defparam = enabled(DEFPARAM);
    let delays = enabled(codes::SYNTHESIS_DELAY);
    let initial = enabled(codes::SYNTHESIS_INITIAL_VALUE);
    let loops = enabled(codes::SYNTHESIS_LOOP);
    let endless = enabled(extra_codes::INFINITE_LOOP);
    let empty = enabled(EMPTY_STATEMENT);
    let mismatch = enabled(codes::INIT_RESET_MISMATCH);
    let rtl = Rtl {
        unit,
        ports: unit.has_ports(),
    };
    let wanted = |kind: K| match kind {
        K::CASE_STMT => duplicates || dont_care || casex,
        K::BINARY_EXPR => dont_care,
        K::DEFPARAM_DECL => defparam,
        K::DELAY => delays && rtl.ports,
        K::NULL_STMT => empty,
        K::FOREVER_STMT => endless,
        K::WHILE_STMT => endless || (loops && rtl.ports),
        K::FOR_STMT | K::DO_WHILE_STMT | K::REPEAT_STMT => loops && rtl.ports,
        _ => false,
    };
    for node in descendants_where(&unit.node, wanted) {
        match node.kind() {
            K::CASE_STMT => case_items(unit, &node, duplicates, dont_care, casex, out),
            K::BINARY_EXPR => compared_with_x(unit, &node, out),
            K::DEFPARAM_DECL => out.push(Finding::new(
                DEFPARAM,
                tokens(&node)
                    .next()
                    .map_or(node.text_range(), |t| t.text_range()),
                "`defparam` sets a parameter from outside the instance, where a reader of the \
                 instance does not see it: give the value in the instance (`#(.NAME(value))`)",
            )),
            K::DELAY => delay(&rtl, &node, out),
            K::NULL_STMT => empty_statement(unit, &node, out),
            _ => {
                if endless {
                    endless_loop(&node, out);
                }
                if loops {
                    loop_bounds(&rtl, &node, out);
                }
            }
        }
    }
    for procedure in procedures {
        if endless
            && procedure.keyword.kind() == K::ALWAYS_KW
            && procedure.event.is_none()
            && !waits(&procedure.node)
        {
            out.push(Finding::new(
                extra_codes::INFINITE_LOOP,
                procedure.keyword.text_range(),
                "this `always` block has no delay, event control or `wait`: it runs again and \
                 again at one time, and the simulation never advances",
            ));
        }
        let Some(body) = &procedure.body else {
            continue;
        };
        if initial
            && procedure.keyword.kind() == K::INITIAL_KW
            && rtl.synthesized(body.text_range())
        {
            initial_block(unit, body, out);
        }
        if mismatch && procedure.model == Model::Clocked && rtl.ports {
            init_reset(unit, procedure, body, out);
        }
    }
    if initial && rtl.ports {
        initial_values(&rtl, out);
    }
}

/// The value of a literal `case` item, or its digits when some are `x`,
/// `z` or `?`; a name as written.
fn item_key(label: &SyntaxNode) -> Option<String> {
    match label.kind() {
        K::LITERAL => Some(match width::literal_value(label) {
            Some(value) => value.to_string(),
            None => label
                .text()
                .to_string()
                .to_ascii_lowercase()
                .replace('_', ""),
        }),
        K::NAME_REF => Some(label.text().to_string().split_whitespace().collect()),
        K::PAREN_EXPR => item_key(&label.first_child()?),
        _ => None,
    }
}

/// The digits of a based literal that are `x`, `z` or `?`: which of
/// `x` and of `z` or `?` it has.
fn unknown_digits(literal: &SyntaxNode) -> (bool, bool) {
    let Some(token) = tokens(literal)
        .next()
        .filter(|t| t.kind() == K::BASED_NUMBER)
    else {
        return (false, false);
    };
    let digits = token.text().split_once('\'').map_or("", |(_, rest)| rest);
    let digits = digits.trim_start_matches(['s', 'S']).get(1..).unwrap_or("");
    (
        digits.contains(['x', 'X']),
        digits.contains(['z', 'Z', '?']),
    )
}

/// The items of a `case`: one written twice, `casex`, and `x` or `z` in
/// an item that takes them as values.
fn case_items(
    unit: &Unit,
    case: &SyntaxNode,
    duplicates: bool,
    dont_care: bool,
    casex: bool,
    out: &mut Vec<Finding>,
) {
    let Some(keyword) =
        tokens(case).find(|t| matches!(t.kind(), K::CASE_KW | K::CASEZ_KW | K::CASEX_KW))
    else {
        return;
    };
    if casex && keyword.kind() == K::CASEX_KW {
        out.push(Finding::new(
            CASEX,
            keyword.text_range(),
            "`casex` takes an `x` or `z` in the selector as matching anything, so an unknown \
             selects an item in simulation: use `casez` with `?`, or `case ... inside`",
        ));
    }
    // `case ... inside` and `case ... matches` read their items otherwise.
    if has_token(case, K::INSIDE_KW) || has_token(case, K::MATCHES_KW) {
        return;
    }
    let mut seen: FxHashMap<String, TextRange> = FxHashMap::default();
    let items = case.children().filter(|n| n.kind() == K::CASE_ITEM);
    for label in items.flat_map(|item| procedures::case_item(&item).0) {
        let text = label.text().to_string();
        if duplicates && let Some(key) = item_key(&label) {
            match seen.get(&key) {
                Some(first) => out.push(Finding::new(
                    codes::DUPLICATE_CHOICE,
                    label.text_range(),
                    format!(
                        "`{text}` is already an item of this `{}`, at line {}: the first one is \
                         taken and this one never is",
                        keyword.text(),
                        unit.ctx.line(first.start())
                    ),
                )),
                None => {
                    seen.insert(key, label.text_range());
                }
            }
        }
        if !dont_care || label.kind() != K::LITERAL {
            continue;
        }
        let message = match (keyword.kind(), unknown_digits(&label)) {
            (K::CASE_KW, (x, z)) if x || z => format!(
                "`{text}` in an item of a `case` matches only a selector that is `x` or `z` \
                 there: use `casez` with `?`, or `case ... inside`"
            ),
            (K::CASEZ_KW, (true, _)) => format!(
                "`x` in `{text}` is not a wildcard in a `casez`, which takes it as a value: \
                 write `?`"
            ),
            _ => continue,
        };
        out.push(Finding::new(
            codes::DONT_CARE_COMPARE,
            label.text_range(),
            message,
        ));
    }
}

/// `==` or `!=` with a literal that has `x` or `z` digits.
fn compared_with_x(unit: &Unit, node: &SyntaxNode, out: &mut Vec<Finding>) {
    let Some(operator) = tokens(node)
        .next()
        .filter(|t| matches!(t.kind(), K::EQ2 | K::NEQ))
    else {
        return;
    };
    let unknown = |n: &SyntaxNode| {
        let (x, z) = unknown_digits(n);
        n.kind() == K::LITERAL && (x || z)
    };
    let Some(literal) = node.children().find(unknown) else {
        return;
    };
    let wildcard = format!("{}?", operator.text());
    let mut finding = Finding::new(
        codes::DONT_CARE_COMPARE,
        node.text_range(),
        format!(
            "`{}` with `{}` gives `x`, which an `if` takes as false: a bit compared with `x` or \
             `z` is unknown; use `{wildcard}` to match any value there, or `{}=` to test for `x`",
            operator.text(),
            literal.text(),
            operator.text()
        ),
    );
    if unit.ctx.systemverilog {
        finding = finding.with_fix(Fix {
            title: format!("Use `{wildcard}`"),
            edits: vec![Edit {
                range: operator.text_range(),
                text: wildcard,
            }],
            safe: false,
        });
    }
    out.push(finding);
}

/// A delay in an `always` block, a continuous assignment or a net of a
/// module with ports.
fn delay(rtl: &Rtl, node: &SyntaxNode, out: &mut Vec<Finding>) {
    let mut owners = node.ancestors().filter(|a| {
        matches!(
            a.kind(),
            K::PROCEDURE | K::TASK_DECL | K::FUNCTION_DECL | K::CONTINUOUS_ASSIGN | K::NET_DECL
        )
    });
    let what = match owners.next() {
        Some(owner) if owner.kind() == K::PROCEDURE => match tokens(&owner).next() {
            Some(keyword) if keyword.kind() != K::INITIAL_KW && keyword.kind() != K::FINAL_KW => {
                format!("an `{}` block", keyword.text())
            }
            _ => return,
        },
        Some(owner) if owner.kind() == K::CONTINUOUS_ASSIGN => "a continuous assignment".into(),
        Some(owner) if owner.kind() == K::NET_DECL => "the declaration of a net".into(),
        _ => return,
    };
    if rtl.synthesized(node.text_range()) {
        out.push(Finding::new(
            codes::SYNTHESIS_DELAY,
            super::trimmed_range(node),
            format!(
                "a delay in {what} of a module with ports: synthesis ignores it, so the hardware \
                 and the simulation differ"
            ),
        ));
    }
}

/// Whether something under `node` waits or leaves: a delay, an event
/// control, `wait`, `break`, `return`, `disable`, or a call that may.
fn waits(node: &SyntaxNode) -> bool {
    node.descendants().any(|n| match n.kind() {
        K::DELAY
        | K::EVENT_CONTROL
        | K::WAIT_STMT
        | K::BREAK_STMT
        | K::RETURN_STMT
        | K::DISABLE_STMT
        | K::FORK_STMT
        | K::OPAQUE_STMT
        | K::MACRO_ITEM
        | K::MACRO_EXPR => true,
        // A task may wait; `$finish` ends the simulation.
        K::CALL_EXPR | K::EXPR_STMT => n.first_child().is_some_and(|callee| {
            let name = callee.text().to_string();
            callee.kind() == K::NAME_REF
                && (!name.starts_with('$')
                    || ["$finish", "$stop", "$fatal"].contains(&name.as_str()))
        }),
        _ => false,
    })
}

/// `forever` or `while (1)` with nothing that waits or leaves.
fn endless_loop(node: &SyntaxNode, out: &mut Vec<Finding>) {
    let forever = node.kind() == K::FOREVER_STMT;
    let always = || {
        let condition = node
            .children()
            .find(|n| !procedures::is_statement(n.kind()));
        condition.is_some_and(|c| {
            c.kind() == K::LITERAL && width::literal_value(&c).is_some_and(|v| v != 0)
        })
    };
    if !(forever || node.kind() == K::WHILE_STMT && always()) || waits(node) {
        return;
    }
    let Some(keyword) = tokens(node).find(|t| t.kind().is_keyword()) else {
        return;
    };
    out.push(Finding::new(
        extra_codes::INFINITE_LOOP,
        keyword.text_range(),
        format!(
            "this `{}` loop has no delay, event control, `wait`, `break`, `return` or `disable`: \
             it never ends, and the simulation never advances",
            if forever { "forever" } else { "while" }
        ),
    ));
}

/// A loop of an `always` block of a module with ports whose bounds or
/// condition read a signal.
fn loop_bounds(rtl: &Rtl, node: &SyntaxNode, out: &mut Vec<Finding>) {
    let unit = rtl.unit;
    let always = node
        .ancestors()
        .find(|a| matches!(a.kind(), K::PROCEDURE | K::TASK_DECL | K::FUNCTION_DECL))
        .is_some_and(|p| {
            p.kind() == K::PROCEDURE
                && tokens(&p).next().is_some_and(|t| {
                    matches!(
                        t.kind(),
                        K::ALWAYS_KW | K::ALWAYS_COMB_KW | K::ALWAYS_FF_KW | K::ALWAYS_LATCH_KW
                    )
                })
        });
    let Some(body) = node
        .children()
        .filter(|n| procedures::is_statement(n.kind()))
        .last()
    else {
        return;
    };
    if !always || node.kind() == K::FOREVER_STMT {
        return;
    }
    // `do ... while (c)` has its condition after its statement.
    let header = if node.kind() == K::DO_WHILE_STMT {
        TextRange::new(body.text_range().end(), node.text_range().end())
    } else {
        TextRange::new(node.text_range().start(), body.text_range().start())
    };
    // What the loop itself writes is its index.
    let written: FxHashSet<&str> = (unit.uses.iter())
        .filter(|u| node.text_range().contains_range(u.range) && u.access.writes())
        .map(|u| u.name.as_str())
        .collect();
    let signal = super::reads_in(&unit.uses, header).find(|u| {
        let decls = unit.scope.visible(&u.name, &u.node);
        !written.contains(u.name.as_str())
            && !decls.is_empty()
            && decls.iter().all(|d| d.is_signal() && d.is_static())
    });
    let (Some(signal), Some(keyword)) = (signal, tokens(node).find(|t| t.kind().is_keyword()))
    else {
        return;
    };
    if rtl.synthesized(node.text_range()) {
        out.push(Finding::new(
            codes::SYNTHESIS_LOOP,
            keyword.text_range(),
            format!(
                "the number of times this `{}` loop runs depends on the signal `{}`: synthesis \
                 unrolls loops, and needs it known when the design is elaborated",
                keyword.text(),
                signal.name
            ),
        ));
    }
}

/// A `;` on its own among the statements of a block.
fn empty_statement(unit: &Unit, node: &SyntaxNode, out: &mut Vec<Finding>) {
    if !node.parent().is_some_and(|p| p.kind() == K::BLOCK_STMT) {
        return;
    }
    // `` `CHECK(a); ``: the macro may be a whole statement, or nothing.
    let before = std::iter::successors(node.first_token().and_then(|t| t.prev_token()), |t| {
        t.prev_token()
    })
    .find(|t| !t.kind().is_trivia());
    let made = |range: TextRange| {
        (unit.ctx.parse.expanded()).is_some_and(|e| {
            !e.written(range)
                || (unit.ctx.parse.syntax().text())
                    .slice(e.range(range))
                    .contains_char('`')
        })
    };
    if before.is_none_or(|t| {
        let between = TextRange::new(t.text_range().start(), node.text_range().end());
        made(between) || t.parent().is_some_and(|p| scope::is_macro(p.kind()))
    }) {
        return;
    }
    out.push(
        Finding::new(
            EMPTY_STATEMENT,
            node.text_range(),
            "a `;` on its own is an empty statement",
        )
        .with_fix(Fix {
            title: "Remove the `;`".into(),
            edits: vec![Edit {
                range: node.text_range(),
                text: String::new(),
            }],
            safe: true,
        }),
    );
}

/// The variables an `initial` block of a module with ports assigns.
fn initial_block(unit: &Unit, body: &SyntaxNode, out: &mut Vec<Finding>) {
    let mut reported = FxHashSet::default();
    for assign in unit.sites_in(body.text_range()) {
        for (target, _) in procedures::assignment_targets(assign) {
            let Some(name) = scope::ref_name(&target).map(|t| ident(&t)) else {
                continue;
            };
            let decls = unit.scope.visible(&name, &target);
            let signal = !decls.is_empty() && decls.iter().all(|d| d.is_signal() && d.is_static());
            if signal && reported.insert(name.clone()) {
                out.push(Finding::new(
                    codes::SYNTHESIS_INITIAL_VALUE,
                    target.text_range(),
                    format!(
                        "`{name}` gets its first value in an `initial` block: an ASIC flow and \
                         some FPGA families ignore it, so a design that needs the value needs a \
                         reset"
                    ),
                ));
            }
        }
    }
}

/// The value a declaration gives its variable.
fn initializer(decl: &scope::Decl) -> Option<SyntaxNode> {
    decl.init
        .then(|| {
            (decl.node.children())
                .filter(|n| !matches!(n.kind(), K::NAME | K::DIMENSION | K::DATA_TYPE))
                .last()
        })
        .flatten()
}

/// The variables of a module with ports declared with a value.
fn initial_values(rtl: &Rtl, out: &mut Vec<Finding>) {
    for decl in &rtl.unit.scope.decls {
        let variable = decl.kind == Kind::Var
            || (decl.kind == Kind::Port(Some(Direction::Output)) && decl.is_variable());
        let constant = (decl.node.parent()).is_some_and(|d| has_token(&d, K::CONST_KW));
        // A real, a string or an event is not a register.
        let register = (decl.data_type.as_ref()).is_none_or(|t| {
            !tokens(t).any(|k| {
                matches!(
                    k.kind(),
                    K::REAL_KW | K::REALTIME_KW | K::SHORTREAL_KW | K::STRING_KW | K::EVENT_KW
                )
            })
        });
        if !variable
            || constant
            || !register
            || !decl.is_static()
            || initializer(decl).is_none()
            || !rtl.synthesized(decl.range)
        {
            continue;
        }
        out.push(Finding::new(
            codes::SYNTHESIS_INITIAL_VALUE,
            decl.range,
            format!(
                "`{}` is declared with an initial value: an ASIC flow and some FPGA families \
                 ignore it, so a design that needs the value needs a reset",
                decl.name
            ),
        ));
    }
}

/// What a reset or initial value is, to compare two of them: a number,
/// or the name of a member of an enumeration.
fn value_key(unit: &Unit, expr: &SyntaxNode) -> Option<Result<i64, String>> {
    if expr.kind() == K::LITERAL && expr.text() == "'0" {
        return Some(Ok(0));
    }
    if let Some(value) = width::constant(unit, expr, 0).and_then(|v| v.as_constant()) {
        return Some(Ok(value));
    }
    let name = (expr.kind() == K::NAME_REF && scope::is_simple_ref(expr))
        .then(|| scope::ref_name(expr))
        .flatten()
        .map(|t| ident(&t))?;
    let member = unit.decl(&name)?.kind == Kind::EnumMember;
    member.then_some(Err(name))
}

/// A register declared with one value and reset to another.
fn init_reset(unit: &Unit, procedure: &Procedure, body: &SyntaxNode, out: &mut Vec<Finding>) {
    let statements = procedures::statements(body);
    let [statement] = statements.as_slice() else {
        return;
    };
    if statement.kind() != K::IF_STMT {
        return;
    }
    let Some((condition, Some(then), _)) = procedures::if_parts(statement) else {
        return;
    };
    let Some((reset, ..)) = procedures::signal_test(&condition) else {
        return;
    };
    // An asynchronous reset is in the event list; a synchronous one sets
    // constants, as a branch doing other work is an enable.
    let listed = procedure.events.iter().any(|(name, ..)| *name == reset);
    let synchronous =
        || !listed && is_reset_name(&reset) && procedures::sets_constants(unit, &then);
    if !(listed && procedure.events.len() > 1 || synchronous()) {
        return;
    }
    for assign in unit.sites_in(then.text_range()) {
        if !matches!(assign.kind(), K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN) {
            continue;
        }
        let mut parts = assign.children();
        let (Some(target), Some(value)) = (parts.next(), parts.next()) else {
            continue;
        };
        let Some(name) = (target.kind() == K::NAME_REF)
            .then(|| scope::ref_name(&target))
            .flatten()
            .map(|t| ident(&t))
        else {
            continue;
        };
        let decls = unit.scope.visible(&name, &target);
        let Some((decl, first)) = decls
            .iter()
            .filter(|d| d.is_static())
            .find_map(|d| Some((d, initializer(d)?)))
        else {
            continue;
        };
        let (Some(starts), Some(resets)) = (value_key(unit, &first), value_key(unit, &value))
        else {
            continue;
        };
        if starts != resets {
            out.push(Finding::new(
                codes::INIT_RESET_MISMATCH,
                value.text_range(),
                format!(
                    "`{name}` is reset to `{}` but declared with the initial value `{}` (line \
                     {}): after configuration it holds a value the reset never gives it",
                    value.text(),
                    first.text(),
                    unit.ctx.line(decl.range.start())
                ),
            ));
        }
    }
}
