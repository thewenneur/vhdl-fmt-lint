//! Widths of vectors and of the values assigned to them.
//!
//! A width is a linear expression of parameters (`W - 1 + 1` is `W`), so
//! that `logic [W-1:0] a` and `logic [W:0] b` are known to differ by one
//! bit whatever `W` is, while a width that depends on parameters in other
//! ways is unknown. An assignment is reported when the two sides' widths
//! differ by a constant: a value wider than its target is truncated, and
//! a narrower one is extended, which is reported only when no arithmetic
//! could make the extension intended (`sum = a + b` keeps the carry).
//! Comparisons of two widths, constant indexes outside a declared range,
//! sized literals too big for their size and comparisons an unsigned value
//! always passes or fails are found in the same walk.

use std::collections::BTreeMap;
use std::fmt;

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_sema::{ForeignModule, codes};
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode};

use super::scope::{self, Kind, Scope, ident, tokens};
use super::{Context, Unit};
use crate::Finding;

/// `constant + Σ factor × name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linear {
    constant: i64,
    terms: BTreeMap<String, i64>,
}

impl Linear {
    fn constant(value: i64) -> Linear {
        Linear {
            constant: value,
            terms: BTreeMap::new(),
        }
    }

    fn symbol(name: String) -> Linear {
        Linear {
            constant: 0,
            terms: BTreeMap::from([(name, 1)]),
        }
    }

    pub fn as_constant(&self) -> Option<i64> {
        self.terms.is_empty().then_some(self.constant)
    }

    fn add(&self, other: &Linear, sign: i64) -> Linear {
        let mut out = self.clone();
        out.constant = out
            .constant
            .saturating_add(other.constant.saturating_mul(sign));
        for (name, factor) in &other.terms {
            let entry = out.terms.entry(name.clone()).or_insert(0);
            *entry = entry.saturating_add(factor.saturating_mul(sign));
        }
        out.terms.retain(|_, f| *f != 0);
        out
    }

    pub fn scale(&self, by: i64) -> Linear {
        let mut out = self.clone();
        out.constant = out.constant.saturating_mul(by);
        for f in out.terms.values_mut() {
            *f = f.saturating_mul(by);
        }
        out.terms.retain(|_, f| *f != 0);
        out
    }
}

impl From<u32> for Linear {
    fn from(value: u32) -> Self {
        Linear::constant(value.into())
    }
}

impl fmt::Display for Linear {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (name, factor) in &self.terms {
            let sign = if *factor < 0 {
                "-"
            } else if first {
                ""
            } else {
                "+"
            };
            let magnitude = factor.unsigned_abs();
            if magnitude == 1 {
                write!(f, "{sign}{name}")?;
            } else {
                write!(f, "{sign}{magnitude}*{name}")?;
            }
            first = false;
        }
        if first {
            write!(f, "{}", self.constant)
        } else if self.constant > 0 {
            write!(f, "+{}", self.constant)
        } else if self.constant < 0 {
            write!(f, "{}", self.constant)
        } else {
            Ok(())
        }
    }
}

/// The value of an integer literal: `8`, `4'd3`, `'h1f`, `2'b10`.
pub fn literal_value(node: &SyntaxNode) -> Option<u64> {
    if node.kind() != K::LITERAL {
        return None;
    }
    let token = tokens(node).next()?;
    let text: String = token.text().chars().filter(|c| *c != '_').collect();
    match token.kind() {
        K::INT_NUMBER => text.parse().ok(),
        K::BASED_NUMBER => {
            let (_, rest) = text.split_once('\'')?;
            let rest = rest.trim_start_matches(['s', 'S']);
            let mut chars = rest.chars();
            let radix = match chars.next()?.to_ascii_lowercase() {
                'b' => 2,
                'o' => 8,
                'd' => 10,
                'h' => 16,
                _ => return None,
            };
            u64::from_str_radix(chars.as_str().trim(), radix).ok()
        }
        _ => None,
    }
}

/// The size of a sized literal: 4 for `4'b1010`.
pub fn literal_size(node: &SyntaxNode) -> Option<u64> {
    let token = tokens(node).next()?;
    if token.kind() != K::BASED_NUMBER {
        return None;
    }
    let (size, _) = token.text().split_once('\'')?;
    size.trim().replace('_', "").parse().ok()
}

