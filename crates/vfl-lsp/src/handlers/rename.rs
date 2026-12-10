//! Rename.

use lsp_types::{
    PrepareRenameResponse, RenameParams, TextDocumentPositionParams, TextEdit, Url, WorkspaceEdit,
};
use vfl_sema::{DeclId, FileId};
use vfl_syntax::{TextRange, TextSize};

use super::completion::KEYWORDS;
use super::references::hit_at;
use super::{Error, file_of, uri};
use crate::refactor::{self, Symbol};
use crate::world::World;

/// The name a rename at `position` would change, if it may.
fn rename_targets(
    world: &World,
    position: &TextDocumentPositionParams,
) -> Result<(FileId, TextRange, Symbol), String> {
    let file = file_of(world, &position.text_document.uri).ok_or("nothing to rename here")?;
    let offset = world.doc(file).offset(position.position);
    let (range, symbol) = rename_targets_at(world, file, offset)?;
    Ok((file, range, symbol))
}

/// The name a rename at `offset` would change and what it stands for, if
/// it may be renamed.
pub(crate) fn rename_targets_at(
    world: &World,
    file: FileId,
    offset: TextSize,
) -> Result<(TextRange, Symbol), String> {
    let Some((range, symbol)) = refactor::symbol_at(world, file, offset, None) else {
        return Err(match hit_at(world, file, offset) {
            Some(_) => "this name is not declared in the project".into(),
            None => "nothing to rename here".into(),
        });
    };
    let ids: &[DeclId] = match &symbol {
        Symbol::Decls(ids) => ids,
        Symbol::Element { record, .. } => std::slice::from_ref(record),
    };
    for id in ids {
        let decl = world.analysis.decl(*id).ok_or("unknown declaration")?;
        if world.analysis.files()[decl.file as usize].builtin {
            return Err(format!(
                "`{}` is declared in a bundled library",
                decl.spelling
            ));
        }
        if let Some(refused) = crate::verilog::nav::unread(world, *id) {
            return Err(refused);
        }
        if matches!(symbol, Symbol::Decls(_))
            && (decl.spelling.starts_with('"') || decl.spelling.starts_with('\''))
        {
            return Err("operators and character literals cannot be renamed".into());
        }
    }
    // Selected names (`work.pkg.x`) cover more than the identifier.
    let doc = world.doc(file);
    if doc.text[std::ops::Range::<usize>::from(range)].contains('.') {
        return Err("rename the name where it is declared or used alone".into());
    }
    Ok((range, symbol))
}

pub(super) fn prepare_rename(
    world: &mut World,
    params: TextDocumentPositionParams,
) -> Result<Option<PrepareRenameResponse>, Error> {
    if file_of(world, &params.text_document.uri).is_none()
        && let Some((path, lines)) = crate::verilog::document(world, &params.text_document.uri)
    {
        let doc = lines.doc();
        let offset = doc.offset(params.position);
        let range = crate::verilog::nav::rename_range(world, &path, offset);
        let range = doc.range(range.map_err(Error::Failed)?);
        return Ok(Some(PrepareRenameResponse::Range(range)));
    }
    let (file, range, _) = rename_targets(world, &params).map_err(Error::Failed)?;
    Ok(Some(PrepareRenameResponse::Range(
        world.doc(file).range(range),
    )))
}

pub(super) fn rename(
    world: &mut World,
    params: RenameParams,
) -> Result<Option<WorkspaceEdit>, Error> {
    let new_name = params.new_name.trim();
    let position = &params.text_document_position;
    if file_of(world, &position.text_document.uri).is_none()
        && let Some((path, lines)) = crate::verilog::document(world, &position.text_document.uri)
    {
        let offset = lines.doc().offset(position.position);
        let edits = crate::verilog::nav::rename_at(world, &path, offset, new_name);
        let edits = edits.map_err(Error::Failed)?;
        return Ok(Some(crate::verilog::workspace_edit(world, edits)));
    }
    let (_, _, symbol) =
        rename_targets(world, &params.text_document_position).map_err(Error::Failed)?;
    let edits = rename_edits(world, &symbol, new_name).map_err(Error::Failed)?;
    Ok(Some(workspace_edit(world, edits)))
}

