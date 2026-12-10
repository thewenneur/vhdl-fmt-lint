//! Code generated from an entity or a Verilog module: the `vfl/entities`
//! and `vfl/generate` requests, and the "Generate testbench" code action.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, CreateFile, CreateFileOptions,
    DocumentChangeOperation, DocumentChanges, OneOf, OptionalVersionedTextDocumentIdentifier,
    Position, Range, ResourceOp, TextDocumentEdit, TextEdit, Url, WorkspaceEdit,
};
use serde::{Deserialize, Serialize};
use vfl_gen::{Found, Source, VerilogSource};
use vfl_sema::FileId;
use vfl_syntax::TextSize;

use crate::world::World;

/// What to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A testbench, for a new file.
    Testbench,
    /// An instantiation: of an entity in VHDL, of a module in Verilog.
    Instance,
    /// A component declaration.
    Component,
    /// A component instantiation.
    ComponentInstance,
}

impl From<Kind> for vfl_gen::Kind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Testbench => vfl_gen::Kind::Testbench,
            Kind::Instance => vfl_gen::Kind::Instance,
            Kind::Component => vfl_gen::Kind::Component,
            Kind::ComponentInstance => vfl_gen::Kind::ComponentInstance,
        }
    }
}

/// The language of a unit, or of the code to generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Vhdl,
    Verilog,
    #[serde(alias = "sv")]
    SystemVerilog,
}

impl From<Language> for vfl_gen::Language {
    fn from(language: Language) -> Self {
        match language {
            Language::Vhdl => vfl_gen::Language::Vhdl,
            Language::Verilog => vfl_gen::Language::Verilog,
            Language::SystemVerilog => vfl_gen::Language::SystemVerilog,
        }
    }
}

impl From<vfl_gen::Language> for Language {
    fn from(language: vfl_gen::Language) -> Self {
        match language {
            vfl_gen::Language::Vhdl => Language::Vhdl,
            vfl_gen::Language::Verilog => Language::Verilog,
            vfl_gen::Language::SystemVerilog => Language::SystemVerilog,
        }
    }
}

/// An entity or a Verilog module of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityRef {
    pub library: String,
    pub name: String,
    pub path: PathBuf,
    /// The language it is written in.
    pub language: Language,
}

impl EntityRef {
    /// `library.name`.
    pub fn qualified(&self) -> String {
        format!("{}.{}", self.library, self.name)
    }
}

/// Generated code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generated {
    pub text: String,
    /// For a testbench, the file it is meant for, next to the entity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

fn sources(world: &World) -> Vec<Source<'_>> {
    world
        .analysis
        .user_files()
        .iter()
        .map(|f| Source {
            path: &f.path,
            root: f.syntax(),
            libraries: f.libraries.clone(),
        })
        .collect()
}

/// The language of the file at `path`, by its extension: what an
/// instantiation inserted in it is written in.
pub fn language_of(world: &World, path: &Path) -> Language {
    let config = &world.project.config;
    match vfl_project::verilog_standard(config, path) {
        None => Language::Vhdl,
        Some(_) if vfl_gen::is_sv(config, path) => Language::SystemVerilog,
        Some(_) => Language::Verilog,
    }
}

/// The Verilog files of the project; none without Verilog.
fn verilog_sources(world: &World) -> Vec<VerilogSource<'_>> {
    let project = &world.project;
    (project.verilog.iter().enumerate())
        .map(|(i, file)| VerilogSource {
            path: &file.path,
            modules: &file.modules,
            parse: &file.parse,
            libraries: (project.verilog_libraries.get(i).into_iter().flatten())
                .map(|(library, _)| library.clone())
                .collect(),
            sv: vfl_gen::is_sv(&project.config, &file.path),
        })
        .collect()
}

