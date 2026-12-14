//! "Insert or update file header": the `[header]` template with the git
//! history of the file. Offered when a template is set; git runs only when
//! the action is chosen ([`resolve`]), never while typing.

use std::ops::Range;
use std::path::Path;

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, TextEdit, Url, WillSaveTextDocumentParams,
    WorkspaceEdit,
};
use serde::{Deserialize, Serialize};
use vfl_config::Config;
use vfl_project::verilog_standard;
use vfl_syntax::{TextRange, TextSize};

use crate::world::World;

pub const HEADER_KIND: &str = "source.vfl.header";

/// What the code action needs to be resolved.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaderData {
    header: Url,
}

/// The action, for a file whose config has a header template.
pub fn code_actions(world: &World, uri: &Url) -> Option<CodeActionOrCommand> {
    let path = uri.to_file_path().ok()?;
    if world.config_of(&path).header.template.trim().is_empty() {
        return None;
    }
    Some(CodeActionOrCommand::CodeAction(CodeAction {
        title: "Insert or update file header".into(),
        kind: Some(CodeActionKind::new(HEADER_KIND)),
        data: serde_json::to_value(HeaderData {
            header: uri.clone(),
        })
        .ok(),
        ..Default::default()
    }))
}

/// `codeAction/resolve`: the edit of the header, from git.
pub fn resolve(
    world: &mut World,
    mut action: CodeAction,
    data: HeaderData,
) -> Result<CodeAction, String> {
    let path = data.header.to_file_path().map_err(|()| "not a file path")?;
    let file = world.any_file_id(&path).ok_or("the file is not analyzed")?;
    let text = match world.overlays.get(&path) {
        Some(text) => text.clone(),
        None => world.doc(file).text.to_owned(),
    };
    let (range, new) = edit(world, &path, &text)?.ok_or("the file header is up to date")?;
    // The analysis may hold an older text: the edit is on `text`.
    let index = vfl_syntax::LineIndex::new(&text);
    let doc = crate::world::Doc {
        text: &text,
        index: &index,
    };
    let range = TextRange::new(
        TextSize::from(range.start as u32),
        TextSize::from(range.end as u32),
    );
    let uri = data.header;
    action.edit = Some(WorkspaceEdit {
        changes: Some(
            [(
                uri,
                vec![TextEdit {
                    range: doc.range(range),
                    new_text: new,
                }],
            )]
            .into_iter()
            .collect(),
        ),
        ..Default::default()
    });
    Ok(action)
}

/// The header edit of the file at `path`, whose text is `text`: the byte
/// range to replace and the new header, or `None` when it is up to date.
/// Runs git.
pub fn edit(
    world: &mut World,
    path: &Path,
    text: &str,
) -> Result<Option<(Range<usize>, String)>, String> {
    let root = world.root.dir.clone();
    edit_with(world.config(path), &root, path, text)
}

/// [`edit`] with the config of the file and the project root.
pub fn edit_with(
    config: &Config,
    root: &Path,
    path: &Path,
    text: &str,
) -> Result<Option<(Range<usize>, String)>, String> {
    let header = &config.header;
    vfl_fmt::header::check(header)?;
    let verilog = verilog_standard(config, path).is_some();
    // The buffer has changes when it is not what the file holds.
    let dirty = std::fs::read(path).map_or(true, |disk| disk != text.as_bytes());
    let data = vfl_fmt::header::collect(header, root, path, dirty)?;
    let (start, end, new) = vfl_fmt::header::header_edit(text, header, &data, verilog);
    Ok((text[start..end] != new).then_some((start..end, new)))
}

/// The header edit to make before the file at `path` is saved, with
/// `[header] update_on_save`; `None` otherwise. Git runs only then.
pub fn on_save(
    config: &Config,
    root: &Path,
    path: &Path,
    text: &str,
) -> Option<(Range<usize>, String)> {
    let header = &config.header;
    if !header.update_on_save || header.template.trim().is_empty() {
        return None;
    }
    edit_with(config, root, path, text).ok().flatten()
}

/// `textDocument/willSaveWaitUntil`: the header edit of
/// [`on_save`].
pub fn will_save(world: &mut World, params: WillSaveTextDocumentParams) -> Vec<TextEdit> {
    let Ok(path) = params.text_document.uri.to_file_path() else {
        return Vec::new();
    };
    if !world.config(&path).header.update_on_save {
        return Vec::new();
    }
    let text = match world.overlays.get(&path) {
        Some(text) => text.clone(),
        None => return Vec::new(),
    };
    let root = world.root.dir.clone();
    let Some((range, new)) = on_save(world.config(&path), &root, &path, &text) else {
        return Vec::new();
    };
    let index = vfl_syntax::LineIndex::new(&text);
    let doc = crate::world::Doc {
        text: &text,
        index: &index,
    };
    let range = TextRange::new(
        TextSize::from(range.start as u32),
        TextSize::from(range.end as u32),
    );
    vec![TextEdit {
        range: doc.range(range),
        new_text: new,
    }]
}