/// The value of a constant expression, as a linear expression of the
/// unit's parameters. Local parameters are replaced by their values.
pub fn constant(unit: &Unit, expr: &SyntaxNode, depth: u32) -> Option<Linear> {
    if depth > 16 {
        return None;
    }
    match expr.kind() {
        K::LITERAL => literal_value(expr)
            .and_then(|v| i64::try_from(v).ok())
            .map(Linear::constant),
        K::PAREN_EXPR => constant(unit, &expr.first_child()?, depth + 1),
        K::NAME_REF => {
            let name = scope::ref_name(expr).filter(|_| scope::is_simple_ref(expr))?;
            let name = ident(&name);
            let decl = unit
                .scope
                .named(&name)
                .find(|d| matches!(d.kind, Kind::Param | Kind::LocalParam | Kind::Genvar))?;
            let value = || decl.node.children().filter(|n| n.kind() != K::NAME).last();
            match (decl.kind, &unit.given) {
                (Kind::LocalParam, given) => constant(unit, &value()?, depth + 1)
                    .or_else(|| given.is_none().then(|| Linear::symbol(name))),
                (Kind::Genvar, _) => None,
                (_, None) => Some(Linear::symbol(name)),
                // In an instance: the value it gives, or else the default.
                (_, Some(given)) => match given.get(&name) {
                    Some(value) => value.clone(),
                    None => constant(unit, &value()?, depth + 1),
                },
            }
        }
        K::UNARY_EXPR => {
            let operand = constant(unit, &expr.first_child()?, depth + 1)?;
            match tokens(expr).next()?.kind() {
                K::MINUS => Some(operand.scale(-1)),
                K::PLUS => Some(operand),
                _ => None,
            }
        }
        K::BINARY_EXPR => {
            let mut children = expr.children();
            let a = constant(unit, &children.next()?, depth + 1)?;
            let b = constant(unit, &children.next()?, depth + 1)?;
            match tokens(expr).next()?.kind() {
                K::PLUS => Some(a.add(&b, 1)),
                K::MINUS => Some(a.add(&b, -1)),
                K::STAR => match (a.as_constant(), b.as_constant()) {
                    (Some(x), _) => Some(b.scale(x)),
                    (_, Some(y)) => Some(a.scale(y)),
                    _ => None,
                },
                operator => {
                    let (x, y) = (a.as_constant()?, b.as_constant()?);
                    let value = match operator {
                        K::SLASH if y != 0 => x / y,
                        K::PERCENT if y != 0 => x % y,
                        K::SHL | K::ASHL if (0..63).contains(&y) => x.checked_shl(y as u32)?,
                        K::SHR | K::ASHR if (0..63).contains(&y) => x >> y,
                        K::STAR2 if (0..63).contains(&y) => x.checked_pow(y as u32)?,
                        _ => return None,
                    };
                    Some(Linear::constant(value))
                }
            }
        }
        K::CALL_EXPR => {
            let callee = expr.first_child()?;
            if callee.text() != "$clog2" {
                return None;
            }
            let argument = expr.children().nth(1)?.first_child()?;
            match constant(unit, &argument, depth + 1)?.as_constant() {
                Some(v) if v > 0 => {
                    Some(Linear::constant(64 - (v as u64 - 1).leading_zeros() as i64))
                }
                Some(_) => Some(Linear::constant(0)),
                // The argument is written in the instantiated module.
                None if unit.given.is_some() => None,
                None => {
                    let text: String = argument.text().to_string().split_whitespace().collect();
                    Some(Linear::symbol(format!("$clog2({text})")))
                }
            }
        }
        _ => None,
    }
}

/// The number of elements `[msb:lsb]` spans.
fn dimension(unit: &Unit, dimension: &SyntaxNode) -> Option<Linear> {
    let parts: Vec<SyntaxNode> = dimension.children().collect();
    match parts.as_slice() {
        [msb, lsb] if scope::has_token(dimension, K::COLON) => {
            let (msb, lsb) = (constant(unit, msb, 0)?, constant(unit, lsb, 0)?);
            let span = msb.add(&lsb, -1);
            match span.as_constant() {
                Some(d) => Some(Linear::constant(d.abs() + 1)),
                // `[W-1:0]` counts down, `[0:W-1]` up.
                None if lsb.as_constant() == Some(0) => Some(span.add(&Linear::constant(1), 1)),
                None if msb.as_constant() == Some(0) => {
                    Some(span.scale(-1).add(&Linear::constant(1), 1))
                }
                None => None,
            }
        }
        // `[N]`: N elements.
        [size] => constant(unit, size, 0),
        _ => None,
    }
}

/// The number of elements of `[msb:lsb]`, when it is a number.
pub fn elements(unit: &Unit, node: &SyntaxNode) -> Option<i64> {
    dimension(unit, node)?.as_constant()
}

