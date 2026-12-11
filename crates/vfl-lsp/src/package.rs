//! Package refactors: stubs in the package body for what a package
//! declares and no body completes (also the quick fix of
//! `sema/missing-body`), and moving the selected declarations of an
//! architecture to a package of the entity (`[generate] package_name`,
//! `<entity>_pkg` by default, or one the project already has).
//!
//! Offered from the syntax of the file alone; the edits, which look for
//! the package body or the package across the project, are worked out
//! when the action is chosen.

use vfl_sema::{DeclKind, FileId};
use vfl_syntax::{SyntaxKind, SyntaxNode, TextRange, TextSize, identifier_key};

use crate::actions::Edits;
use crate::interface::{Offer, What};
use crate::world::World;

/// The declarations that may move from an architecture to a package.
fn movable(node: &SyntaxNode) -> bool {
    match node.kind() {
        SyntaxKind::TYPE_DECL | SyntaxKind::SUBTYPE_DECL | SyntaxKind::COMPONENT_DECL => true,
        // A deferred constant would need a package body.
        SyntaxKind::CONSTANT_DECL => node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::COLON_EQ),
        _ => false,
    }
}

/// The innermost node of `kind` around `offset`.
fn around(root: &SyntaxNode, offset: TextSize, kind: SyntaxKind) -> Option<SyntaxNode> {
    let offset = offset.min(root.text_range().end());
    let token = root.token_at_offset(offset).right_biased()?;
    token.parent_ancestors().find(|n| n.kind() == kind)
}

/// The declarations of `arch` before its `begin` that `range` touches.
fn selected(arch: &SyntaxNode, range: TextRange) -> Vec<SyntaxNode> {
    arch.children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::BEGIN_KW)
        .filter_map(|e| e.into_node())
        .filter(|n| {
            movable(n)
                && n.text_range()
                    .intersect(range)
                    .is_some_and(|r| !r.is_empty())
        })
        .collect()
}

/// The entity name of an architecture.
fn entity_of(arch: &SyntaxNode) -> Option<String> {
    let name = arch
        .children_with_tokens()
        .skip_while(|e| e.kind() != SyntaxKind::OF_KW)
        .find_map(|e| e.into_node())?;
    Some(name.text().to_string().trim().to_owned())
}

/// The refactors on packages that `start..end` of `file` touches.
pub(crate) fn offers(
    world: &mut World,
    file: FileId,
    start: TextSize,
    end: TextSize,
) -> Vec<Offer> {
    let root = world.analysis.files()[file as usize].syntax();
    let mut out = Vec::new();
    if let Some(package) = around(&root, start, SyntaxKind::PACKAGE_DECL)
        && vfl_gen::needs_body(&package)
        && let Some(name) = vfl_gen::package_name(&package)
    {
        out.push(Offer {
            what: What::Body,
            name: package.text_range(),
            title: format!("Add package body stubs for `{name}`"),
        });
    }
    if start < end
        && let Some(arch) = around(&root, start, SyntaxKind::ARCHITECTURE_BODY)
        && let Some(entity) = entity_of(&arch)
    {
        let range = TextRange::new(start, end);
        let n = selected(&arch, range).len();
        if n > 0 {
            let s = if n == 1 { "" } else { "s" };
            let (package, _) = target(world, file, &root, &arch, &entity);
            out.push(Offer {
                what: What::Move,
                name: range,
                title: format!("Move {n} declaration{s} to package `{package}`"),
            });
        }
    }
    out
}

/// The top-level units of the user's files that share a library with
/// `file`, with their file.
fn units_near(world: &World, file: FileId) -> Vec<(FileId, SyntaxNode)> {
    let files = world.analysis.user_files();
    let libraries = &files[file as usize].libraries;
    let mut out = Vec::new();
    // The file itself first.
    let order =
        std::iter::once(file as usize).chain((0..files.len()).filter(|&i| i != file as usize));
    for i in order {
        let f = &files[i];
        if i != file as usize && !f.libraries.iter().any(|l| libraries.contains(l)) {
            continue;
        }
        for unit in f.syntax().children().flat_map(|u| u.children()) {
            out.push((i as FileId, unit));
        }
    }
    out
}

