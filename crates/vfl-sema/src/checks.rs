//! Checks that run on resolved units: unused and undriven objects, unused
//! use clauses, unused ports and generics, duplicate design units.

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use vfl_syntax::{TextRange, TextSize};

use crate::analysis::{Ctx, UnitResult};
use crate::decl::{Decl, DeclId, DeclKind, Mode, Target, UnitId};
use crate::diagnostic::{Diagnostic, Edit, Fix, codes};

#[derive(Default, Clone, Copy)]
struct Usage {
    refs: u32,
    reads: u32,
    writes: u32,
}

fn usage_of<'r>(
    refs: impl Iterator<Item = &'r crate::decl::Reference>,
) -> FxHashMap<DeclId, Usage> {
    let mut usage: FxHashMap<DeclId, Usage> = FxHashMap::default();
    for r in refs {
        for target in &r.targets {
            if let Target::Decl(id) = target {
                let u = usage.entry(*id).or_default();
                u.refs += 1;
                u.reads += u32::from(r.access.reads());
                u.writes += u32::from(r.access.writes());
            }
        }
    }
    usage
}

/// The names `results` report as not declared, lower case, with where.
/// An undefined name comes before an unused one: it is often a typo of a
/// declared object, or one being typed, which then only looks unused.
fn unresolved<'a>(
    ctx: &Ctx,
    results: impl Iterator<Item = &'a UnitResult>,
) -> Vec<(u32, TextRange, String)> {
    let mut names = Vec::new();
    for result in results {
        for d in result.diagnostics.iter() {
            if d.code == codes::UNRESOLVED_NAME {
                let text = &ctx.files[d.file as usize].text;
                let name = text[d.range].to_ascii_lowercase();
                names.push((d.file, d.range, name));
            }
        }
    }
    names
}

/// Whether one of the `unresolved` names may be `decl`: it is in the
/// declaration (an undefined type), or spelled close to its name.
fn may_mean(unresolved: &[(u32, TextRange, String)], decl: &Decl) -> bool {
    unresolved.iter().any(|(file, range, name)| {
        *file == decl.file && decl.full_range.contains_range(*range) || similar(name, &decl.name)
    })
}