/// A workspace edit making `edits`, by file.
pub(crate) fn workspace_edit(
    world: &World,
    edits: impl IntoIterator<Item = (FileId, TextRange, String)>,
) -> WorkspaceEdit {
    let mut changes: std::collections::HashMap<Url, Vec<TextEdit>> = Default::default();
    for (file, range, text) in edits {
        let Some(uri) = uri(&world.analysis.files()[file as usize].path) else {
            continue;
        };
        changes.entry(uri).or_default().push(TextEdit {
            range: world.doc(file).range(range),
            new_text: text,
        });
    }
    WorkspaceEdit {
        changes: Some(changes),
        ..Default::default()
    }
}

/// The edits renaming `symbol` to `new_name`, or why it may not be.
pub(crate) fn rename_edits(
    world: &World,
    symbol: &Symbol,
    new_name: &str,
) -> Result<Vec<(FileId, TextRange, String)>, String> {
    check_identifier(new_name)?;
    if let Some(conflict) = refactor::rename_conflict(world, symbol, new_name) {
        return Err(format!("cannot rename to `{new_name}`: {conflict}"));
    }
    let mut ranges = rename_ranges(world, symbol);
    let mut verilog = verilog_ranges(world, symbol)?;
    // What a Verilog file declares is renamed where the Verilog files name
    // it too.
    if let Symbol::Decls(ids) = symbol {
        verilog.extend(crate::verilog::nav::foreign_ranges(world, ids, new_name)?);
    }
    if !verilog.is_empty() {
        // An extended identifier of VHDL (`\x\`) is an escaped one of
        // Verilog that runs on to the next space: another name.
        let keyword =
            vfl_verilog_syntax::SyntaxKind::keyword(new_name, vfl_verilog_syntax::Standard::Sv2023);
        if new_name.starts_with('\\') || keyword.is_some() {
            return Err(format!(
                "cannot rename to `{new_name}`: a Verilog file names this too, and `{new_name}` \
                 is not a name there"
            ));
        }
        ranges.extend(verilog);
        ranges.sort_by_key(|(f, r)| (*f, r.start(), r.end()));
        ranges.dedup();
    }
    Ok(ranges
        .into_iter()
        .map(|(file, range)| (file, range, new_name.to_owned()))
        .collect())
}

/// Whether `name` is a VHDL identifier, basic or extended.
pub(crate) fn check_identifier(name: &str) -> Result<(), String> {
    let new_name = name;
    let valid = if new_name.starts_with('\\') {
        new_name.len() > 2 && new_name.ends_with('\\')
    } else {
        new_name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
            && new_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !new_name.contains("__")
            && !new_name.ends_with('_')
    };
    if !valid {
        Err(format!("`{new_name}` is not a VHDL identifier"))
    } else if KEYWORDS.contains(&new_name.to_ascii_lowercase().as_str()) {
        Err(format!("`{new_name}` is a reserved word"))
    } else {
        Ok(())
    }
}

/// What renaming `symbol` replaces: each name, or the last part of a
/// selected name, in the project's own files, once each.
pub(crate) fn rename_ranges(world: &World, symbol: &Symbol) -> Vec<(FileId, TextRange)> {
    let mut out: Vec<(FileId, TextRange)> = refactor::occurrences(world, symbol, true, None)
        .into_iter()
        .filter(|(file, _, _)| !world.analysis.files()[*file as usize].builtin)
        .map(|(file, range, _)| {
            let text = &world.doc(file).text[std::ops::Range::<usize>::from(range)];
            let start = text.rfind('.').map_or(0, |i| i + 1);
            let range = TextRange::new(range.start() + TextSize::from(start as u32), range.end());
            (file, range)
        })
        .collect();
    out.sort_by_key(|(f, r)| (*f, r.start()));
    out.dedup();
    out
}

