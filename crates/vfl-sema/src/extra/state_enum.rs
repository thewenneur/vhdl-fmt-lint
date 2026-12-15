//! The quick fix of sema/state-type: a state register coded as a vector
//! of named constants becomes an enumeration type whose literals take the
//! constants' names.

use rustc_hash::FxHashSet;
use vfl_syntax::{SyntaxKind, SyntaxNode, TextRange, TextSize};

use super::{Unit, single_decl, trimmed};
use crate::checks::whole_lines;
use crate::decl::{Decl, DeclId, DeclKind};
use crate::diagnostic::{Edit, Fix};

/// `type <state>_t is (S0, S1, ...)` before the register's declaration,
/// the register (and the signals it is copied to or from) retyped, the
/// constants removed, and literals that spell a constant's value replaced
/// by its name. `None` when the register or a constant is used in a way an
/// enumeration cannot be (sliced, converted, given to a port, ...).
pub(super) fn fix(u: &Unit, state: DeclId, decl: &Decl) -> Option<Fix> {
    let mut walk = Walk {
        u,
        base: u.base_type(decl),
        width: decl.width,
        parent: decl.parent,
        group: vec![state],
        consts: Vec::new(),
        literals: Vec::new(),
        covered: FxHashSet::default(),
        done: FxHashSet::default(),
        pending: vec![state],
    };
    // The group and the constants grow while their uses are walked.
    while let Some(id) = walk.pending.pop() {
        if walk.group.contains(&id) {
            // The declaration's default value.
            if let Some(value) = after(&object_node(u, u.decl(id)?)?, SyntaxKind::COLON_EQ) {
                walk.operand(&value)?;
            }
        }
        for r in u.refs.iter().filter(|r| single_decl(r) == Some(id)) {
            walk.context(r.range)?;
        }
    }
    let ids: FxHashSet<DeclId> = walk
        .group
        .iter()
        .chain(walk.consts.iter().map(|c| &c.0))
        .copied()
        .collect();
    if u.refs.iter().any(|r| {
        single_decl(r).is_some_and(|id| ids.contains(&id)) && !walk.covered.contains(&r.range)
    }) {
        return None;
    }
    if walk.consts.len() < 2 {
        return None;
    }
    walk.consts
        .sort_by_key(|c| u.decl(c.0).map(|d| d.range.start()));

    let type_name = [
        format!("{}_t", decl.spelling),
        format!("{}_type", decl.spelling),
    ]
    .into_iter()
    .find(|n| {
        let key = n.to_ascii_lowercase();
        !u.decls.iter().any(|d| d.name == key)
    })?;
    let mut edits = Vec::new();

    // The type, on its own line before the first declaration of the group.
    let first = walk
        .group
        .iter()
        .filter_map(|&id| u.decl(id))
        .min_by_key(|d| d.full_range.start())?;
    let start = usize::from(first.full_range.start());
    let line_start = u.text[..start].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = u.text[line_start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let literals: Vec<&str> = walk
        .consts
        .iter()
        .filter_map(|c| u.decl(c.0).map(|d| d.spelling.as_str()))
        .collect();
    let at = TextSize::from(line_start as u32);
    edits.push(Edit {
        range: TextRange::empty(at),
        text: format!("{indent}type {type_name} is ({});\n", literals.join(", ")),
    });

    // Each declaration of the group retyped, once per declaration.
    let mut seen = FxHashSet::default();
    for &id in &walk.group {
        let d = u.decl(id)?;
        if !seen.insert(d.full_range) {
            continue;
        }
        // A declaration of several objects all in the group.
        let outside = u.decls.iter().enumerate().any(|(i, o)| {
            o.full_range == d.full_range
                && o.file == d.file
                && !walk.group.contains(&DeclId {
                    unit: u.unit,
                    index: i as u32,
                })
        });
        if outside {
            return None;
        }
        let node = object_node(u, d)?;
        let subtype = node
            .children()
            .find(|n| n.kind() == SyntaxKind::SUBTYPE_INDICATION)?;
        edits.push(Edit {
            range: trimmed(&subtype),
            text: type_name.clone(),
        });
    }

    // The constants become the literals.
    for (id, _) in &walk.consts {
        let d = u.decl(*id)?;
        if u.decls
            .iter()
            .filter(|o| o.full_range == d.full_range)
            .count()
            > 1
        {
            return None;
        }
        edits.push(Edit {
            range: whole_lines(u.text, d.full_range),
            text: String::new(),
        });
    }

    // Literals named after the constant of the same value.
    for (range, key) in &walk.literals {
        let mut named = walk.consts.iter().filter(|c| c.1.as_ref() == Some(key));
        let (id, _) = named.next()?;
        edits.push(Edit {
            range: *range,
            text: u.decl(*id)?.spelling.clone(),
        });
    }

    edits.sort_by_key(|e| (e.range.start(), e.range.end()));
    // A default shared by `signal a, b : t := ..` is walked twice.
    edits.dedup();
    if edits
        .windows(2)
        .any(|w| w[0].range.end() > w[1].range.start())
    {
        return None;
    }
    Some(Fix {
        title: format!("Make `{}` an enumeration type `{type_name}`", decl.spelling),
        edits,
        safe: false,
    })
}

struct Walk<'u, 'a> {
    u: &'u Unit<'a>,
    base: Option<DeclId>,
    width: Option<u32>,
    parent: Option<DeclId>,
    /// The register and the objects that take its values.
    group: Vec<DeclId>,
    /// The state constants, with the key of their value.
    consts: Vec<(DeclId, Option<String>)>,
    /// Literals to replace, with the key of their value.
    literals: Vec<(TextRange, String)>,
    /// The references found in a place an enumeration fits.
    covered: FxHashSet<TextRange>,
    /// Statements and expressions already walked.
    done: FxHashSet<TextRange>,
    /// Declarations whose uses are still to walk.
    pending: Vec<DeclId>,
}

impl Walk<'_, '_> {
    /// Walks the statement or expression a reference sits in.
    fn context(&mut self, range: TextRange) -> Option<()> {
        use SyntaxKind::*;
        let token = self.u.node.covering_element(range).into_token()?;
        let name = token.parent()?;
        if name.kind() != NAME {
            return None;
        }
        let parent = name.parent()?;
        let node = match parent.kind() {
            SENSITIVITY_LIST => {
                self.covered.insert(range);
                return Some(());
            }
            CHOICES => {
                // `case`: choices of an alternative; `with .. select`:
                // of the waveforms.
                parent.parent()?.parent()?
            }
            WAVEFORM_ELEMENT => parent
                .ancestors()
                .find(|n| matches!(n.kind(), SIGNAL_ASSIGN_STMT | SELECTED_ASSIGN_STMT))?,
            _ => parent,
        };
        if !self.done.insert(node.text_range()) {
            return Some(());
        }
        match node.kind() {
            CASE_STMT => {
                let selector = after(&node, CASE_KW)?;
                self.operand(&selector)?;
                for alternative in node.children().filter(|n| n.kind() == CASE_ALTERNATIVE) {
                    self.choices(&alternative)?;
                }
            }
            SELECTED_ASSIGN_STMT => {
                self.operand(&after(&node, WITH_KW)?)?;
                self.operand(&after(&node, SELECT_KW)?)?;
                let waveforms = node.children().find(|n| n.kind() == SELECTED_WAVEFORMS)?;
                self.choices(&waveforms)?;
                self.values(&waveforms)?;
            }
            SIGNAL_ASSIGN_STMT => {
                let mut children = node.children();
                self.operand(&children.next()?)?;
                for value in children {
                    self.values(&value)?;
                }
            }
            VARIABLE_ASSIGN_STMT => {
                self.operand(&node.children().next()?)?;
                self.values(&after(&node, COLON_EQ)?)?;
            }
            BINARY_EXPR => {
                if !node
                    .children_with_tokens()
                    .any(|e| matches!(e.kind(), EQ | NEQ))
                {
                    return None;
                }
                for side in node.children() {
                    self.operand(&side)?;
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn choices(&mut self, parent: &SyntaxNode) -> Option<()> {
        for choices in parent
            .children()
            .filter(|n| n.kind() == SyntaxKind::CHOICES)
        {
            for choice in choices.children() {
                self.operand(&choice)?;
            }
        }
        Some(())
    }

    fn values(&mut self, node: &SyntaxNode) -> Option<()> {
        let mut values = Vec::new();
        crate::rtl::assigned_values(node, &mut values);
        for value in values {
            self.operand(&value)?;
        }
        Some(())
    }

    /// Whether a declaration is of this unit and of the register's type.
    fn fits(&self, d: &Decl) -> bool {
        d.file == self.u.file
            && self.u.node.text_range().contains_range(d.range)
            && self.u.base_type(d) == self.base
            && !d.width.zip(self.width).is_some_and(|(a, b)| a != b)
    }

    /// An operand of an assignment, selection or comparison of the state:
    /// one of the group, a constant or a literal.
    fn operand(&mut self, node: &SyntaxNode) -> Option<()> {
        use SyntaxKind::*;
        match node.kind() {
            PAREN_EXPR => self.operand(&node.children().next()?),
            NAME => {
                let (id, d) = self.u.named(node)?;
                self.covered
                    .insert(crate::resolver::mark_token(node)?.text_range());
                if self.group.contains(&id) || self.consts.iter().any(|c| c.0 == id) {
                    return Some(());
                }
                // Only objects of this unit, of the register's type.
                if !self.fits(d) {
                    return None;
                }
                match d.kind {
                    DeclKind::Constant => {
                        let value = after(&decl_node(self.u, d, CONSTANT_DECL)?, COLON_EQ)?;
                        self.consts.push((id, key(&value)));
                    }
                    DeclKind::Signal | DeclKind::Variable if d.parent == self.parent => {
                        self.group.push(id);
                    }
                    _ => return None,
                }
                self.pending.push(id);
                Some(())
            }
            _ => {
                let key = key(node)?;
                // A state constant of this value the case does not name.
                if !self.consts.iter().any(|c| c.1.as_ref() == Some(&key)) {
                    let u = self.u;
                    let found = u.decls.iter().enumerate().find(|(_, d)| {
                        d.kind == DeclKind::Constant && self.fits(d) && {
                            decl_node(u, d, CONSTANT_DECL)
                                .and_then(|n| after(&n, COLON_EQ))
                                .and_then(|v| self::key(&v))
                                .as_ref()
                                == Some(&key)
                        }
                    });
                    if let Some((index, _)) = found {
                        let id = DeclId {
                            unit: u.unit,
                            index: index as u32,
                        };
                        self.consts.push((id, Some(key.clone())));
                        self.pending.push(id);
                    }
                }
                self.literals.push((trimmed(node), key));
                Some(())
            }
        }
    }
}

/// The value of a literal: `n<number>` for bits, `"00"`, `b"00"`,
/// `x"0"` and `(others => '0')`; `s<text>` for other strings.
fn key(node: &SyntaxNode) -> Option<String> {
    use SyntaxKind::*;
    match node.kind() {
        PAREN_EXPR => key(&node.children().next()?),
        AGGREGATE => {
            let text: String = node
                .text()
                .to_string()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            text.eq_ignore_ascii_case("(others=>'0')")
                .then(|| "n0".into())
        }
        LITERAL => {
            let token = node.first_token()?;
            let text = token.text();
            let (prefix, body) = text.split_once('"')?;
            let digits: String = body
                .trim_end_matches('"')
                .chars()
                .filter(|&c| c != '_')
                .collect();
            let radix = match token.kind() {
                STRING_LITERAL if digits.chars().all(|c| c == '0' || c == '1') => 2,
                STRING_LITERAL => return Some(format!("s{}", digits.to_ascii_lowercase())),
                BIT_STRING_LITERAL => match prefix
                    .trim_start_matches(|c: char| c.is_ascii_digit())
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "b" | "ub" => 2,
                    "o" | "uo" => 8,
                    "x" | "ux" => 16,
                    "d" => 10,
                    _ => return None,
                },
                _ => return None,
            };
            Some(format!("n{}", u128::from_str_radix(&digits, radix).ok()?))
        }
        _ => None,
    }
}

/// The node right after a token of `kind` among `node`'s children.
fn after(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxNode> {
    node.children_with_tokens()
        .skip_while(|e| e.kind() != kind)
        .find_map(|e| e.into_node())
}

/// The declaration node of `kind` holding a declaration.
fn decl_node(u: &Unit, decl: &Decl, kind: SyntaxKind) -> Option<SyntaxNode> {
    u.node
        .covering_element(decl.range)
        .ancestors()
        .find(|n| n.kind() == kind)
}

/// A signal's or variable's declaration node.
fn object_node(u: &Unit, decl: &Decl) -> Option<SyntaxNode> {
    decl_node(u, decl, SyntaxKind::SIGNAL_DECL)
        .or_else(|| decl_node(u, decl, SyntaxKind::VARIABLE_DECL))
}