/// The number of bits of a data type's packed part: `logic [7:0]` is 8,
/// `int` 32, a type the unit declares that of its definition.
fn type_width(unit: &Unit, data_type: Option<&SyntaxNode>, depth: u32) -> Option<Linear> {
    if depth > 8 {
        return None;
    }
    let Some(data_type) = data_type else {
        // A port or net with no type: one bit.
        return Some(Linear::constant(1));
    };
    let mut base = None;
    for t in tokens(data_type) {
        base = Some(match t.kind() {
            K::LOGIC_KW | K::REG_KW | K::BIT_KW => 1,
            K::BYTE_KW => 8,
            K::SHORTINT_KW => 16,
            K::INT_KW | K::INTEGER_KW => 32,
            K::LONGINT_KW | K::TIME_KW => 64,
            k if scope::is_net_keyword(k) => 1,
            K::SIGNED_KW | K::UNSIGNED_KW => continue,
            _ => return None,
        });
        if matches!(
            t.kind(),
            K::INT_KW | K::INTEGER_KW | K::BYTE_KW | K::SHORTINT_KW | K::LONGINT_KW | K::TIME_KW
        ) {
            // Integer types take no packed dimensions.
            break;
        }
    }
    let mut width = Linear::constant(base.unwrap_or(1) as i64);
    for child in data_type.children() {
        match child.kind() {
            K::DIMENSION => {
                let size = dimension(unit, &child)?;
                width = match (width.as_constant(), size.as_constant()) {
                    (Some(w), _) => size.scale(w),
                    (_, Some(s)) => width.scale(s),
                    _ => return None,
                };
            }
            K::NAME_REF if base.is_none() => {
                let name = scope::ref_name(&child).filter(|_| scope::is_simple_ref(&child))?;
                let typedef = unit
                    .scope
                    .named(&ident(&name))
                    .find(|d| d.kind == Kind::Type)?;
                let inner = type_width(unit, typedef.data_type.as_ref(), depth + 1)?;
                width = inner;
                base = Some(0);
            }
            K::ENUM_TYPE => {
                let inner = child.children().find(|n| n.kind() == K::DATA_TYPE);
                width = match inner {
                    Some(t) => type_width(unit, Some(&t), depth + 1)?,
                    None => Linear::constant(32),
                };
                base = Some(0);
            }
            K::STRUCT_TYPE => {
                if !scope::has_token(&child, K::PACKED_KW) {
                    return None;
                }
                let mut total = Linear::constant(0);
                for member in child.children().filter(|n| n.kind() == K::STRUCT_MEMBER) {
                    let member_type = member.children().find(|n| n.kind() == K::DATA_TYPE);
                    let one = type_width(unit, member_type.as_ref(), depth + 1)?;
                    let count = member
                        .children()
                        .filter(|n| n.kind() == K::DECLARATOR)
                        .count() as i64;
                    total = total.add(&one.scale(count), 1);
                }
                width = total;
                base = Some(0);
            }
            _ => return None,
        }
    }
    Some(width)
}

/// The width of a declared signal, if it is a packed value.
fn signal_width(unit: &Unit, name: &str, at: &SyntaxNode) -> Option<Linear> {
    // `output [7:0] q; reg [7:0] q;`: the declarations agree, or the one
    // with dimensions counts.
    let decls: Vec<&scope::Decl> = unit.scope.visible(name, at);
    if decls.iter().any(|d| !d.is_signal()) {
        return None;
    }
    if decls.is_empty() || decls.iter().any(|d| d.unpacked) {
        return None;
    }
    let mut widths = decls
        .iter()
        .map(|d| type_width(unit, d.data_type.as_ref(), 0));
    let first = widths.next()??;
    let mut best = first;
    for w in widths {
        let w = w?;
        if best.as_constant() == Some(1) {
            best = w;
        }
    }
    Some(best)
}

/// The signal `name` names at `at`.
fn signal_decl<'a>(unit: &'a Unit, name: &str, at: &SyntaxNode) -> Option<&'a scope::Decl> {
    unit.scope
        .visible(name, at)
        .into_iter()
        .find(|d| d.is_signal())
}

/// The width of a memory's elements.
fn element_width(unit: &Unit, name: &str, at: &SyntaxNode) -> Option<Linear> {
    let decl = signal_decl(unit, name, at)?;
    let unpacked = decl
        .node
        .children()
        .filter(|n| n.kind() == K::DIMENSION)
        .count();
    if unpacked != 1 {
        return None;
    }
    type_width(unit, decl.data_type.as_ref(), 0)
}

/// What an expression's width is made of.
#[derive(Default)]
struct Shape {
    /// It has arithmetic or a shift, whose result may be meant wider.
    arithmetic: bool,
}