/// What Verilog files name of the VHDL entities, ports and generics of
/// `symbol`: the module of an instance of the entity, and the ports and
/// parameters it connects by name. An error when an instance connects a
/// port without writing its name, or from a macro: renaming would break it.
fn verilog_ranges(world: &World, symbol: &Symbol) -> Result<Vec<(FileId, TextRange)>, String> {
    use vfl_sema::{DeclKind, foreign_key};
    use vfl_verilog_syntax::SyntaxKind as K;

    let Symbol::Decls(ids) = symbol else {
        return Ok(Vec::new());
    };
    /// (entity, its unit, port or generic and whether it is a generic).
    type Wanted<'a> = (&'a str, u32, Option<(&'a str, bool)>);
    let mut wanted: Vec<Wanted> = Vec::new();
    for id in ids {
        let Some(decl) = world.analysis.decl(*id) else {
            continue;
        };
        let entity = |d: &vfl_sema::Decl| d.kind == DeclKind::Entity;
        match decl.kind {
            DeclKind::Entity => wanted.push((&decl.name, id.unit, None)),
            DeclKind::Port { .. } | DeclKind::Generic { .. } => {
                let parent = decl.parent.and_then(|p| world.analysis.decl(p));
                if let Some(parent) = parent.filter(|p| entity(p)) {
                    let generic = matches!(decl.kind, DeclKind::Generic { .. });
                    wanted.push((&parent.name, id.unit, Some((&decl.name, generic))));
                }
            }
            _ => {}
        }
    }
    let verilog = &world.project.verilog;
    let mut out = Vec::new();
    for (entity, unit, object) in wanted {
        // A Verilog module of the name is what the instances name.
        if (verilog.iter()).any(|f| f.modules.iter().any(|m| foreign_key(&m.name) == *entity)) {
            continue;
        }
        for file in verilog {
            let instantiates = (file.modules.iter())
                .flat_map(|m| &m.instances)
                .any(|i| foreign_key(&i.module) == *entity);
            let Some(id) = world.analysis.file_id(&file.path).filter(|_| instantiates) else {
                continue;
            };
            let name = file.path.file_name().unwrap_or_default().to_string_lossy();
            let expanded = file.parse.expanded();
            let mut push = |range: TextRange| {
                if expanded.is_some_and(|e| !e.written(range)) {
                    return Err(format!(
                        "`{name}` names this from a macro, which renaming does not change"
                    ));
                }
                out.push((id, expanded.map_or(range, |e| e.range(range))));
                Ok(())
            };
            let ident = |k: K| matches!(k, K::IDENT | K::ESC_IDENT);
            let root = file.parse.expanded_syntax();
            for instantiation in root.descendants().filter(|n| n.kind() == K::INSTANTIATION) {
                let module = (instantiation.first_child())
                    .filter(|n| n.kind() == K::NAME_REF)
                    .and_then(|n| n.first_token())
                    .filter(|t| ident(t.kind()) && foreign_key(t.text()) == *entity);
                let Some(module) = module else {
                    continue;
                };
                // An instance that names none of the entity's ports and
                // generics is of another module of the name.
                let named: Vec<(bool, String)> = (instantiation.children())
                    .filter(|n| matches!(n.kind(), K::PARAM_VALUES | K::INSTANCE))
                    .flat_map(|list| {
                        let parameter = list.kind() == K::PARAM_VALUES;
                        let connections = list.children().filter(|n| n.kind() == K::CONNECTION);
                        connections.filter_map(move |c| {
                            let dot = c.children_with_tokens().any(|e| e.kind() == K::DOT);
                            let name = c.children().find(|n| n.kind() == K::NAME)?;
                            Some((
                                parameter,
                                name.first_token().filter(|_| dot)?.text().to_owned(),
                            ))
                        })
                    })
                    .collect();
                let named = named.iter().map(|(p, n)| (*p, n.as_str()));
                if !world.analysis.entity_takes(unit, named) {
                    continue;
                }
                let Some((object, generic)) = object else {
                    push(module.text_range())?;
                    continue;
                };
                let list = if generic {
                    K::PARAM_VALUES
                } else {
                    K::INSTANCE
                };
                let connections = (instantiation.children())
                    .filter(|n| n.kind() == list)
                    .flat_map(|l| l.children().filter(|n| n.kind() == K::CONNECTION));
                for connection in connections {
                    let has = |kind: K| connection.children_with_tokens().any(|e| e.kind() == kind);
                    if has(K::DOT_STAR) {
                        return Err(format!(
                            "`{name}` connects the ports of `{entity}` with `.*`, by their names"
                        ));
                    }
                    let connected = (connection.children())
                        .find(|n| n.kind() == K::NAME)
                        .and_then(|n| n.first_token())
                        .filter(|t| has(K::DOT) && foreign_key(t.text()) == object);
                    let Some(connected) = connected else {
                        continue;
                    };
                    if !has(K::LPAREN) {
                        return Err(format!(
                            "`{name}` connects `{object}` with `.{}`, to the signal of that name",
                            connected.text()
                        ));
                    }
                    push(connected.text_range())?;
                }
            }
        }
    }
    // The instances in the code that an `` `ifdef `` leaves out.
    out.extend(crate::verilog::nav::left_out(world, ids));
    Ok(out)
}