/// The entities and the modules of the project named `name`, or all.
fn find_all(world: &World, name: Option<&str>) -> Vec<Found> {
    let mut found = vfl_gen::find_entities(&sources(world), name);
    found.extend(vfl_gen::find_modules(&verilog_sources(world), name));
    found
}

/// The entities and the Verilog modules of the project, sorted by
/// library and name.
pub fn entities(world: &mut World) -> Vec<EntityRef> {
    world.refresh();
    let mut out: Vec<EntityRef> = find_all(world, None)
        .into_iter()
        .map(|f| EntityRef {
            library: f.entity.library,
            name: f.module.map_or(f.entity.name, |m| m.name),
            path: f.path,
            language: f.language.into(),
        })
        .collect();
    out.sort_by_key(|e| (e.library.to_lowercase(), e.name.to_lowercase()));
    out.dedup();
    out
}

fn find(world: &World, entity: &str) -> Result<Found, String> {
    let mut found = find_all(world, Some(entity));
    let or_module = if world.project.verilog.is_empty() {
        ""
    } else {
        " or module"
    };
    match found.len() {
        0 => Err(format!("no entity{or_module} `{entity}` in the project")),
        1 => Ok(found.pop().unwrap()),
        _ => Err(format!(
            "several entities are named `{entity}`; name one as `library.entity`"
        )),
    }
}

/// Generates `kind` for `entity` (an entity or a module, `name` or
/// `library.name`), with the settings of its directory. Without a
/// `language`, a testbench and an instantiation are in the language of the
/// unit.
pub fn generate(
    world: &mut World,
    kind: Kind,
    entity: &str,
    language: Option<Language>,
) -> Result<Generated, String> {
    world.refresh();
    let found = find(world, entity)?;
    generate_for(world, kind, &found, language)
}

fn generate_for(
    world: &mut World,
    kind: Kind,
    found: &Found,
    language: Option<Language>,
) -> Result<Generated, String> {
    let config = world.config(&found.path).clone();
    let language = match language {
        Some(language) => language.into(),
        None => vfl_gen::default_language(found, kind.into()),
    };
    let text =
        vfl_gen::generate(found, kind.into(), language, &config).map_err(|e| e.to_string())?;
    let path = (kind == Kind::Testbench)
        .then(|| vfl_gen::testbench_path(found, language, &config.generate));
    Ok(Generated { text, path })
}

/// `vfl/generate` parameters.
#[derive(Debug, Deserialize)]
pub struct GenerateParams {
    pub kind: Kind,
    pub entity: String,
    /// The language of the code: that of the file it is inserted in.
    #[serde(default)]
    pub language: Option<Language>,
}

pub fn generate_request(world: &mut World, params: GenerateParams) -> Result<Generated, String> {
    generate(world, params.kind, &params.entity, params.language)
}

pub const TESTBENCH_KIND: &str = "refactor.generate.testbench";

/// "Generate fixture values" on the selected constant, signal and
/// variable declarations.
pub const FIXTURE_KIND: &str = "refactor.rewrite.fixture";

/// What a testbench code action needs to be resolved.
#[derive(Debug, Serialize, Deserialize)]
struct TestbenchData {
    path: PathBuf,
    entity: String,
}