/// The self-determined width of an expression.
fn width(unit: &Unit, expr: &SyntaxNode, shape: &mut Shape, depth: u32) -> Option<Linear> {
    if depth > 32 {
        return None;
    }
    match expr.kind() {
        K::LITERAL => literal_size(expr).map(|s| Linear::constant(s as i64)),
        K::PAREN_EXPR => width(unit, &expr.first_child()?, shape, depth + 1),
        K::NAME_REF => {
            let name = scope::ref_name(expr).filter(|_| scope::is_simple_ref(expr))?;
            signal_width(unit, &ident(&name), expr)
        }
        K::INDEX_EXPR => {
            let base = expr.first_child()?;
            let name = (base.kind() == K::NAME_REF && scope::is_simple_ref(&base))
                .then(|| scope::ref_name(&base))
                .flatten()
                .map(|t| ident(&t))?;
            let decl = signal_decl(unit, &name, expr)?;
            let parts: Vec<SyntaxNode> = expr.children().skip(1).collect();
            if decl.unpacked {
                // `mem[i]`: an element.
                return match parts.as_slice() {
                    [_] if !scope::has_token(expr, K::COLON) => element_width(unit, &name, expr),
                    _ => None,
                };
            }
            // An element of a vector of a named type is what the type is.
            let named = (decl.data_type.iter())
                .flat_map(|t| t.children())
                .any(|n| n.kind() != K::DIMENSION);
            let packed = decl.data_type.as_ref().map_or(0, |t| {
                t.children().filter(|n| n.kind() == K::DIMENSION).count()
            });
            if packed > 1 || named {
                return None;
            }
            let colon = tokens(expr)
                .map(|t| t.kind())
                .find(|k| matches!(k, K::COLON | K::PLUS_COLON | K::MINUS_COLON));
            match (colon, parts.as_slice()) {
                (None, [_]) => Some(Linear::constant(1)),
                (Some(K::COLON), [msb, lsb]) => {
                    let span = constant(unit, msb, 0)?.add(&constant(unit, lsb, 0)?, -1);
                    let span = span.as_constant()?;
                    Some(Linear::constant(span.abs() + 1))
                }
                (Some(K::PLUS_COLON | K::MINUS_COLON), [_, size]) => constant(unit, size, 0),
                _ => None,
            }
        }
        K::CONCAT_EXPR => {
            let mut total = Linear::constant(0);
            for part in expr.children() {
                total = total.add(&width(unit, &part, shape, depth + 1)?, 1);
            }
            Some(total)
        }
        K::REPLICATION_EXPR => {
            let mut children = expr.children();
            let count = constant(unit, &children.next()?, 0)?;
            let inner = width(unit, &children.next()?, shape, depth + 1)?;
            match (count.as_constant(), inner.as_constant()) {
                (Some(c), _) => Some(inner.scale(c)),
                (_, Some(i)) => Some(count.scale(i)),
                _ => None,
            }
        }
        K::UNARY_EXPR => {
            let operator = tokens(expr).next()?.kind();
            match operator {
                K::TILDE | K::PLUS | K::MINUS => {
                    if operator != K::TILDE {
                        shape.arithmetic = true;
                    }
                    width(unit, &expr.first_child()?, shape, depth + 1)
                }
                // Reductions and `!`.
                _ => Some(Linear::constant(1)),
            }
        }
        K::BINARY_EXPR => {
            let operator = tokens(expr).next()?.kind();
            let mut children = expr.children();
            let (a, b) = (children.next()?, children.next()?);
            match operator {
                K::EQ2
                | K::NEQ
                | K::EQ3
                | K::NEQ2
                | K::EQ2_Q
                | K::NEQ_Q
                | K::LT
                | K::GT
                | K::LTE
                | K::GTE
                | K::AMP2
                | K::PIPE2
                | K::ARROW
                | K::EQUIV => Some(Linear::constant(1)),
                K::SHL | K::SHR | K::ASHL | K::ASHR | K::STAR2 => {
                    shape.arithmetic = true;
                    width(unit, &a, shape, depth + 1)
                }
                _ => {
                    if !matches!(operator, K::AMP | K::PIPE | K::CARET | K::TILDE_CARET) {
                        shape.arithmetic = true;
                    }
                    let wa = width(unit, &a, shape, depth + 1)?;
                    let wb = width(unit, &b, shape, depth + 1)?;
                    larger(wa, wb)
                }
            }
        }
        K::CONDITIONAL_EXPR => {
            let mut children = expr.children().skip(1);
            let wa = width(unit, &children.next()?, shape, depth + 1)?;
            let wb = width(unit, &children.next()?, shape, depth + 1)?;
            larger(wa, wb)
        }
        K::CALL_EXPR => {
            let callee = expr.first_child()?.text().to_string();
            match callee.as_str() {
                "$signed" | "$unsigned" => {
                    // Sign extension is what `$signed` is for.
                    shape.arithmetic = true;
                    let argument = expr.children().nth(1)?.first_child()?;
                    width(unit, &argument, shape, depth + 1)
                }
                _ => None,
            }
        }
        K::CAST_EXPR => {
            // `8'(x)`: a size cast.
            let size = expr.first_child()?;
            if size.kind() == K::NAME_REF
                && unit
                    .scope
                    .named(&size.text().to_string())
                    .any(|d| d.kind == Kind::Type)
            {
                return None;
            }
            constant(unit, &size, 0)
        }
        _ => None,
    }
}

/// The wider of two widths, when that is known.
fn larger(a: Linear, b: Linear) -> Option<Linear> {
    if a == b {
        return Some(a);
    }
    let d = a.add(&b, -1).as_constant()?;
    Some(if d >= 0 { a } else { b })
}

/// The width of an expression, when it is a constant.
pub fn constant_width(unit: &Unit, expr: &SyntaxNode) -> Option<u32> {
    width(unit, expr, &mut Shape::default(), 0)?
        .as_constant()
        .and_then(|w| u32::try_from(w).ok())
}

/// The width of a connection's expression and whether it is made by
/// arithmetic.
pub fn value_width(unit: &Unit, expr: &SyntaxNode) -> Option<(Linear, bool)> {
    if has_macro(expr) {
        return None;
    }
    let mut shape = Shape::default();
    let w = width(unit, expr, &mut shape, 0)?;
    Some((w, shape.arithmetic))
}

/// The message for a target `what` of width `target` given a value of
/// width `value`, if they differ in a way worth reporting.
/// Arithmetic, shifts and `$signed` make a width that may be meant to
/// grow or be cut (a carry, modular arithmetic, sign extension), and a
/// single bit made wider is a flag extended with zeros on purpose.
pub fn mismatch(target: &Linear, value: &Linear, arithmetic: bool) -> Option<(String, String)> {
    let difference = target.add(value, -1).as_constant()?;
    if difference == 0 || arithmetic || (difference > 0 && value.as_constant() == Some(1)) {
        return None;
    }
    Some((target.to_string(), value.to_string()))
}

/// Whether an expression is made of literals only.
fn literals_only(expr: &SyntaxNode) -> bool {
    match expr.kind() {
        K::LITERAL => true,
        K::CONCAT_EXPR | K::REPLICATION_EXPR | K::PAREN_EXPR => {
            expr.children().all(|c| literals_only(&c))
        }
        _ => false,
    }
}

