//! Spec comments in Verilog files: `// @req ID: text` above a module, a
//! port, a declaration, an `always` block or an instance, or at the end
//! of its line.

use vfl_config::DocConfig;
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, SyntaxToken, Verilog};

use super::{File, block_label, child, name_of, tokens};
use crate::spec::{Anchor, AnchorKind, Place, SpecItem, Syntax, UnitRef, scan};

/// The text of a comment without its delimiters: `//`, `///`, `//!` and
/// the doc marker, or `/*` and `*/`.
fn comment_body<'t>(token: &'t SyntaxToken, marker: &str) -> &'t str {
    let text = token.text();
    match token.kind() {
        K::LINE_COMMENT => {
            let rest = text.trim_start_matches('/');
            match rest.strip_prefix(marker) {
                Some(rest) if !marker.is_empty() => rest,
                _ => rest,
            }
        }
        K::BLOCK_COMMENT => {
            let inner = text.strip_prefix("/*").unwrap_or(text);
            inner.strip_suffix("*/").unwrap_or(inner)
        }
        _ => "",
    }
}

/// Adds the spec comments of `file` to `items`.
pub fn collect(file: &File, config: &DocConfig, items: &mut Vec<SpecItem>) {
    let syntax = Syntax::<Verilog> {
        whitespace: K::WHITESPACE,
        line_comment: K::LINE_COMMENT,
        block_comment: K::BLOCK_COMMENT,
        trivia: K::is_trivia,
        separator: |kind| matches!(kind, K::SEMI | K::COMMA),
        body: comment_body,
    };
    scan(
        &file.root,
        &syntax,
        &file.path,
        config,
        &|offset| file.line_at(offset),
        &|token| place(token, file),
        items,
    );
}

/// The names a declaration gives: those of its declarators, else its own.
fn declared(node: &SyntaxNode) -> Vec<String> {
    let names: Vec<String> = node
        .children()
        .filter(|n| n.kind() == K::DECLARATOR)
        .filter_map(|d| name_of(&d))
        .collect();
    if names.is_empty() {
        name_of(node).into_iter().collect()
    } else {
        names
    }
}

/// The unit and the declaration or statement `token` is part of.
fn place(token: &SyntaxToken, file: &File) -> Option<Place> {
    // (kind, node, whether it is part of the unit's interface)
    let mut candidates: Vec<(AnchorKind, SyntaxNode, bool)> = Vec::new();
    let mut unit = None;
    for node in token.parent_ancestors() {
        let (kind, interface) = match node.kind() {
            K::MODULE_DECL | K::INTERFACE_DECL | K::PACKAGE_DECL => {
                unit = Some(node);
                break;
            }
            K::PARAM_DECL => {
                let local = tokens(&node).any(|t| t.kind() == K::LOCALPARAM_KW);
                if local {
                    (AnchorKind::Constant, false)
                } else {
                    (AnchorKind::Generic, true)
                }
            }
            K::PORT | K::PORT_DECL => (AnchorKind::Port, true),
            K::NET_DECL | K::DATA_DECL => (AnchorKind::Signal, false),
            K::LOCAL_DECL => (AnchorKind::Variable, false),
            K::TYPEDEF_DECL => (AnchorKind::Type, false),
            K::FUNCTION_DECL | K::TASK_DECL => (AnchorKind::Subprogram, false),
            K::PROCEDURE => (AnchorKind::Process, false),
            K::INSTANTIATION => (AnchorKind::Instance, false),
            K::CONTINUOUS_ASSIGN => (AnchorKind::Assignment, false),
            K::GENERATE_REGION
            | K::GENERATE_FOR
            | K::GENERATE_IF
            | K::GENERATE_CASE
            | K::GENERATE_BLOCK => (AnchorKind::Generate, false),
            K::ASSERTION_ITEM => (AnchorKind::Statement, false),
            _ => continue,
        };
        candidates.push((kind, node, interface));
    }
    let unit = unit?;
    let name = name_of(&unit)?;
    let package = unit.kind() == K::PACKAGE_DECL;
    // The outermost declaration or statement, through generate constructs
    // unless nothing else is there.
    let chosen = candidates
        .iter()
        .rev()
        .find(|(k, ..)| *k != AnchorKind::Generate)
        .or(candidates.first());
    let (anchor, in_body) = match chosen {
        Some((kind, node, interface)) => {
            let names = match kind {
                AnchorKind::Process => (super::body::procedure_body(node))
                    .and_then(|b| block_label(&b))
                    .into_iter()
                    .collect(),
                AnchorKind::Instance => (node.children())
                    .filter(|n| n.kind() == K::INSTANCE)
                    .filter_map(|i| name_of(&i))
                    .collect(),
                AnchorKind::Assignment => (node.children())
                    .filter_map(|a| a.first_child())
                    .filter_map(|t| super::simple_ref(&t))
                    .collect(),
                AnchorKind::Generate => child(node, K::GENERATE_BLOCK)
                    .or(Some(node.clone()))
                    .and_then(|b| block_label(&b))
                    .into_iter()
                    .collect(),
                _ => declared(node),
            };
            let anchor = Anchor {
                kind: *kind,
                names,
                line: file.line(node),
                verilog: true,
            };
            (anchor, !interface)
        }
        None => {
            let anchor = Anchor {
                kind: AnchorKind::Unit,
                names: Vec::new(),
                line: file.line(&unit),
                verilog: true,
            };
            (anchor, false)
        }
    };
    Some((
        UnitRef {
            package,
            library: file.library.to_owned(),
            name: name.clone(),
        },
        // The body of a module is its one architecture, of its name.
        (in_body && !package).then_some(name),
        anchor,
    ))
}