/// The package that "Move to package" fills for the architecture `arch`
/// of `entity` in `file` (whose tree is `root`), with where it is when the
/// library has it. In this order: the package `[generate] package_name`
/// names; a package declared in this file; a package the architecture or
/// its entity uses whose name holds the entity's; a package in the same
/// directory named after the entity (`<entity>_types`, `pkg_<entity>`).
/// Otherwise a new package named by `[generate] package_name`. A shared
/// package such as `common_pkg` is never chosen by its `use` clause alone.
fn target(
    world: &mut World,
    file: FileId,
    root: &SyntaxNode,
    arch: &SyntaxNode,
    entity: &str,
) -> (String, Option<(FileId, usize)>) {
    let path = world.analysis.files()[file as usize].path.clone();
    let named = (world.config(&path).generate.package_name).replace("{entity}", entity);
    let named_key = identifier_key(&named);
    let entity_key = identifier_key(entity);
    // The names the context clauses of the architecture and of its entity
    // (in this file) mention.
    let arch_unit = arch.parent();
    let used: Vec<String> = root
        .children()
        .filter(|u| {
            Some(u) == arch_unit.as_ref()
                || u.children().any(|n| {
                    n.kind() == SyntaxKind::ENTITY_DECL
                        && vfl_gen::package_name(&n)
                            .is_some_and(|e| identifier_key(&e) == entity_key)
                })
        })
        .flat_map(|u| {
            u.children()
                .filter(|n| n.kind() == SyntaxKind::CONTEXT_CLAUSE)
        })
        .flat_map(|c| c.descendants_with_tokens().filter_map(|e| e.into_token()))
        .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
        .map(|t| identifier_key(t.text()))
        .collect();
    let dir = path.parent();
    // An entity's name as a whole `_`-separated part of `key`.
    let after_entity = |key: &str| {
        key != entity_key.as_str()
            && (key.starts_with(&format!("{entity_key}_"))
                || key.ends_with(&format!("_{entity_key}")))
    };
    // The unit list, not the trees: this also titles the offer.
    let files = world.analysis.user_files();
    let libraries = &files[file as usize].libraries;
    let mut best: Option<(u8, &vfl_sema::UnitInfo)> = None;
    for unit in world.analysis.units() {
        // A generic package (another kind) cannot take declarations.
        if unit.kind != DeclKind::Package
            || unit.file as usize >= files.len()
            || !libraries.contains(&unit.library)
        {
            continue;
        }
        let key = identifier_key(&unit.name);
        let rank = if key == named_key {
            0
        } else if unit.file == file && unit.name_range.end() <= arch.text_range().start() {
            1
        } else if used.contains(&key) && after_entity(&key) {
            2
        } else if after_entity(&key) && files[unit.file as usize].path.parent() == dir {
            3
        } else {
            continue;
        };
        // On a tie, the package in this file.
        if best.is_none_or(|(r, b)| rank < r || rank == r && b.file != file && unit.file == file) {
            best = Some((rank, unit));
        }
    }
    match best {
        Some((_, unit)) => (unit.name.clone(), Some((unit.file, unit.index))),
        None => (named, None),
    }
}

/// The offset of the start of the line holding `offset`.
fn line_start(text: &str, offset: TextSize) -> TextSize {
    let at = usize::from(offset);
    TextSize::from(text[..at].rfind('\n').map_or(0, |i| i + 1) as u32)
}

/// The offset just after the line holding `offset` (after its newline).
fn line_end(text: &str, offset: TextSize) -> TextSize {
    let at = usize::from(offset);
    TextSize::from(text[at..].find('\n').map_or(text.len(), |i| at + i + 1) as u32)
}

/// Whether the line before `offset` (a line start) is blank or absent.
fn blank_before(text: &str, offset: TextSize) -> bool {
    let before = text[..usize::from(offset)].trim_end_matches([' ', '\t']);
    before.is_empty() || before.ends_with("\n\n") || before.ends_with("\r\n\r\n")
}

/// The stubs for the package declared at `package` (a range of `file`).
pub(crate) fn body_edits(
    world: &mut World,
    file: FileId,
    package: TextRange,
) -> Result<Edits, String> {
    let root = world.analysis.files()[file as usize].syntax();
    let decl = around(&root, package.start(), SyntaxKind::PACKAGE_DECL)
        .ok_or("the package has changed")?;
    let name = vfl_gen::package_name(&decl).ok_or("the package has no name")?;
    let key = identifier_key(&name);
    let path = world.analysis.files()[file as usize].path.clone();
    let config = world.config(&path).clone();
    let bodies: Vec<(FileId, SyntaxNode)> = units_near(world, file)
        .into_iter()
        .filter(|(_, u)| u.kind() == SyntaxKind::PACKAGE_BODY)
        .filter(|(_, u)| vfl_gen::package_name(u).is_some_and(|n| identifier_key(&n) == key))
        .collect();
    let Some((body_file, body)) = bodies.first() else {
        // A new body after the package.
        let text = vfl_gen::package_body(&decl, &config).map_err(|e| e.to_string())?;
        let unit_end = decl.parent().unwrap_or(decl.clone()).text_range().end();
        return Ok(vec![(
            file,
            TextRange::empty(unit_end),
            format!("\n\n{}", text.trim_end()),
        )]);
    };
    let defined = vfl_gen::body_defines(bodies.iter().map(|(_, b)| b));
    let stubs = vfl_gen::body_stubs(&decl, &defined, &config).map_err(|e| e.to_string())?;
    if stubs.is_empty() {
        return Err(format!("the body of `{name}` already completes it"));
    }
    let end = body
        .children_with_tokens()
        .filter(|e| e.kind() == SyntaxKind::END_KW)
        .last()
        .ok_or("the package body has no end")?
        .text_range()
        .start();
    let text = &world.analysis.files()[*body_file as usize].text;
    let at = line_start(text, end);
    let lead = if blank_before(text, at) { "" } else { "\n" };
    Ok(vec![(
        *body_file,
        TextRange::empty(at),
        format!("{lead}{stubs}\n"),
    )])
}