fn plural(width: &str) -> &'static str {
    if width == "1" { "bit" } else { "bits" }
}

pub fn check(unit: &Unit, enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    let assignments = enabled(codes::WIDTH_MISMATCH);
    let comparisons = enabled(codes::COMPARISON_WIDTH);
    let indexes = enabled(codes::INDEX_RANGE);
    let literals = enabled(codes::VALUE_RANGE);
    let conditions = enabled(codes::CONSTANT_CONDITION);
    if !(assignments || comparisons || indexes || literals || conditions) {
        return;
    }
    let constants = conditions
        && crate::rules::bool_option(unit.ctx.lint, codes::CONSTANT_CONDITION, "constants", false)
            .unwrap_or(false);
    for node in unit.node.descendants() {
        match node.kind() {
            K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN if assignments => {
                assignment(unit, &node, out);
            }
            K::ASSIGN_EXPR
                if assignments
                    && node
                        .parent()
                        .is_some_and(|p| p.kind() == K::CONTINUOUS_ASSIGN) =>
            {
                assignment(unit, &node, out);
            }
            K::BINARY_EXPR if comparisons || conditions => {
                comparison(unit, &node, comparisons, conditions, out);
            }
            K::INDEX_EXPR if indexes => index_range(unit, &node, out),
            K::LITERAL if literals => literal_fits(&node, out),
            K::IF_STMT | K::CONDITIONAL_EXPR if conditions => {
                constant_condition(unit, &node, constants, out);
            }
            _ => {}
        }
    }
}

/// An assignment whose two sides differ in width.
fn assignment(unit: &Unit, node: &SyntaxNode, out: &mut Vec<Finding>) {
    let mut children = node.children();
    let (Some(target), Some(value)) = (children.next(), children.next()) else {
        return;
    };
    // A macro may expand to anything; `{q, d}` into `q` shifts.
    if has_macro(node) || shifts_into(&target, &value) || integer(unit, &value) {
        return;
    }
    let mut shape = Shape::default();
    let Some(target_width) = width(unit, &target, &mut Shape::default(), 0) else {
        return;
    };
    if literals_only(&value) && fits(&value, &target_width) {
        // A constant is reported only when it does not fit.
        return;
    }
    let Some(value_width) = width(unit, &value, &mut shape, 0) else {
        return;
    };
    if let Some((t, v)) = mismatch(&target_width, &value_width, shape.arithmetic) {
        let name = one_line(&target);
        out.push(Finding::new(
            codes::WIDTH_MISMATCH,
            node.text_range(),
            format!("`{name}` has {t} {} but the value has {v}", plural(&t)),
        ));
    }
}

/// Whether the value of a literal fits in `width` bits, as far as known.
fn fits(literal: &SyntaxNode, width: &Linear) -> bool {
    match (width.as_constant(), literal_value(literal)) {
        (Some(bits), Some(v)) => bits >= 64 || v < 1u64 << bits.max(0),
        _ => true,
    }
}