/// Equal, one the start of the other (being typed), or a typo: one edit
/// apart for each three letters, at most two.
fn similar(a: &str, b: &str) -> bool {
    if a.starts_with(b) || b.starts_with(a) {
        return true;
    }
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let allowed = (a.len().max(b.len()) / 3).min(2);
    if a.len().abs_diff(b.len()) > allowed {
        return false;
    }
    // Levenshtein distance, one row at a time.
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, &ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let next = (diagonal + usize::from(ca != cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()] <= allowed
}

/// Checks within one unit, run right after it is resolved.
pub(crate) fn unit_checks(ctx: &Ctx, unit: UnitId, mut result: UnitResult) -> UnitResult {
    let info = &ctx.units[unit as usize];
    if ctx.files[info.file as usize].builtin {
        return result;
    }
    let usage = usage_of(result.refs.iter());
    let unresolved = unresolved(ctx, std::iter::once(&result));
    // Declarations directly in an entity or package are visible elsewhere;
    // only report the ones nothing outside the unit can see.
    let exported_parent = matches!(info.kind, DeclKind::Entity | DeclKind::Package);
    let mut diags = Vec::new();
    // Signals assigned but never read, by their diagnostic's index.
    let mut unread: Vec<(usize, DeclId)> = Vec::new();
    for (index, decl) in result.decls.iter().enumerate().skip(1) {
        let id = DeclId {
            unit,
            index: index as u32,
        };
        if exported_parent && decl.parent == Some(DeclId { unit, index: 0 }) {
            continue;
        }
        if in_protected_type(&result.decls, decl) {
            continue;
        }
        let u = usage.get(&id).copied().unwrap_or_default();
        let name = &decl.spelling;
        let (code, message) = match decl.kind {
            DeclKind::Signal if u.refs == 0 => (
                codes::UNUSED_SIGNAL,
                format!("signal `{name}` is never used"),
            ),
            DeclKind::Signal if u.reads == 0 && u.writes > 0 => (
                codes::UNREAD_SIGNAL,
                format!("signal `{name}` is assigned but never read"),
            ),
            DeclKind::Signal if u.writes == 0 && u.reads > 0 => (
                codes::UNDRIVEN_SIGNAL,
                format!("signal `{name}` is read but never assigned"),
            ),
            DeclKind::Variable if u.refs == 0 => (
                codes::UNUSED_VARIABLE,
                format!("variable `{name}` is never used"),
            ),
            DeclKind::Constant if u.refs == 0 => (
                codes::UNUSED_CONSTANT,
                format!("constant `{name}` is never used"),
            ),
            _ => continue,
        };
        if !unresolved.is_empty() && may_mean(&unresolved, decl) {
            continue;
        }
        let fix = matches!(
            code,
            codes::UNUSED_SIGNAL | codes::UNUSED_VARIABLE | codes::UNUSED_CONSTANT
        )
        .then(|| remove_declaration(&ctx.files[info.file as usize].text, &result.decls, decl))
        .flatten();
        if code == codes::UNREAD_SIGNAL {
            unread.push((diags.len(), id));
        }
        diags.push(Diagnostic {
            code,
            file: decl.file,
            range: decl.range,
            message,
            fix,
            also: Vec::new(),
        });
    }
    if !unread.is_empty() {
        let file = &ctx.files[info.file as usize];
        let root = file.syntax();
        // The writes of each, in one pass over the references.
        let mut writes: FxHashMap<DeclId, Vec<&crate::decl::Reference>> =
            unread.iter().map(|&(_, id)| (id, Vec::new())).collect();
        for r in result.refs.iter().filter(|r| r.access.writes()) {
            for target in &r.targets {
                if let Target::Decl(id) = target
                    && let Some(list) = writes.get_mut(id)
                {
                    list.push(r);
                }
            }
        }
        for (at, id) in unread {
            let decl = &result.decls[id.index as usize];
            let refs = writes[&id].iter().copied();
            diags[at].fix = remove_signal(&file.text, &root, &result.decls, decl, refs).ok();
        }
    }
    result.diagnostics.extend(diags);
    result
}

/// Removes a signal: its declaration, every assignment to it, `open` in
/// place of it as the actual of a port, and its name in sensitivity lists.
/// `Err` with the first use that is anything else (a read in an
/// expression, a procedure argument, an aggregate target, part of an
/// actual), since removing it would break the code.
pub(crate) fn remove_signal<'r>(
    text: &str,
    root: &vfl_syntax::SyntaxNode,
    decls: &[Decl],
    decl: &Decl,
    refs: impl Iterator<Item = &'r crate::decl::Reference>,
) -> Result<Fix, TextRange> {
    use vfl_syntax::SyntaxKind::*;
    let mut edits = remove_declaration(text, decls, decl)
        .ok_or(decl.range)?
        .edits;
    // Writes first: a read inside a removed assignment goes with it.
    let mut refs: Vec<&crate::decl::Reference> = refs.collect();
    refs.sort_by_key(|r| (!r.access.writes(), r.range.start()));
    for write in refs {
        if edits.iter().any(|e| e.range.contains_range(write.range)) {
            continue;
        }
        // The name or indexed name the use is, right under its statement,
        // association or sensitivity list.
        let target = root
            .covering_element(write.range)
            .parent()
            .ok_or(write.range)?
            .ancestors()
            .find(|n| {
                n.parent().is_some_and(|p| {
                    matches!(
                        p.kind(),
                        SIGNAL_ASSIGN_STMT
                            | SELECTED_ASSIGN_STMT
                            | ASSOCIATION_ELEMENT
                            | SENSITIVITY_LIST
                    )
                })
            })
            .ok_or(write.range)?;
        let parent = target.parent().ok_or(write.range)?;
        if target.kind() == AGGREGATE || target.text_range().start() != write.range.start() {
            return Err(write.range);
        }
        let next = target
            .siblings_with_tokens(rowan::Direction::Next)
            .skip(1)
            .find(|e| !e.kind().is_trivia())
            .map(|e| e.kind());
        let edit = match parent.kind() {
            SIGNAL_ASSIGN_STMT | SELECTED_ASSIGN_STMT
                if next == Some(LTE) && write.access.writes() =>
            {
                let stmt = parent.text_range();
                let mut range = whole_lines(text, stmt);
                if range == stmt {
                    // A comment after it keeps its column.
                    let rest = &text[usize::from(stmt.end())..];
                    let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                    range =
                        TextRange::new(stmt.start(), stmt.end() + TextSize::from(spaces as u32));
                }
                Edit {
                    range,
                    text: String::new(),
                }
            }
            // The whole actual of a port map association.
            ASSOCIATION_ELEMENT
                if target.text_range() == write.range
                    && next.is_none()
                    && parent
                        .ancestors()
                        .nth(2)
                        .is_some_and(|n| n.kind() == PORT_MAP_ASPECT) =>
            {
                Edit {
                    range: target.text_range(),
                    text: "open".to_string(),
                }
            }
            SENSITIVITY_LIST if target.text_range() == write.range => {
                let range = match crate::diagnostic::list_item_removal(text, write.range) {
                    Some(range) => range,
                    // The only name: the list goes, `process (s)` becoming
                    // `process`.
                    None => {
                        let list = parent.text_range();
                        let before =
                            text[..usize::from(list.start())].trim_end_matches([' ', '\t']);
                        TextRange::new(TextSize::from(before.len() as u32), list.end())
                    }
                };
                Edit {
                    range,
                    text: String::new(),
                }
            }
            _ => return Err(write.range),
        };
        if !edits.contains(&edit) {
            edits.push(edit);
        }
    }
    Ok(Fix {
        title: format!("Remove `{}` and its assignments", decl.spelling),
        edits,
        safe: false,
    })
}