/// Moves the declarations `range` of `file` touches to the package
/// package [`target`] chooses: at its end when the project has it,
/// otherwise in a new package before the architecture; and uses it there.
pub(crate) fn move_edits(
    world: &mut World,
    file: FileId,
    range: TextRange,
) -> Result<Edits, String> {
    let analyzed = &world.analysis.files()[file as usize];
    let text = analyzed.text.clone();
    let root = analyzed.syntax();
    let arch = around(&root, range.start(), SyntaxKind::ARCHITECTURE_BODY)
        .ok_or("the selection is not in an architecture")?;
    let decls = selected(&arch, range);
    if decls.is_empty() {
        return Err("no type, subtype, constant or component is selected".into());
    }
    let entity = entity_of(&arch).ok_or("the architecture has no entity")?;
    let (package, existing) = target(world, file, &root, &arch, &entity);
    let key = identifier_key(&package);
    // Whole lines: a declaration is taken with its indentation.
    let mut moved = String::new();
    let mut edits: Edits = Vec::new();
    for decl in &decls {
        let r = decl.text_range();
        let lines = TextRange::new(line_start(&text, r.start()), line_end(&text, r.end()));
        let chunk = &text[std::ops::Range::<usize>::from(lines)];
        moved.push_str(chunk);
        if !chunk.ends_with('\n') {
            moved.push('\n');
        }
        edits.push((file, lines, String::new()));
    }
    let arch_unit = arch.parent().ok_or("the architecture has no unit")?;
    let context_text = |unit: &SyntaxNode| -> String {
        unit.children()
            .filter(|n| n.kind() == SyntaxKind::CONTEXT_CLAUSE)
            .map(|n| n.text().to_string())
            .collect()
    };
    match existing {
        Some((pfile, index)) => {
            let decl = (world.analysis.files()[pfile as usize]
                .syntax()
                .children()
                .nth(index))
            .and_then(|u| u.children().find(|n| n.kind() == SyntaxKind::PACKAGE_DECL))
            .ok_or("the package has changed")?;
            let end = decl
                .children_with_tokens()
                .filter(|e| e.kind() == SyntaxKind::END_KW)
                .last()
                .ok_or("the package has no end")?
                .text_range()
                .start();
            let ptext = &world.analysis.files()[pfile as usize].text;
            let at = line_start(ptext, end);
            let lead = if blank_before(ptext, at) { "" } else { "\n" };
            edits.push((pfile, TextRange::empty(at), format!("{lead}{moved}")));
        }
        None => {
            // shortcut: the new package takes the context clauses of the
            // architecture and of its entity when it is in this file; an
            // entity elsewhere may use more.
            let entity_key = identifier_key(&entity);
            let entity_unit = root.children().find(|u| {
                u.children().any(|n| {
                    n.kind() == SyntaxKind::ENTITY_DECL
                        && vfl_gen::package_name(&n)
                            .is_some_and(|e| identifier_key(&e) == entity_key)
                })
            });
            let mut context = String::new();
            for unit in entity_unit.iter().chain([&arch_unit]) {
                for line in context_text(unit)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                {
                    if !context.lines().any(|c| c.eq_ignore_ascii_case(line)) {
                        context.push_str(line);
                        context.push('\n');
                    }
                }
            }
            let lead = if context.is_empty() { "" } else { "\n" };
            let new =
                format!("{context}{lead}package {package} is\n{moved}end package {package};\n\n");
            edits.push((file, TextRange::empty(arch_unit.text_range().start()), new));
        }
    }
    // The architecture uses the package, unless it or its entity does.
    let uses = format!(".{key}.all");
    let used = root
        .children()
        .flat_map(|u| {
            u.children()
                .filter(|n| n.kind() == SyntaxKind::CONTEXT_CLAUSE)
                .collect::<Vec<_>>()
        })
        .any(|c| {
            c.text()
                .to_string()
                .to_ascii_lowercase()
                .replace(' ', "")
                .contains(&uses)
        });
    if !used {
        let at = arch.text_range().start();
        let clause = format!("use work.{package}.all;\n\n");
        // One insertion where the new package goes at the same place.
        match edits
            .iter_mut()
            .find(|(f, r, _)| *f == file && r.is_empty() && r.start() == at)
        {
            Some(edit) => edit.2.push_str(&clause),
            None => edits.push((file, TextRange::empty(at), clause)),
        }
    }
    Ok(edits)
}
