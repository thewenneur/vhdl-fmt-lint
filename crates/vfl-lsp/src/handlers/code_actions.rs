//! Code actions: quick fixes and their resolution.

use lsp_types::{CodeAction, CodeActionKind, CodeActionOrCommand, CodeActionParams, Url};
use vfl_syntax::{TextRange, TextSize};

use super::diagnostic::lsp_diagnostic;
use super::file_of;
use super::rename::{rename_edits, rename_targets_at, workspace_edit};
use crate::world::World;

pub(super) fn code_actions(
    world: &mut World,
    params: CodeActionParams,
) -> Option<Vec<CodeActionOrCommand>> {
    // Verilog files have quick fixes too.
    let file = world.any_file_id(&params.text_document.uri.to_file_path().ok()?)?;
    let doc = world.doc(file);
    let start = doc.offset(params.range.start);
    let end = doc.offset(params.range.end);
    let uri = params.text_document.uri.clone();
    let only = params.context.only.as_ref();
    let wants = |kind: &CodeActionKind| {
        only.is_none_or(|only| only.iter().any(|k| kind.as_str().starts_with(k.as_str())))
    };
    let mut out = Vec::new();
    if wants(&CodeActionKind::QUICKFIX) {
        for action in crate::actions::actions(world, file, start, end) {
            let problem = &world.lint[action.problem];
            // A rename's edits are worked out when it is chosen, and so
            // are an association's.
            let (edit, data) = match (&action.rename, action.associate) {
                (_, Some(associate)) => (
                    None,
                    serde_json::to_value(AssociateData {
                        associate,
                        uri: uri.clone(),
                        offset: problem.range.start().into(),
                    })
                    .ok(),
                ),
                (Some(new_name), None) => (
                    None,
                    serde_json::to_value(RenameData {
                        rename: new_name.clone(),
                        uri: uri.clone(),
                        offset: problem.range.start().into(),
                    })
                    .ok(),
                ),
                (None, None) => (Some(workspace_edit(world, action.edits)), None),
            };
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: action.title,
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![lsp_diagnostic(world, problem)]),
                edit,
                data,
                is_preferred: action.preferred.then_some(true),
                ..Default::default()
            }));
        }
    }
    if wants(&CodeActionKind::QUICKFIX) && world.is_vhdl(file) {
        // Stubs for what `sema/missing-body` reports, worked out when
        // chosen since the body may be in another file.
        let root = world.analysis.files()[file as usize].syntax();
        let mut seen = Vec::new();
        for problem in world.lint.iter().filter(|d| {
            d.file == file
                && d.rule == vfl_sema::extra_codes::MISSING_BODY
                && d.range.start() <= end
                && start <= d.range.end()
        }) {
            let Some(package) = root
                .token_at_offset(problem.range.start())
                .right_biased()
                .and_then(|t| {
                    t.parent_ancestors()
                        .find(|n| n.kind() == vfl_syntax::SyntaxKind::PACKAGE_DECL)
                })
            else {
                continue;
            };
            let range = package.text_range();
            if seen.contains(&range) {
                continue;
            }
            seen.push(range);
            let name = vfl_gen::package_name(&package).unwrap_or_default();
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: format!("Add package body stubs for `{name}`"),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![lsp_diagnostic(world, problem)]),
                data: serde_json::to_value(InterfaceData {
                    interface: crate::interface::What::Body,
                    uri: uri.clone(),
                    name: [range.start().into(), range.end().into()],
                })
                .ok(),
                ..Default::default()
            }));
        }
    }
    let fix_all = CodeActionKind::new("source.fixAll.vfl");
    if wants(&fix_all) {
        let in_file = world.lint.iter().filter(|d| d.file == file);
        let fixes: Vec<&vfl_lint::Fix> = in_file
            .filter_map(|d| d.fix.as_ref())
            .filter(|f| f.safe)
            .collect();
        if !fixes.is_empty() {
            let kept = compatible_fixes(fixes);
            let edits = kept
                .iter()
                .flat_map(|f| &f.edits)
                .map(|e| (file, e.range, e.text.clone()));
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: "Fix all safe vfl problems".into(),
                kind: Some(fix_all),
                edit: Some(workspace_edit(world, edits)),
                ..Default::default()
            }));
        }
    }
    if wants(&CodeActionKind::new(crate::generate::TESTBENCH_KIND)) {
        out.extend(if world.is_vhdl(file) {
            crate::generate::code_actions(world, file, start, end)
        } else {
            crate::generate::verilog_code_actions(world, file, start, end)
        });
    }
    let fixture = CodeActionKind::new(crate::generate::FIXTURE_KIND);
    if world.is_vhdl(file) && wants(&fixture) {
        // On a selection; the values are worked out when the action is
        // chosen.
        let range = TextRange::new(start, end.max(start));
        let title = match world.analysis.fixture_targets(file, range) {
            0 => None,
            1 => Some("Generate fixture value".to_owned()),
            n => Some(format!("Generate fixture values for {n} declarations")),
        };
        if let Some(title) = title {
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title,
                kind: Some(fixture),
                data: serde_json::to_value(FixtureData {
                    fixture: [range.start().into(), range.end().into()],
                    uri: uri.clone(),
                })
                .ok(),
                ..Default::default()
            }));
        }
    }
    let interface = CodeActionKind::new(crate::interface::KIND);
    if world.is_vhdl(file) && wants(&interface) {
        // Worked out when chosen: they reach across the project.
        let offers = crate::interface::offers(world, file, start);
        for offer in offers
            .into_iter()
            .chain(crate::package::offers(world, file, start, end))
        {
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: offer.title,
                kind: Some(interface.clone()),
                data: serde_json::to_value(InterfaceData {
                    interface: offer.what,
                    uri: uri.clone(),
                    name: [offer.name.start().into(), offer.name.end().into()],
                })
                .ok(),
                ..Default::default()
            }));
        }
    }
    if wants(&CodeActionKind::new(crate::header::HEADER_KIND)) {
        out.extend(crate::header::code_actions(world, &uri));
    }
    if wants(&CodeActionKind::new(crate::settings::GENERATE_CONFIG_KIND)) {
        out.extend(crate::settings::code_actions(world));
    }
    Some(out)
}