/// Removes an unused object: its name from a declaration of several, or
/// the whole declaration and its line.
fn remove_declaration(text: &str, decls: &[Decl], decl: &Decl) -> Option<Fix> {
    let shared = decls
        .iter()
        .filter(|d| d.full_range == decl.full_range && d.file == decl.file)
        .count();
    let range = if shared > 1 {
        crate::diagnostic::list_item_removal(text, decl.range)?
    } else {
        whole_lines(text, decl.full_range)
    };
    Some(Fix {
        title: format!(
            "Remove the unused {} `{}`",
            decl.kind.describe(),
            decl.spelling
        ),
        edits: vec![Edit {
            range,
            text: String::new(),
        }],
        safe: false,
    })
}

/// Members of protected types are used through method calls on objects,
/// which are not resolved.
fn in_protected_type(decls: &[Decl], decl: &Decl) -> bool {
    let mut parent = decl.parent;
    while let Some(id) = parent {
        let Some(p) = decls.get(id.index as usize) else {
            return false;
        };
        if p.kind == DeclKind::ProtectedBody || (p.kind == DeclKind::Type && p.members.is_some()) {
            return true;
        }
        parent = p.parent;
    }
    false
}

/// Checks across units, run once everything is resolved.
pub(crate) fn project_checks(ctx: &Ctx) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    duplicate_units(ctx, &mut diags);

    // Secondary units by (library, primary name).
    let mut secondaries: FxHashMap<(&str, &str), Vec<UnitId>> = FxHashMap::default();
    for (id, unit) in ctx.units.iter().enumerate() {
        if let Some(primary) = &unit.primary {
            secondaries
                .entry((unit.library.as_str(), primary.as_str()))
                .or_default()
                .push(id as UnitId);
        }
    }

    // Each unit's findings in parallel; a use clause of a file in two
    // libraries is then reported once.
    let per_unit: Vec<Vec<(bool, Diagnostic)>> = (0..ctx.units.len())
        .into_par_iter()
        .map(|id| unit_project_checks(ctx, &secondaries, id as UnitId))
        .collect();
    let mut reported_use_items: FxHashSet<(u32, TextSize)> = FxHashSet::default();
    for (is_use, diag) in per_unit.into_iter().flatten() {
        if is_use && !reported_use_items.insert((diag.file, diag.range.start())) {
            continue;
        }
        diags.push(diag);
    }
    diags
}