/// "Generate testbench for `e`" on an entity declaration of `file`
/// touching `start..end`, when its testbench file does not exist yet.
///
/// Code actions are asked for at every cursor move, so this only reads
/// the entity headers of the file; the testbench is generated when the
/// action is chosen ([`resolve`]).
pub fn code_actions(
    world: &mut World,
    file: FileId,
    start: TextSize,
    end: TextSize,
) -> Vec<CodeActionOrCommand> {
    let analyzed = &world.analysis.files()[file as usize];
    let path = analyzed.path.clone();
    let entities: Vec<vfl_gen::Entity> = vfl_gen::entity_units(&analyzed.syntax())
        .filter(|u| {
            u.children()
                .find(|n| n.kind() == vfl_syntax::SyntaxKind::ENTITY_DECL)
                .is_some_and(|d| d.text_range().start() <= end && start <= d.text_range().end())
        })
        .filter_map(|u| vfl_gen::Entity::from_unit(&u, "work"))
        .collect();
    if entities.is_empty() {
        return Vec::new();
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("vhd")
        .to_owned();
    let config = world.config(&path).generate.clone();
    let mut out = Vec::new();
    for entity in entities {
        let name = vfl_gen::testbench_file_name(&entity, &config, &extension);
        if path.with_file_name(&name).exists() {
            continue;
        }
        let data = TestbenchData {
            path: path.clone(),
            entity: entity.name.clone(),
        };
        out.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: format!("Generate testbench for `{}` in {name}", entity.name),
            kind: Some(CodeActionKind::new(TESTBENCH_KIND)),
            data: serde_json::to_value(data).ok(),
            ..Default::default()
        }));
    }
    out
}

/// "Generate testbench for `m`" on a module header of the Verilog file
/// `file` touching `start..end`, when its testbench file does not exist
/// yet. Only the summary of the file is read: see [`code_actions`].
pub fn verilog_code_actions(
    world: &mut World,
    file: FileId,
    start: TextSize,
    end: TextSize,
) -> Vec<CodeActionOrCommand> {
    let path = world.analysis.files()[file as usize].path.clone();
    let Some(index) =
        (world.project.verilog_index(&path)).filter(|_| world.verilog_features(&path))
    else {
        return Vec::new();
    };
    let names: Vec<String> = (world.project.verilog[index].modules.iter())
        .filter(|m| m.header.start() <= end && start <= m.header.end())
        .map(|m| m.name.clone())
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("sv");
    let template = world.config(&path).generate.testbench_name.clone();
    let mut out = Vec::new();
    for entity in names {
        let name = format!("{}.{extension}", template.replace("{entity}", &entity));
        if path.with_file_name(&name).exists() {
            continue;
        }
        out.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: format!("Generate testbench for `{entity}` in {name}"),
            kind: Some(CodeActionKind::new(TESTBENCH_KIND)),
            data: serde_json::to_value(TestbenchData {
                path: path.clone(),
                entity,
            })
            .ok(),
            ..Default::default()
        }));
    }
    out
}

/// `codeAction/resolve`: adds the edit that creates the testbench file.
pub fn resolve(world: &mut World, mut action: CodeAction) -> Result<CodeAction, String> {
    let data: TestbenchData = action
        .data
        .clone()
        .and_then(|d| serde_json::from_value(d).ok())
        .ok_or("not a vfl code action")?;
    world.refresh();
    let found = find_all(world, Some(&data.entity))
        .into_iter()
        .find(|f| f.path == data.path)
        .ok_or_else(|| format!("no entity `{}` in {}", data.entity, data.path.display()))?;
    let generated = generate_for(world, Kind::Testbench, &found, None)?;
    let target = generated.path.ok_or("no testbench file")?;
    let uri = Url::from_file_path(&target).map_err(|()| "not a file path".to_owned())?;
    action.edit = Some(WorkspaceEdit {
        document_changes: Some(DocumentChanges::Operations(vec![
            DocumentChangeOperation::Op(ResourceOp::Create(CreateFile {
                uri: uri.clone(),
                options: Some(CreateFileOptions {
                    overwrite: Some(false),
                    ignore_if_exists: Some(true),
                }),
                annotation_id: None,
            })),
            DocumentChangeOperation::Edit(TextDocumentEdit {
                text_document: OptionalVersionedTextDocumentIdentifier { uri, version: None },
                edits: vec![OneOf::Left(TextEdit {
                    range: Range::new(Position::new(0, 0), Position::new(0, 0)),
                    new_text: generated.text,
                })],
            }),
        ])),
        changes: None::<HashMap<Url, Vec<TextEdit>>>,
        change_annotations: None,
    });
    Ok(action)
}