/// What a "Generate fixture values" action needs: the selection.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct FixtureData {
    fixture: [u32; 2],
    uri: Url,
}

/// The edits of a "Generate fixture values" action.
pub(super) fn resolve_fixture(
    world: &mut World,
    mut action: CodeAction,
    data: FixtureData,
) -> Result<CodeAction, String> {
    world.refresh();
    let file = file_of(world, &data.uri).ok_or("the file is not analyzed")?;
    let [start, end] = data.fixture.map(TextSize::from);
    let edits = world
        .analysis
        .fixture_edits(file, TextRange::new(start, end.max(start)));
    if edits.is_empty() {
        return Err("no constant, signal or variable of a known type and size here".into());
    }
    let edits = edits.into_iter().map(|e| (file, e.range, e.text));
    action.edit = Some(workspace_edit(world, edits));
    Ok(action)
}

/// What a rename quick fix needs to work out its edits.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct RenameData {
    rename: String,
    uri: Url,
    offset: u32,
}

/// The edits of a rename quick fix.
pub(super) fn resolve_rename(
    world: &mut World,
    mut action: CodeAction,
    data: RenameData,
) -> Result<CodeAction, String> {
    world.refresh();
    let file = file_of(world, &data.uri).ok_or("the file is not analyzed")?;
    let (_, symbol) = rename_targets_at(world, file, TextSize::from(data.offset))?;
    let edits = rename_edits(world, &symbol, &data.rename)?;
    action.edit = Some(workspace_edit(world, edits));
    Ok(action)
}

/// What a quick fix associating left-out ports needs to work out its
/// edits.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct AssociateData {
    associate: crate::actions::Associate,
    uri: Url,
    offset: u32,
}

/// The edits of a quick fix associating left-out ports.
pub(super) fn resolve_associate(
    world: &mut World,
    mut action: CodeAction,
    data: AssociateData,
) -> Result<CodeAction, String> {
    world.refresh();
    let file = file_of(world, &data.uri).ok_or("the file is not analyzed")?;
    let edits = crate::associate::edits(
        world,
        file,
        TextSize::from(data.offset),
        data.associate.ports,
        data.associate.all,
    )
    .ok_or("the instantiation has changed")?;
    action.edit = Some(workspace_edit(world, edits));
    Ok(action)
}

/// The fixes that can be applied together, in order: edits must not
/// overlap, so keep the ones `apply_fixes` keeps.
pub(crate) fn compatible_fixes<'a>(
    fixes: impl IntoIterator<Item = &'a vfl_lint::Fix>,
) -> Vec<&'a vfl_lint::Fix> {
    // Compared range by range: applying the fixes kept so far to the
    // text for each one took seconds on a file with thousands of them.
    let mut kept: Vec<&vfl_lint::Fix> = Vec::new();
    let mut taken: Vec<TextRange> = Vec::new();
    for fix in fixes {
        let clash = |e: &vfl_lint::Edit| taken.iter().any(|t| vfl_lint::edits_overlap(*t, e.range));
        if fix.edits.is_empty() || fix.edits.iter().any(clash) {
            continue;
        }
        taken.extend(fix.edits.iter().map(|e| e.range));
        kept.push(fix);
    }
    kept
}

/// What an interface refactor needs: what it is about, and its name.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct InterfaceData {
    interface: crate::interface::What,
    uri: Url,
    name: [u32; 2],
}

/// The edits of an interface refactor, across the project.
pub(super) fn resolve_interface(
    world: &mut World,
    mut action: CodeAction,
    data: InterfaceData,
) -> Result<CodeAction, String> {
    world.refresh();
    let file = file_of(world, &data.uri).ok_or("the file is not analyzed")?;
    let [start, end] = data.name.map(TextSize::from);
    let edits = crate::interface::edits(world, file, TextRange::new(start, end), data.interface)?;
    action.edit = Some(workspace_edit(world, edits));
    Ok(action)
}