/// The cross-unit findings about one unit: unused use clauses (marked
/// `true`), unused ports and generics, output ports never driven, inout
/// ports used in one direction only.
fn unit_project_checks(
    ctx: &Ctx,
    secondaries: &FxHashMap<(&str, &str), Vec<UnitId>>,
    id: UnitId,
) -> Vec<(bool, Diagnostic)> {
    let mut diags = Vec::new();
    let unit = &ctx.units[id as usize];
    if ctx.files[unit.file as usize].builtin {
        return diags;
    }
    let Some(result) = ctx.result(id) else {
        return diags;
    };
    let related: Vec<UnitId> = match unit.kind {
        DeclKind::Entity | DeclKind::Package => secondaries
            .get(&(unit.library.as_str(), unit.name.as_str()))
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let unresolved = unresolved(
        ctx,
        std::iter::once(result).chain(related.iter().filter_map(|&u| ctx.result(u))),
    );

    // Unused use clauses; not while a name is undefined, which may be meant
    // to come from one of them.
    if unit.kind != DeclKind::Context && !result.use_items.is_empty() && unresolved.is_empty() {
        let mut used: FxHashSet<u32> = FxHashSet::default();
        for &u in std::iter::once(&id).chain(&related) {
            if let Some(r) = ctx.result(u) {
                used.extend(
                    r.used_imports
                        .iter()
                        .filter(|i| i.unit == id)
                        .map(|i| i.index),
                );
            }
        }
        for (index, item) in result.use_items.iter().enumerate() {
            if !item.resolved || used.contains(&(index as u32)) {
                continue;
            }
            let text = &ctx.files[unit.file as usize].text;
            let item_text = &text[item.range];
            diags.push((
                true,
                Diagnostic {
                    code: codes::UNUSED_USE,
                    file: unit.file,
                    range: item.range,
                    message: format!("nothing from `{item_text}` is used"),
                    fix: Some(remove_use_item(text, item)),
                    also: Vec::new(),
                },
            ));
        }
    }

    // Unused ports and generics, and output ports never driven.
    if unit.kind == DeclKind::Entity && !related.is_empty() {
        let mut refs = result.refs.iter().collect::<Vec<_>>();
        for &arch in &related {
            if let Some(r) = ctx.result(arch) {
                refs.extend(r.refs.iter());
            }
        }
        let usage = usage_of(refs.into_iter());
        for (index, decl) in result.decls.iter().enumerate() {
            let decl_id = DeclId {
                unit: id,
                index: index as u32,
            };
            let u = usage.get(&decl_id).copied().unwrap_or_default();
            let (code, message) = match decl.kind {
                DeclKind::Port { .. } if u.refs == 0 => (
                    codes::UNUSED_PORT,
                    format!("port `{}` is never used", decl.spelling),
                ),
                DeclKind::Port {
                    mode: Mode::Out | Mode::Buffer,
                    ..
                } if u.writes == 0 => (
                    codes::UNDRIVEN_SIGNAL,
                    format!("output port `{}` is never assigned", decl.spelling),
                ),
                DeclKind::Port {
                    mode: Mode::InOut, ..
                } if u.reads > 0 && u.writes == 0 => (
                    codes::INOUT_PORT,
                    format!(
                        "inout port `{}` is never driven, so it could be `in`",
                        decl.spelling
                    ),
                ),
                DeclKind::Port {
                    mode: Mode::InOut, ..
                } if u.writes > 0 && u.reads == 0 => (
                    codes::INOUT_PORT,
                    format!(
                        "inout port `{}` is never read, so it could be `out`",
                        decl.spelling
                    ),
                ),
                DeclKind::Generic { .. } if u.refs == 0 => (
                    codes::UNUSED_GENERIC,
                    format!("generic `{}` is never used", decl.spelling),
                ),
                _ => continue,
            };
            if !unresolved.is_empty() && may_mean(&unresolved, decl) {
                continue;
            }
            diags.push((
                false,
                Diagnostic {
                    code,
                    file: decl.file,
                    range: decl.range,
                    fix: (code == codes::INOUT_PORT)
                        .then(|| {
                            let mode = if message.ends_with("`in`") {
                                "in"
                            } else {
                                "out"
                            };
                            port_mode(
                                &ctx.files[decl.file as usize].text,
                                &result.decls,
                                decl,
                                mode,
                            )
                        })
                        .flatten(),
                    message,
                    also: Vec::new(),
                },
            ));
        }
    }
    diags
}

/// Changes the mode of a port declared alone (`a : inout bit`) to `mode`.
fn port_mode(text: &str, decls: &[Decl], decl: &Decl, mode: &str) -> Option<Fix> {
    if decls
        .iter()
        .filter(|d| d.full_range == decl.full_range)
        .count()
        != 1
    {
        return None;
    }
    let from = usize::from(decl.range.end());
    let rest = text.get(from..usize::from(decl.full_range.end()))?;
    let lower = rest.to_ascii_lowercase();
    let at = lower
        .match_indices("inout")
        .find(|(i, _)| {
            let word = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_');
            !word(i.checked_sub(1).and_then(|j| lower.as_bytes().get(j)))
                && !word(lower.as_bytes().get(i + 5))
        })?
        .0;
    Some(Fix {
        title: format!("Change the mode to `{mode}`"),
        edits: vec![Edit {
            range: TextRange::at(((from + at) as u32).into(), 5.into()),
            text: mode.to_string(),
        }],
        safe: false,
    })
}

fn duplicate_units(ctx: &Ctx, diags: &mut Vec<Diagnostic>) {
    for (library, units) in ctx.libraries {
        for list in units.values() {
            let user: Vec<UnitId> = list
                .iter()
                .copied()
                .filter(|&u| !ctx.files[ctx.units[u as usize].file as usize].builtin)
                .collect();
            if user.len() < 2 {
                continue;
            }
            for &u in &user {
                let unit = &ctx.units[u as usize];
                let others: Vec<String> = user
                    .iter()
                    .filter(|&&o| o != u)
                    .map(|&o| {
                        let other = &ctx.units[o as usize];
                        format!(
                            "{}:{}",
                            ctx.files[other.file as usize].path.display(),
                            ctx.line_of(other.file, other.name_range.start())
                        )
                    })
                    .collect();
                diags.push(Diagnostic {
                    code: codes::DUPLICATE_UNIT,
                    file: unit.file,
                    range: unit.name_range,
                    message: format!(
                        "{} `{}` is also declared in library `{library}` at {}",
                        unit.kind.describe(),
                        unit.name,
                        others.join(", ")
                    ),
                    fix: None,
                    also: Vec::new(),
                });
            }
        }
    }
}

/// Removes one item of a use clause, or the whole clause and its line.
fn remove_use_item(text: &str, item: &crate::resolver::UseItem) -> Fix {
    let range = if item.only_item {
        whole_lines(text, item.clause)
    } else {
        // The item and the comma after it, or the comma before it if last.
        let after = &text[usize::from(item.range.end())..usize::from(item.clause.end())];
        let comma_after = after.find(',').filter(|&i| after[..i].trim().is_empty());
        match comma_after {
            Some(i) => {
                let mut end = usize::from(item.range.end()) + i + 1;
                end += text[end..].len() - text[end..].trim_start_matches([' ', '\t']).len();
                TextRange::new(item.range.start(), TextSize::from(end as u32))
            }
            None => {
                let before =
                    &text[usize::from(item.clause.start())..usize::from(item.range.start())];
                let comma = before.rfind(',').unwrap_or(before.len());
                let start = usize::from(item.clause.start()) + comma;
                TextRange::new(TextSize::from(start as u32), item.range.end())
            }
        }
    };
    Fix {
        title: "Remove the unused use clause".into(),
        edits: vec![Edit {
            range,
            text: String::new(),
        }],
        safe: false,
    }
}

/// Extends `range` to whole lines when nothing else is on them.
pub(crate) fn whole_lines(text: &str, range: TextRange) -> TextRange {
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
    let before_blank = text[line_start..start].trim().is_empty();
    let after_blank = text[end..line_end].trim().is_empty();
    if before_blank && after_blank {
        TextRange::new(
            TextSize::from(line_start as u32),
            TextSize::from(line_end as u32),
        )
    } else {
        range
    }
}