/// The text of a node on one line.
fn one_line(node: &SyntaxNode) -> String {
    let text = node.text().to_string();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a literal is zero: `0`, `8'd0`, `'0`.
fn is_zero(expr: &SyntaxNode) -> bool {
    match expr.kind() {
        K::PAREN_EXPR => expr.first_child().is_some_and(|e| is_zero(&e)),
        K::LITERAL => literal_value(expr) == Some(0) || expr.text() == "'0",
        _ => false,
    }
}

/// Whether a value is surely unsigned: a net or variable declared without
/// `signed` and not of an integer type, or a bit or part of one.
fn unsigned(unit: &Unit, expr: &SyntaxNode) -> bool {
    let (base, select) = match expr.kind() {
        K::NAME_REF => (expr.clone(), false),
        K::INDEX_EXPR => match expr.first_child() {
            Some(base) if base.kind() == K::NAME_REF => (base, true),
            _ => return false,
        },
        _ => return false,
    };
    let Some(name) = scope::ref_name(&base).filter(|_| scope::is_simple_ref(&base)) else {
        return false;
    };
    let decls = unit.scope.visible(&ident(&name), expr);
    let plain = |data_type: &SyntaxNode| {
        let explicit = scope::has_token(data_type, K::UNSIGNED_KW);
        // A type the unit names may be anything.
        data_type.children().all(|c| c.kind() == K::DIMENSION)
            && tokens(data_type).all(|t| match t.kind() {
                K::SIGNED_KW => false,
                K::INT_KW | K::INTEGER_KW | K::BYTE_KW | K::SHORTINT_KW | K::LONGINT_KW => explicit,
                K::LOGIC_KW | K::REG_KW | K::BIT_KW | K::TIME_KW | K::UNSIGNED_KW => true,
                k => scope::is_net_keyword(k),
            })
    };
    // A select of a vector is unsigned; an element of a memory is what
    // the memory holds.
    !decls.is_empty()
        && decls.iter().all(|d| {
            d.is_signal() && d.data_type.as_ref().is_none_or(plain) && (select || !d.unpacked)
        })
}

const COMPARISONS: &[K] = &[
    K::EQ2,
    K::NEQ,
    K::EQ3,
    K::NEQ2,
    K::EQ2_Q,
    K::NEQ_Q,
    K::LT,
    K::GT,
    K::LTE,
    K::GTE,
];

/// A comparison of two widths, or one an unsigned value always passes or
/// fails: `u >= 0`, `u < 0`.
fn comparison(unit: &Unit, node: &SyntaxNode, widths: bool, signs: bool, out: &mut Vec<Finding>) {
    let Some(operator) = tokens(node)
        .next()
        .filter(|t| COMPARISONS.contains(&t.kind()))
    else {
        return;
    };
    let mut children = node.children();
    let (Some(a), Some(b)) = (children.next(), children.next()) else {
        return;
    };
    if signs {
        // `u >= 0` and `0 <= u` hold for every `u`; `u < 0` and `0 > u`
        // for none.
        let always = match operator.kind() {
            K::GTE if is_zero(&b) => Some((&a, true)),
            K::LT if is_zero(&b) => Some((&a, false)),
            K::LTE if is_zero(&a) => Some((&b, true)),
            K::GT if is_zero(&a) => Some((&b, false)),
            _ => None,
        };
        if let Some((value, holds)) = always
            && unsigned(unit, value)
        {
            out.push(Finding::new(
                codes::CONSTANT_CONDITION,
                node.text_range(),
                format!(
                    "`{}` is always {holds}: `{}` is unsigned",
                    one_line(node),
                    one_line(value)
                ),
            ));
            return;
        }
    }
    if !widths || has_macro(node) {
        return;
    }
    let (mut shape_a, mut shape_b) = (Shape::default(), Shape::default());
    let (Some(wa), Some(wb)) = (
        width(unit, &a, &mut shape_a, 0),
        width(unit, &b, &mut shape_b, 0),
    ) else {
        return;
    };
    let Some(difference) = wa.add(&wb, -1).as_constant().filter(|d| *d != 0) else {
        return;
    };
    // Arithmetic may be meant to grow, and a constant that fits the other
    // side is extended to it.
    if shape_a.arithmetic
        || shape_b.arithmetic
        || (literals_only(&a) && fits(&a, &wb))
        || (literals_only(&b) && fits(&b, &wa))
    {
        return;
    }
    let narrower = if difference < 0 { &a } else { &b };
    out.push(Finding::new(
        codes::COMPARISON_WIDTH,
        node.text_range(),
        format!(
            "`{}` compares {wa} {} with {wb} {}: `{}` is extended to the wider side",
            operator.text(),
            plural(&wa.to_string()),
            plural(&wb.to_string()),
            one_line(narrower)
        ),
    ));
}

/// The bounds of a dimension as written, then its lowest and highest
/// index: `[7:0]` is 7, 0, 0, 7 and `[4]` is 0, 3, 0, 3.
fn bounds(unit: &Unit, dimension: &SyntaxNode) -> Option<[Linear; 4]> {
    let parts: Vec<SyntaxNode> = dimension.children().collect();
    let brackets =
        |t: vfl_verilog_syntax::SyntaxToken| matches!(t.kind(), K::LBRACKET | K::RBRACKET);
    let (left, right) = match parts.as_slice() {
        [left, right] if scope::has_token(dimension, K::COLON) => {
            (constant(unit, left, 0)?, constant(unit, right, 0)?)
        }
        [size] if tokens(dimension).all(brackets) => (
            Linear::constant(0),
            constant(unit, size, 0)?.add(&Linear::constant(1), -1),
        ),
        _ => return None,
    };
    let descending = match left.add(&right, -1).as_constant() {
        Some(d) => d >= 0,
        // `[W-1:0]` counts down, `[0:W-1]` up.
        None if right.as_constant() == Some(0) => true,
        None if left.as_constant() == Some(0) => false,
        None => return None,
    };
    let (low, high) = if descending {
        (right.clone(), left.clone())
    } else {
        (left.clone(), right.clone())
    };
    Some([left, right, low, high])
}

/// Whether a dimension counts down (`[7:0]`) or up (`[0:7]`), when it has
/// more than one element and that is known.
pub fn counts_down(unit: &Unit, dimension: &SyntaxNode) -> Option<bool> {
    let [left, right, low, _] = bounds(unit, dimension)?;
    let single = left.add(&right, -1).as_constant() == Some(0);
    (!single && scope::has_token(dimension, K::COLON)).then(|| low == right)
}

/// The dimensions of a declared signal in the order selects index them:
/// the unpacked ones, then the packed ones.
fn dimensions(decl: &scope::Decl) -> Vec<SyntaxNode> {
    let dimension = |n: &SyntaxNode| n.kind() == K::DIMENSION;
    let unpacked = decl.node.children().filter(dimension);
    let packed = decl.data_type.iter().flat_map(|t| t.children());
    unpacked.chain(packed.filter(dimension)).collect()
}

/// A constant index or part select outside the range the signal is
/// declared with, or a part select that goes the other way.
fn index_range(unit: &Unit, node: &SyntaxNode, out: &mut Vec<Finding>) {
    // From the innermost select: `mem[5][6:0]` is checked at `mem[5]`.
    let Some(base) = node.first_child().filter(|b| b.kind() == K::NAME_REF) else {
        return;
    };
    let Some(name) = scope::ref_name(&base).filter(|_| scope::is_simple_ref(&base)) else {
        return;
    };
    let name = ident(&name);
    let decls = unit.scope.visible(&name, node);
    if decls.iter().any(|d| !d.is_signal()) || has_macro(node) {
        return;
    }
    // `output [7:0] q; reg [7:0] q;`: the declaration with dimensions.
    let Some(dimensions) = (decls.iter().map(|d| dimensions(d))).max_by_key(Vec::len) else {
        return;
    };
    let mut select = node.clone();
    for dimension in &dimensions {
        let Some([left, right, low, high]) = bounds(unit, dimension) else {
            return;
        };
        let parts: Vec<SyntaxNode> = select.children().skip(1).collect();
        let colon = tokens(&select)
            .map(|t| t.kind())
            .find(|k| matches!(k, K::COLON | K::PLUS_COLON | K::MINUS_COLON));
        let value = |e: &SyntaxNode| constant(unit, e, 0);
        // The lowest and highest index selected, and whether a part
        // select counts down.
        let selected = match (colon, parts.as_slice()) {
            (None, [index]) => value(index).map(|i| (i.clone(), i, None)),
            (Some(K::COLON), [a, b]) => value(a).zip(value(b)).and_then(|(a, b)| {
                let d = a.add(&b, -1).as_constant()?;
                let (low, high) = if d >= 0 { (b, a) } else { (a, b) };
                Some((low, high, (d != 0).then_some(d > 0)))
            }),
            (Some(sign), [start, size]) => value(start).zip(value(size)).map(|(start, size)| {
                let rest = size.add(&Linear::constant(1), -1);
                if sign == K::PLUS_COLON {
                    (start.clone(), start.add(&rest, 1), None)
                } else {
                    (start.add(&rest, -1), start, None)
                }
            }),
            _ => None,
        };
        if let Some((lowest, highest, descending)) = selected {
            let above = |i: &Linear| i.add(&high, -1).as_constant().is_some_and(|d| d > 0);
            let below = |i: &Linear| low.add(i, -1).as_constant().is_some_and(|d| d > 0);
            let declared = left.add(&right, -1).as_constant().filter(|d| *d != 0);
            let written = one_line(&select);
            let written = &written[written.rfind('[').unwrap_or(0)..];
            let outside = above(&highest) || below(&lowest) || above(&lowest) || below(&highest);
            let message = match (descending, declared) {
                _ if outside && colon.is_some() => Some(format!(
                    "the part select `{written}` is outside the range of `{name}` \
                     (`[{left}:{right}]`)"
                )),
                _ if outside => Some(format!(
                    "index {lowest} is outside the range of `{name}` (`[{left}:{right}]`)"
                )),
                (Some(down), Some(d)) if down != (d > 0) => Some(format!(
                    "the part select `{written}` goes the other way than `{name}` is declared \
                     (`[{left}:{right}]`)"
                )),
                _ => None,
            };
            // An `if` or `case` generate may leave the select out.
            let conditional = |n: &SyntaxNode| {
                n.ancestors()
                    .any(|a| matches!(a.kind(), K::GENERATE_IF | K::GENERATE_CASE))
            };
            if let Some(message) = message.filter(|_| !conditional(&select)) {
                let range = super::trimmed_range(&select);
                out.push(Finding::new(codes::INDEX_RANGE, range, message));
            }
        }
        // The next dimension is selected in what this select gives.
        let outer = select.parent().filter(|p| {
            colon.is_none()
                && p.kind() == K::INDEX_EXPR
                && p.first_child().as_ref() == Some(&select)
        });
        match outer {
            Some(outer) => select = outer,
            None => return,
        }
    }
}

/// The bits the digits of a sized literal need and its size, when it has
/// more than its size: `4'hFF` needs 8.
fn oversized(text: &str) -> Option<(u32, u32)> {
    let text: String = text.chars().filter(|c| *c != '_').collect();
    let (size, rest) = text.split_once('\'')?;
    let size: u32 = size.trim().parse().ok()?;
    let rest = rest.trim_start_matches(['s', 'S']);
    let mut chars = rest.chars();
    let base = chars.next()?.to_ascii_lowercase();
    let digits = chars.as_str().trim().trim_start_matches('0');
    let needed = match base {
        'd' if digits.is_empty() => 0,
        'd' => 128 - digits.parse::<u128>().ok()?.leading_zeros(),
        'b' | 'o' | 'h' => {
            let per = match base {
                'b' => 1,
                'o' => 3,
                _ => 4,
            };
            match digits.chars().next() {
                None => 0,
                // `x`, `z` and `?` fill what is left of the size.
                Some(first) => {
                    let top = first.to_digit(16).map_or(1, |d| 32 - d.leading_zeros());
                    (digits.len() as u32 - 1) * per + top
                }
            }
        }
        _ => return None,
    };
    (size > 0 && needed > size).then_some((needed, size))
}

/// A sized literal with more digits than its size holds.
fn literal_fits(node: &SyntaxNode, out: &mut Vec<Finding>) {
    let Some(token) = tokens(node).next().filter(|t| t.kind() == K::BASED_NUMBER) else {
        return;
    };
    if let Some((needed, size)) = oversized(token.text()) {
        out.push(Finding::new(
            codes::VALUE_RANGE,
            token.text_range(),
            format!(
                "`{}` needs {needed} bits but its size is {size}: the bits above are dropped",
                token.text()
            ),
        ));
    }
}

/// The value of a condition that is a literal, or with `constants` a
/// `localparam` whose value is one, possibly negated.
fn condition_value(unit: &Unit, expr: &SyntaxNode, constants: bool) -> Option<bool> {
    match expr.kind() {
        K::PAREN_EXPR => condition_value(unit, &expr.first_child()?, constants),
        K::UNARY_EXPR if scope::has_token(expr, K::BANG) => {
            condition_value(unit, &expr.first_child()?, constants).map(|v| !v)
        }
        K::LITERAL => match expr.text().to_string().as_str() {
            "'0" => Some(false),
            "'1" => Some(true),
            _ => literal_value(expr).map(|v| v != 0),
        },
        K::NAME_REF if constants => {
            let name = scope::ref_name(expr).filter(|_| scope::is_simple_ref(expr))?;
            let decls = unit.scope.visible(&ident(&name), expr);
            let [decl] = decls.as_slice() else {
                return None;
            };
            let literal = decl.node.children().find(|n| n.kind() != K::NAME)?;
            if decl.kind != Kind::LocalParam {
                return None;
            }
            literal_value(&literal).map(|v| v != 0)
        }
        _ => None,
    }
}

/// A condition of an `if` or of `?:` that is constant.
fn constant_condition(unit: &Unit, node: &SyntaxNode, constants: bool, out: &mut Vec<Finding>) {
    let Some(condition) = node.children().find(|n| n.kind() != K::LABEL) else {
        return;
    };
    let Some(holds) = condition_value(unit, &condition, constants) else {
        return;
    };
    let branch = match (node.kind(), holds) {
        (K::IF_STMT, false) => "its branch never runs",
        (K::IF_STMT, true) => "what comes after `else` never runs",
        (_, false) => "the first value is never taken",
        (_, true) => "the second value is never taken",
    };
    out.push(Finding::new(
        codes::CONSTANT_CONDITION,
        super::trimmed_range(&condition),
        format!("this condition is always {holds}: {branch}"),
    ));
}

/// The header of an instantiated module, parsed again from what the
/// project keeps of it: the widths of its ports that depend on its
/// parameters are worked out for the values an instance gives them.
pub struct Header<'a> {
    unit: Unit<'a>,
}

impl<'a> Header<'a> {
    pub fn new(ctx: &'a Context<'a>, module: &ForeignModule) -> Option<Header<'a>> {
        let list = |objects: &[vfl_sema::ForeignObject]| {
            let declarations: Vec<&str> = objects.iter().map(|o| o.declaration.as_str()).collect();
            declarations.join(", ")
        };
        let text = format!(
            "module m #({}) ({});\nendmodule\n",
            list(&module.generics),
            list(&module.ports)
        );
        let parse = vfl_verilog_syntax::parse(&text, vfl_verilog_syntax::Standard::Sv2023);
        if !parse.errors().is_empty() {
            return None;
        }
        let node = parse.syntax().first_child()?;
        Some(Header {
            unit: Unit {
                ctx,
                scope: Scope::collect(&node),
                node,
                uses: Vec::new(),
                sites: Vec::new(),
                nettype_none: false,
                implicit: FxHashSet::default(),
                given: Some(FxHashMap::default()),
                off: Default::default(),
            },
        })
    }

    /// Takes the parameter values of an instance, by parameter name.
    pub fn give(&mut self, given: FxHashMap<String, Option<Linear>>) {
        self.unit.given = Some(given);
    }

    /// The width of the port `name` in the instance whose parameter
    /// values were last given.
    pub fn port_width(&self, name: &str) -> Option<Linear> {
        let decl = self.unit.scope.named(name).find(|d| d.is_signal())?;
        if decl.unpacked {
            return None;
        }
        type_width(&self.unit, decl.data_type.as_ref(), 0)
    }
}

/// Whether an expression uses a macro, whose expansion is not known.
fn has_macro(node: &SyntaxNode) -> bool {
    super::all_tokens(node).any(|t| matches!(t.kind(), K::MACRO_REF | K::MACRO_CALL))
}

/// `q = {q, d}` or `q[3:1] <= q`: a shift register made wider and cut
/// back on purpose.
fn shifts_into(target: &SyntaxNode, value: &SyntaxNode) -> bool {
    let base = |n: &SyntaxNode| -> Option<String> {
        let n = if n.kind() == K::INDEX_EXPR {
            n.first_child()?
        } else {
            n.clone()
        };
        (n.kind() == K::NAME_REF)
            .then(|| scope::ref_name(&n))
            .flatten()
            .map(|t| ident(&t))
    };
    let Some(name) = base(target) else {
        return false;
    };
    let parts: Vec<SyntaxNode> = if value.kind() == K::CONCAT_EXPR {
        value.children().collect()
    } else {
        vec![value.clone()]
    };
    parts
        .iter()
        .any(|part| base(part).is_some_and(|p| p == name))
}

/// `q <= i;` with `integer i`: a loop index or counter whose values fit.
fn integer(unit: &Unit, value: &SyntaxNode) -> bool {
    value.kind() == K::NAME_REF
        && scope::ref_name(value).is_some_and(|name| {
            signal_decl(unit, &ident(&name), value)
                .and_then(|d| d.data_type.as_ref())
                .is_some_and(|t| {
                    scope::has_token(t, K::INTEGER_KW) || scope::has_token(t, K::INT_KW)
                })
        })
}
