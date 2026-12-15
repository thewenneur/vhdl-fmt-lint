//! Formatting and linting editor buffers, independent of Notepad++.
//!
//! The engine keeps each project it has seen loaded, like the language
//! server does, with each buffer's unsaved text in place of the file on
//! disk. Names resolve across files as with `vfl lint`, and an edit
//! re-analyzes only the design units it can affect. Hover, parameter hints
//! and completion come from the language server's code.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vfl_config::{Config, Level, Preset, Style};
use vfl_fmt::FormatError;
use vfl_lsp::World;
use vfl_lsp::design_tree::{Hierarchy, HierarchyParams, Node, NodeKind, UnitKind};
use vfl_lsp::editor::{
    self, Call, Completion, Completions, FileEdits, HoverInfo, Location, ProjectProblem,
    ProjectSymbol, QuickFix, Refactor, SignatureHelp, Symbol, TokenKind, Use, token_modifier,
};
use vfl_lsp::generate::{self, EntityRef, Generated, Kind};
use vfl_lsp::settings::ProjectConfig;
use vfl_project::{Encoding, find_root};

/// How bad a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Info => "note",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// How a name is colored, by what it resolves to. Names of other kinds
/// keep the lexer's colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameColor {
    Signal,
    /// A port of mode `in`.
    PortIn,
    /// A port of mode `out`.
    PortOut,
    /// A port of another mode: `inout`, `buffer`, `linkage` or a view.
    PortInout,
    /// A constant, generic or enumeration literal.
    Constant,
    /// A variable or subprogram parameter.
    Variable,
    Type,
    /// A function or procedure.
    Subprogram,
}

impl NameColor {
    pub const ALL: [NameColor; 8] = [
        NameColor::Signal,
        NameColor::PortIn,
        NameColor::PortOut,
        NameColor::PortInout,
        NameColor::Constant,
        NameColor::Variable,
        NameColor::Type,
        NameColor::Subprogram,
    ];

    fn of(kind: TokenKind, modifiers: u32) -> Option<NameColor> {
        Some(match kind {
            TokenKind::Signal => NameColor::Signal,
            TokenKind::Port if modifiers & token_modifier::IN != 0 => NameColor::PortIn,
            TokenKind::Port if modifiers & token_modifier::OUT != 0 => NameColor::PortOut,
            TokenKind::Port => NameColor::PortInout,
            TokenKind::Constant | TokenKind::Generic | TokenKind::EnumMember => NameColor::Constant,
            TokenKind::Variable | TokenKind::Parameter => NameColor::Variable,
            TokenKind::Type | TokenKind::TypeParameter => NameColor::Type,
            TokenKind::Function | TokenKind::Procedure => NameColor::Subprogram,
            _ => return None,
        })
    }
}

/// A problem in a buffer. Offsets are byte offsets into the text given to
/// [`Engine::lint`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub start: usize,
    pub end: usize,
    pub severity: Severity,
    pub rule: &'static str,
    pub message: String,
}

/// The result of linting a buffer.
#[derive(Debug, Default)]
pub struct LintOutput {
    pub findings: Vec<Finding>,
    /// Problems with the configuration (unknown rules, bad options).
    pub config_errors: Vec<String>,
}

fn format_failure(err: FormatError) -> FormatFailure {
    match err {
        FormatError::Syntax(errors) => {
            let first = errors.first();
            FormatFailure {
                message: match first {
                    Some(e) => format!("syntax error: {}", e.message),
                    None => "syntax error".into(),
                },
                offset: first.map(|e| usize::from(e.range.start())),
            }
        }
        err => FormatFailure {
            message: err.to_string(),
            offset: None,
        },
    }
}

/// Why a buffer could not be formatted.
#[derive(Debug, PartialEq, Eq)]
pub struct FormatFailure {
    pub message: String,
    /// Where the first syntax error is, as a byte offset.
    pub offset: Option<usize>,
}

#[derive(Default)]
pub struct Engine {
    /// Loaded projects with the open buffers' text, by root directory.
    worlds: HashMap<PathBuf, World>,
    /// Buffers that are not saved anywhere.
    untitled: Option<World>,
    /// Effective configs, by directory.
    configs: HashMap<PathBuf, Config>,
    /// When each file a project reads was last modified, by root
    /// directory, to notice changes made outside the editor.
    stamps: HashMap<PathBuf, Stamps>,
    /// The plugin's settings: `vfl.toml` keys over the config files.
    settings: toml::Table,
}

/// The `vfl.toml` keys the plugin's settings set, over the config files:
/// the user's settings file (`mine`, any key), under the lint preset and
/// format style picked in the menu.
pub fn editor_config(
    preset: Option<Preset>,
    style: Option<Style>,
    mine: &toml::Table,
) -> toml::Table {
    let mut table = mine.clone();
    let mut section = |name: &str, key: &str, value: Option<&str>| {
        if let Some(value) = value {
            let inner = table
                .entry(name)
                .or_insert_with(|| toml::Table::new().into());
            if let Some(inner) = inner.as_table_mut() {
                inner.insert(key.into(), value.into());
            }
        }
    };
    section("lint", "preset", preset.map(Preset::name));
    section("format", "style", style.map(Style::name));
    table
}

#[derive(Default)]
struct Stamps {
    sources: HashMap<PathBuf, SystemTime>,
    /// Configuration and other tools' project files.
    settings: HashMap<PathBuf, SystemTime>,
}

impl Stamps {
    /// The modification times of the files `world`'s project reads.
    fn of(world: &World) -> Option<Stamps> {
        let (sources, tool_files) =
            vfl_project::collect(&world.root.dir, &world.project.config.project).ok()?;
        let stamp = |paths: Vec<PathBuf>| -> HashMap<PathBuf, SystemTime> {
            paths
                .into_iter()
                .filter_map(|p| {
                    let modified = std::fs::metadata(&p).and_then(|m| m.modified()).ok()?;
                    Some((p, modified))
                })
                .collect()
        };
        let settings: Vec<PathBuf> = std::fs::read_dir(&world.root.dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| is_project_file(p))
            .chain(tool_files)
            // The config file the user's settings extend.
            .chain(vfl_config::editor_file(world.settings()))
            .collect();
        Some(Stamps {
            sources: stamp(sources),
            settings: stamp(settings),
        })
    }
}

/// How many changed sources are re-read one by one before reloading the
/// whole project is cheaper.
const MAX_REREADS: usize = 16;

/// The name unsaved buffers are analyzed under.
const UNTITLED: &str = "untitled.vhd";

impl Engine {
    /// Formats `text`, the content of the file at `path` (`None` for an
    /// unsaved buffer). Returns `None` when it is already formatted.
    pub fn format(
        &mut self,
        path: Option<&Path>,
        text: &str,
    ) -> Result<Option<String>, FormatFailure> {
        let config = self.config(path);
        let out = vfl_lsp::format::document(path, text, config, || root_of(path), &|_| None)
            .map_err(format_failure)?;
        Ok((out != text).then_some(out))
    }

    /// `text` with its file header brought up to date, before a save with
    /// `[header] update_on_save`; `None` otherwise or when it is. Runs git.
    pub fn header_on_save(&mut self, path: Option<&Path>, text: &str) -> Option<String> {
        let path = path.filter(|p| p.is_absolute())?;
        let root = root_of(Some(path));
        let config = self.config(Some(path));
        let (range, new) = vfl_lsp::header::on_save(config, &root, path, text)?;
        Some(format!(
            "{}{new}{}",
            &text[..range.start],
            &text[range.end..]
        ))
    }

    /// Formats the lines of `text` that bytes `range` touch (an empty range
    /// stands for its line), and the statements and aligned lines they are
    /// part of. Returns `None` when they are already formatted.
    pub fn format_range(
        &mut self,
        path: Option<&Path>,
        text: &str,
        range: Range<usize>,
    ) -> Result<Option<String>, FormatFailure> {
        let config = self.config(path);
        let edits = vfl_lsp::format::range(path, text, range, config, || root_of(path), &|_| None)
            .map_err(format_failure)?;
        Ok((!edits.is_empty()).then(|| vfl_fmt::apply_edits(text, &edits)))
    }

    /// Formats the line just finished after `ch` was typed at byte `cursor`
    /// of `text`: the line of a `;`, or the line above a new line. Returns
    /// `None` when there is nothing to change, `on_type` is off in
    /// `vfl.toml`, or the buffer does not parse.
    pub fn format_typed(
        &mut self,
        path: Option<&Path>,
        text: &str,
        cursor: usize,
        ch: char,
    ) -> Option<String> {
        let config = self.config(path);
        let edits =
            vfl_lsp::format::typed(path, text, cursor, ch, config, || root_of(path), &|_| None)
                .ok()?;
        (!edits.is_empty()).then(|| vfl_fmt::apply_edits(text, &edits))
    }

    /// Lints `text`, the content of the file at `path` (`None` for an
    /// unsaved buffer), within its project.
    pub fn lint(&mut self, path: Option<&Path>, text: &str) -> LintOutput {
        if let Some(path) = path.filter(|p| is_vendor_path(p)) {
            return self.lint_vendor(path, text);
        }
        let (world, file_path) = self.sync(path, text);
        world.refresh();
        let mut output = LintOutput {
            findings: Vec::new(),
            config_errors: world.config_errors.clone(),
        };
        // VHDL and Verilog files alike.
        if let Some(id) = world.any_file_id(&file_path) {
            output.findings = world
                .lint
                .iter()
                .filter(|d| d.file == id && d.level != Level::Off)
                .map(|d| Finding {
                    start: usize::from(d.range.start()),
                    end: usize::from(d.range.end()),
                    severity: match d.level {
                        Level::Error => Severity::Error,
                        Level::Warn => Severity::Warning,
                        _ => Severity::Info,
                    },
                    rule: d.rule,
                    message: d.message.clone(),
                })
                .collect();
        }
        output
    }

    /// Lints an FPGA vendor file (`.qsf`, `.sdc`, `.xdc`, ...), on its
    /// own, with the ports of its project's design.
    fn lint_vendor(&mut self, path: &Path, text: &str) -> LintOutput {
        let (world, _) = self.sync(Some(path), text);
        world.refresh();
        let ports = vfl_lint::vendor::ports(&world.analysis);
        let root = world.root.dir.clone();
        let config = world.config(path).clone();
        let conflicts = world.library_conflicts().remove(path).unwrap_or_default();
        let (diagnostics, config_errors) = vfl_lint::vendor::lint(
            path,
            text,
            &config,
            Some(&root),
            Some(&ports),
            0,
            &conflicts,
        );
        LintOutput {
            findings: diagnostics
                .iter()
                .map(|d| Finding {
                    start: usize::from(d.range.start()),
                    end: usize::from(d.range.end()),
                    severity: match d.level {
                        Level::Error => Severity::Error,
                        Level::Warn => Severity::Warning,
                        _ => Severity::Info,
                    },
                    rule: d.rule,
                    message: d.message.clone(),
                })
                .collect(),
            config_errors,
        }
    }

    /// What to show when hovering byte `offset` of `text`: the kind, name
    /// and type of what is named there, and its declaration.
    pub fn hover(&mut self, path: Option<&Path>, text: &str, offset: usize) -> Option<HoverInfo> {
        let (world, file_path) = self.sync(path, text);
        editor::hover(world, &file_path, offset)
    }

    /// The signatures of the call or port map around byte `offset`.
    pub fn signature_help(
        &mut self,
        path: Option<&Path>,
        text: &str,
        offset: usize,
    ) -> Option<SignatureHelp> {
        let (world, file_path) = self.sync(path, text);
        editor::signature_help(world, &file_path, offset)
    }

    /// The completions at byte `offset`.
    pub fn completion(
        &mut self,
        path: Option<&Path>,
        text: &str,
        offset: usize,
    ) -> Option<Completions> {
        let (world, file_path) = self.sync(path, text);
        editor::completion(world, &file_path, offset)
    }

    /// Where what is named at byte `offset` is declared.
    pub fn definition(&mut self, path: Option<&Path>, text: &str, offset: usize) -> Vec<Location> {
        let (world, file_path) = self.sync(path, text);
        editor::definition(world, &file_path, offset)
    }

    /// Where what is named at byte `offset` is implemented: an entity's
    /// architectures, a component's entity, a package's or subprogram's
    /// body.
    pub fn implementation(
        &mut self,
        path: Option<&Path>,
        text: &str,
        offset: usize,
    ) -> Vec<Location> {
        let (world, file_path) = self.sync(path, text);
        editor::implementation(world, &file_path, offset)
    }

    /// Where the type of what is named at byte `offset` is declared.
    pub fn type_definition(
        &mut self,
        path: Option<&Path>,
        text: &str,
        offset: usize,
    ) -> Vec<Location> {
        let (world, file_path) = self.sync(path, text);
        editor::type_definition(world, &file_path, offset)
    }

    /// The callers and callees of the subprogram at `offset`, or the
    /// instantiations of the design entity there.
    pub fn call_hierarchy(&mut self, path: Option<&Path>, text: &str, offset: usize) -> Vec<Call> {
        let (world, file_path) = self.sync(path, text);
        editor::call_hierarchy(world, &file_path, offset)
    }

    /// The syntax node around the selection `range`, to grow it to.
    pub fn expand_selection(
        &mut self,
        path: Option<&Path>,
        text: &str,
        range: Range<usize>,
    ) -> Option<Range<usize>> {
        let (world, file_path) = self.sync(path, text);
        editor::expand_selection(world, &file_path, range)
    }

    /// The edit inserting or updating the `[header]` file header, with
    /// the git history of the file; `None` when it is up to date.
    pub fn header(
        &mut self,
        path: Option<&Path>,
        text: &str,
    ) -> Result<Option<(Range<usize>, String)>, String> {
        let (world, file_path) = self.sync(path, text);
        vfl_lsp::header::edit(world, &file_path, text)
    }

    /// Edits giving the declarations the selection `range` touches a
    /// fixture value.
    pub fn fixtures(
        &mut self,
        path: Option<&Path>,
        text: &str,
        range: Range<usize>,
    ) -> Vec<(Range<usize>, String)> {
        let (world, file_path) = self.sync(path, text);
        editor::fixtures(world, &file_path, range)
    }

    /// Every place in the project that names what is named at `offset`.
    pub fn references(&mut self, path: Option<&Path>, text: &str, offset: usize) -> Vec<Location> {
        let (world, file_path) = self.sync(path, text);
        editor::references(world, &file_path, offset)
    }

    /// The places in this buffer that name what is named at `offset`.
    pub fn highlights(
        &mut self,
        path: Option<&Path>,
        text: &str,
        offset: usize,
    ) -> Vec<(Range<usize>, Use)> {
        let (world, file_path) = self.sync(path, text);
        editor::highlights(world, &file_path, offset)
    }

    /// The names in the buffer to color, as byte ranges, in order.
    pub fn name_colors(
        &mut self,
        path: Option<&Path>,
        text: &str,
    ) -> Vec<(Range<usize>, NameColor)> {
        let (world, file_path) = self.sync(path, text);
        editor::semantic_tokens(world, &file_path)
            .into_iter()
            .filter_map(|t| Some((t.range, NameColor::of(t.kind, t.modifiers)?)))
            .collect()
    }

    /// The buffer's declarations, nested.
    pub fn outline(&mut self, path: Option<&Path>, text: &str) -> Vec<Symbol> {
        let (world, file_path) = self.sync(path, text);
        editor::outline(world, &file_path)
    }

    /// The declarations in the buffer's project whose name contains
    /// `query`.
    pub fn project_symbols(
        &mut self,
        path: Option<&Path>,
        text: &str,
        query: &str,
    ) -> Vec<ProjectSymbol> {
        let (world, _) = self.sync(path, text);
        editor::project_symbols(world, query)
    }

    /// The design hierarchy of the buffer's project, from `top` (`name` or
    /// `library.name`), else from every entity no other entity instantiates.
    pub fn hierarchy(
        &mut self,
        path: Option<&Path>,
        text: &str,
        top: Option<String>,
    ) -> Hierarchy<Location> {
        let (world, _) = self.sync(path, text);
        let params = HierarchyParams {
            top,
            ..HierarchyParams::default()
        };
        editor::hierarchy(world, &params)
    }

    /// The root directory of the project of the file at `path`; `None` for
    /// an unsaved buffer. Each root has its own hierarchy.
    pub fn project_of(path: Option<&Path>) -> Option<PathBuf> {
        path.filter(|p| p.is_absolute()).map(|p| find_root(p).dir)
    }

    /// The problems of every file of the buffer's project, by file and
    /// position.
    pub fn project_problems(&mut self, path: Option<&Path>, text: &str) -> Vec<ProjectProblem> {
        let (world, _) = self.sync(path, text);
        editor::problems(world)
    }

    /// The name a rename at `offset` would change, or why it cannot.
    pub fn prepare_rename(
        &mut self,
        path: Option<&Path>,
        text: &str,
        offset: usize,
    ) -> Result<Range<usize>, String> {
        let (world, file_path) = self.sync(path, text);
        editor::prepare_rename(world, &file_path, offset)
    }

    /// The edits renaming what is named at `offset`, by file.
    pub fn rename(
        &mut self,
        path: Option<&Path>,
        text: &str,
        offset: usize,
        new_name: &str,
    ) -> Result<Vec<FileEdits>, String> {
        let (world, file_path) = self.sync(path, text);
        let mut edits = editor::rename(world, &file_path, offset, new_name)?;
        if path.is_none_or(|p| !p.is_absolute()) {
            // Unsaved buffers are analyzed under a made-up name.
            edits.retain(|e| e.path == file_path);
        }
        Ok(edits)
    }

    /// The refactors offered at `offset`: updating what uses the interface
    /// there, or removing the signal declared there.
    pub fn refactors(
        &mut self,
        path: Option<&Path>,
        text: &str,
        range: Range<usize>,
    ) -> Vec<Refactor> {
        let (world, file_path) = self.sync(path, text);
        editor::refactors(world, &file_path, range)
    }

    /// The edits of `refactor`, by file.
    pub fn refactor(
        &mut self,
        path: Option<&Path>,
        text: &str,
        refactor: &Refactor,
    ) -> Result<Vec<FileEdits>, String> {
        let (world, file_path) = self.sync(path, text);
        let mut edits = editor::refactor(world, &file_path, refactor)?;
        if path.is_none_or(|p| !p.is_absolute()) {
            // Unsaved buffers are analyzed under a made-up name.
            edits.retain(|e| e.path == file_path);
        }
        Ok(edits)
    }

    /// The fixes of the problems touching bytes `start..end`.
    pub fn quick_fixes(
        &mut self,
        path: Option<&Path>,
        text: &str,
        start: usize,
        end: usize,
    ) -> Vec<QuickFix> {
        let (world, file_path) = self.sync(path, text);
        editor::quick_fixes(world, &file_path, start, end)
    }

    /// The buffer's text with every safe fix applied, and how many were.
    pub fn fix_all(&mut self, path: Option<&Path>, text: &str) -> Option<(String, usize)> {
        let (world, file_path) = self.sync(path, text);
        editor::fix_all(world, &file_path)
    }

    /// The entities of the buffer's project.
    pub fn entities(&mut self, path: Option<&Path>, text: &str) -> Vec<EntityRef> {
        let (world, _) = self.sync(path, text);
        generate::entities(world)
    }

    /// Code generated from `entity` (an entity or a Verilog module, `name`
    /// or `library.name`) of the buffer's project. An instantiation is in
    /// the language of the buffer, where it is inserted.
    pub fn generate(
        &mut self,
        path: Option<&Path>,
        text: &str,
        kind: Kind,
        entity: &str,
    ) -> Result<Generated, String> {
        let (world, file_path) = self.sync(path, text);
        let language = (kind == Kind::Instance).then(|| generate::language_of(world, &file_path));
        generate::generate(world, kind, entity, language)
    }

    /// The settings in effect at the root of the buffer's project, as the
    /// text of its config file, and where that file goes.
    pub fn project_config(
        &mut self,
        path: Option<&Path>,
        text: &str,
    ) -> Result<ProjectConfig, String> {
        if path.is_none_or(|p| !p.is_absolute()) {
            return Err("save the file in its project first".into());
        }
        let (world, _) = self.sync(path, text);
        vfl_lsp::settings::project_config(world)
    }

    /// Changes the plugin's settings, reloading the projects when that
    /// changes anything.
    pub fn set_defaults(&mut self, settings: toml::Table) {
        if settings != self.settings {
            self.settings = settings;
            self.reload();
        }
    }

    /// Sets the text of a buffer without asking anything about it.
    pub fn update(&mut self, path: Option<&Path>, text: &str) {
        self.sync(path, text);
    }

    /// Re-reads what changed on disk since the last call in the projects
    /// loaded so far: sources added, changed or deleted outside the editor,
    /// and settings files. Returns whether anything did.
    pub fn rescan(&mut self) -> bool {
        let mut changed = false;
        for (root, world) in &mut self.worlds {
            let Some(now) = Stamps::of(world) else {
                continue;
            };
            let Some(before) = self.stamps.insert(root.clone(), now) else {
                continue;
            };
            let now = &self.stamps[root];
            if before.settings != now.settings {
                world.reload();
                changed = true;
                continue;
            }
            let mut differ: Vec<PathBuf> = now
                .sources
                .iter()
                .filter(|(p, t)| before.sources.get(*p) != Some(t))
                .map(|(p, _)| p.clone())
                .collect();
            differ.extend(
                before
                    .sources
                    .keys()
                    .filter(|p| !now.sources.contains_key(*p))
                    .cloned(),
            );
            if differ.len() > MAX_REREADS {
                world.reload();
            } else {
                world.reread_all(&differ);
            }
            changed |= !differ.is_empty();
        }
        if changed {
            self.configs.clear();
        }
        changed
    }

    /// The text the engine analyzes for the file at `path`, if it has
    /// loaded it: the buffer's last text, or the file on disk.
    pub fn analyzed_text(&self, path: &Path) -> Option<&str> {
        let world = self.worlds.get(&find_root(path).dir)?;
        let index = world.project.file_index(path)?;
        Some(&world.project.files[index].text)
    }

    /// The world a buffer belongs to, with the buffer's text in place of
    /// the file on disk, and the path it is analyzed under.
    fn sync(&mut self, path: Option<&Path>, text: &str) -> (&mut World, PathBuf) {
        let (world, file_path) = match path.filter(|p| p.is_absolute()) {
            Some(path) => {
                let root = find_root(path);
                let settings = &self.settings;
                let world = self.worlds.entry(root.dir.clone()).or_insert_with(|| {
                    let world = World::with_settings(&root.dir, settings.clone());
                    if let Some(stamps) = Stamps::of(&world) {
                        self.stamps.insert(root.dir.clone(), stamps);
                    }
                    world
                });
                (world, path.to_owned())
            }
            None => (
                self.untitled.get_or_insert_with(|| {
                    World::detached_with(vfl_config::editor_only(&self.settings), false)
                }),
                PathBuf::from(UNTITLED),
            ),
        };
        // Vendor files are not part of the analysis.
        if world.overlays.get(&file_path).map(String::as_str) != Some(text)
            && !is_vendor_path(&file_path)
        {
            world.set_text(file_path.clone(), text.to_owned());
        }
        (world, file_path)
    }

    /// A buffer was closed or reverted: use the file on disk again. A file
    /// outside its project's sources leaves the project.
    pub fn forget(&mut self, path: &Path) {
        for world in self.worlds.values_mut() {
            if world.overlays.contains_key(path) {
                world.close(path);
            }
        }
    }

    /// Drops every loaded project and config, to pick up changes made
    /// outside the editor.
    pub fn reload(&mut self) {
        self.worlds.clear();
        self.untitled = None;
        self.configs.clear();
        self.stamps.clear();
    }

    /// Whether the file at `path` is Verilog or SystemVerilog by the
    /// `[verilog]` extensions of its project (the usual ones for a file
    /// that is not saved anywhere).
    pub fn is_verilog(&mut self, path: &Path) -> bool {
        if !path.is_absolute() {
            return is_verilog_path(path);
        }
        vfl_project::verilog_standard(self.config(Some(path)), path).is_some()
    }

    /// `lint_delay_ms` under `[lsp]` for this file, if set.
    pub fn lint_delay_ms(&mut self, path: Option<&Path>) -> Option<u32> {
        self.config(path).lsp.lint_delay_ms
    }

    fn config(&mut self, path: Option<&Path>) -> &Config {
        let dir = path
            .filter(|p| p.is_absolute())
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_default();
        let settings = &self.settings;
        self.configs.entry(dir.clone()).or_insert_with(|| {
            if dir.as_os_str().is_empty() {
                vfl_config::editor_only(settings)
            } else {
                vfl_config::load_for_dir_with(&dir, settings).unwrap_or_default()
            }
        })
    }
}

/// A hover's Markdown as plain text for a call tip: code blocks without
/// their fences, names without backticks, no blank lines between
/// paragraphs, and a rule between declarations.
pub fn plain_text(markdown: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_code = false;
    for line in markdown.lines() {
        if line.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(line.to_owned());
        } else if line.trim() == "---" {
            lines.push("\u{2014}".repeat(8));
        } else if !line.trim().is_empty() {
            lines.push(line.replace('`', ""));
        }
    }
    lines.join("\n")
}

/// How many signatures a parameter tip lists.
const MAX_SIGNATURES: usize = 8;

/// A parameter tip: one signature per line, and the byte range of the
/// parameter the cursor is in, to highlight.
pub fn signature_tip(help: &SignatureHelp) -> (String, Option<Range<usize>>) {
    let mut text = String::new();
    let mut highlight = None;
    for (i, signature) in help.signatures.iter().take(MAX_SIGNATURES).enumerate() {
        if i > 0 {
            text.push('\n');
        }
        if i == help.active
            && let Some(p) = signature.active_parameter
            && let Some(range) = signature.parameters.get(p)
        {
            highlight = Some(text.len() + range.start..text.len() + range.end);
        }
        text.push_str(&signature.label);
    }
    if help.signatures.len() > MAX_SIGNATURES {
        text.push_str(&format!(
            "\n({} more)",
            help.signatures.len() - MAX_SIGNATURES
        ));
    }
    (text, highlight)
}

/// A node of the design hierarchy, as the Notepad++ panel shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyRow {
    /// Levels below a top.
    pub depth: usize,
    /// `dut : uart (rtl)`, `tb_uart (sim)  [testbench]`,
    /// `gen  [for i in 0 to 3]`.
    pub label: String,
    /// Where double-clicking goes: the instance, else the entity.
    pub place: Option<Location>,
    /// The whole instantiation statement.
    pub statement: Option<Location>,
    pub entity: Option<Location>,
    pub architecture: Option<Location>,
    /// The entity or module as `library.name`, when it was found: to set
    /// as top or generate a testbench for.
    pub unit: Option<String>,
    /// A Verilog module rather than an entity.
    pub module: bool,
    pub icon: crate::icons::Icon,
}

/// The row of the caret at `offset` of the file at `path`: the first
/// instance whose statement holds it, else the first node of the entity or
/// architecture of that file, the nearest above the caret.
pub fn row_at(rows: &[HierarchyRow], path: &Path, offset: usize) -> Option<usize> {
    fn in_file<'a>(l: &'a Option<Location>, path: &Path) -> Option<&'a Location> {
        l.as_ref().filter(|l| l.path == path)
    }
    if let Some(i) = rows.iter().position(|r| {
        in_file(&r.statement, path)
            .is_some_and(|l| l.range.start <= offset && offset <= l.range.end)
    }) {
        return Some(i);
    }
    // The unit whose declaration starts last before the caret.
    let start = |r: &HierarchyRow| {
        [&r.architecture, &r.entity]
            .into_iter()
            .filter_map(|l| in_file(l, path))
            .map(|l| l.range.start)
            .filter(|&s| s <= offset)
            .max()
    };
    let best = rows.iter().filter_map(start).max()?;
    rows.iter().position(|r| start(r) == Some(best))
}

fn icon(node: &Node<Location>) -> crate::icons::Icon {
    use crate::icons::Icon;
    let module = node.unit_kind == Some(UnitKind::Module);
    match node.kind {
        NodeKind::Generate => Icon::Generate,
        NodeKind::Block => Icon::Block,
        _ if node.unresolved => Icon::NotFound,
        _ if node.recursive => Icon::Recursive,
        _ if node.truncated => Icon::Truncated,
        NodeKind::Entity if node.testbench => Icon::Testbench,
        NodeKind::Entity if module => Icon::TopModule,
        NodeKind::Entity => Icon::TopEntity,
        NodeKind::Instance => match node.unit_kind {
            Some(UnitKind::Component) => Icon::ComponentInstance,
            Some(UnitKind::Configuration) => Icon::ConfigurationInstance,
            Some(UnitKind::Module) => Icon::ModuleInstance,
            _ => Icon::EntityInstance,
        },
    }
}

/// The design hierarchy as rows, in tree order.
pub fn hierarchy_rows(tree: &Hierarchy<Location>) -> Vec<HierarchyRow> {
    fn walk(nodes: &[Node<Location>], depth: usize, out: &mut Vec<HierarchyRow>) {
        for node in nodes {
            let mut line = node.label.clone();
            match node.kind {
                NodeKind::Generate | NodeKind::Block => {
                    let what = match (&node.detail, node.kind) {
                        (Some(detail), _) => detail.as_str(),
                        (None, NodeKind::Block) => "block",
                        (None, _) => "generate",
                    };
                    line.push_str(&format!("  [{what}]"));
                }
                NodeKind::Entity | NodeKind::Instance => {
                    if let (NodeKind::Instance, Some(name)) = (node.kind, &node.name) {
                        line.push_str(&format!(" : {name}"));
                    }
                    if let Some(architecture) = &node.architecture {
                        line.push_str(&format!(" ({architecture})"));
                    }
                    let flags: Vec<&str> = [
                        (node.testbench, "testbench"),
                        (node.unresolved, "not found"),
                        (node.recursive, "recursive"),
                        (node.truncated, "not expanded"),
                    ]
                    .into_iter()
                    .filter_map(|(on, flag)| on.then_some(flag))
                    .collect();
                    if !flags.is_empty() {
                        line.push_str(&format!("  [{}]", flags.join(", ")));
                    }
                }
            }
            let unit = node
                .entity_location
                .as_ref()
                .and(node.name.as_ref())
                .map(|name| format!("{}.{name}", node.library.as_deref().unwrap_or("work")));
            out.push(HierarchyRow {
                depth,
                label: line,
                place: node
                    .location
                    .clone()
                    .or_else(|| node.entity_location.clone()),
                statement: node.statement_location.clone(),
                entity: node.entity_location.clone(),
                architecture: node.architecture_location.clone(),
                unit,
                module: node.unit_kind == Some(UnitKind::Module),
                icon: icon(node),
            });
            walk(&node.children, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(&tree.roots, 0, &mut out);
    out
}

/// The rows a search for `query` keeps, by index, case ignored: the rows
/// whose label holds it, with the rows above them and the rows below them.
/// The flag is set on the rows above a match, to show them expanded.
pub fn search_rows(rows: &[HierarchyRow], query: &str) -> Vec<(usize, bool)> {
    let query = query.to_lowercase();
    let mut keep = vec![false; rows.len()];
    let mut lead = vec![false; rows.len()];
    let mut above: Vec<usize> = Vec::new();
    // The depth of the match the rows are below.
    let mut under: Option<usize> = None;
    for (i, row) in rows.iter().enumerate() {
        above.truncate(row.depth);
        if under.is_some_and(|d| row.depth <= d) {
            under = None;
        }
        if row.label.to_lowercase().contains(&query) {
            keep[i] = true;
            under.get_or_insert(row.depth);
            for &a in &above {
                keep[a] = true;
                lead[a] = true;
            }
        } else if under.is_some() {
            keep[i] = true;
        }
        above.push(i);
    }
    (0..rows.len())
        .filter(|&i| keep[i])
        .map(|i| (i, lead[i]))
        .collect()
}

/// Completions for Scintilla's list: unique labels ignoring case, sorted,
/// without labels that cannot be typed as they are.
pub fn completion_list(completions: &Completions) -> Vec<&Completion> {
    let mut seen = std::collections::HashSet::new();
    let mut items: Vec<&Completion> = completions
        .items
        .iter()
        .filter(|c| !c.label.is_empty() && !c.label.contains(['\n', '\0', '\x1e']))
        .filter(|c| seen.insert(c.label.to_ascii_lowercase()))
        .collect();
    items.sort_by_key(|c| c.label.to_ascii_lowercase());
    items
}

/// Whether `path` is a copy of a bundled library source (`ieee`, `std`)
/// that go to definition wrote for the editor to open.
pub fn is_library_copy(path: &Path) -> bool {
    path.starts_with(std::env::temp_dir().join(format!("vfl-{}", env!("CARGO_PKG_VERSION"))))
}

/// Whether typing `.` just before byte `offset` should offer completions:
/// after a name or a closing parenthesis, in code, and not in a number.
pub fn completes_after_dot(text: &str, offset: usize) -> bool {
    let Some(before) = text.get(..offset).and_then(|t| t.strip_suffix('.')) else {
        return false;
    };
    let word_start = before
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
        .map_or(0, |i| i + 1);
    let word = &before[word_start..];
    let after_name = word.chars().next().is_some_and(|c| !c.is_ascii_digit());
    (after_name || before.ends_with(')')) && in_code(text, offset - 1)
}

/// Whether the character typed just before byte `offset` of a Verilog
/// buffer should offer completions: a `.` after a name, an index or a
/// call, or where a port is named (`(.`, `, .`); the second `:` of
/// `pkg::`; the backtick of a macro; the `$` of a system task. In code
/// only, and not in a number.
pub fn completes_in_verilog(text: &str, offset: usize) -> bool {
    let Some(before) = text.get(..offset) else {
        return false;
    };
    let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
    let (mut in_string, mut previous) = (false, ' ');
    for c in line.chars() {
        match c {
            '"' if previous != '\\' => in_string = !in_string,
            '/' if !in_string && previous == '/' => return false,
            _ => {}
        }
        previous = c;
    }
    if in_string {
        return false;
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    if let Some(head) = before.strip_suffix('.') {
        let name = &head[head.trim_end_matches(word).len()..];
        let after_name = name.chars().next().is_some_and(|c| !c.is_ascii_digit());
        return after_name || head.ends_with([')', ']']) || head.trim_end().ends_with(['(', ',']);
    }
    if let Some(head) = before.strip_suffix("::") {
        return head.ends_with(word);
    }
    before.ends_with('`') || before.strip_suffix('$').is_some_and(|h| !h.ends_with(word))
}

/// Whether byte `offset` is in code rather than in a comment, a string or
/// a character literal, judging from its line.
pub fn in_code(text: &str, offset: usize) -> bool {
    let Some(before) = text.get(..offset) else {
        return false;
    };
    let line = &before[before.rfind('\n').map_or(0, |i| i + 1)..];
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_string = false;
    while i < chars.len() {
        match chars[i] {
            '"' => in_string = !in_string,
            '-' if !in_string && chars.get(i + 1) == Some(&'-') => return false,
            // A character literal: `'x'`, but not the tick of `a'length`.
            '\'' if !in_string
                && chars.get(i + 2) == Some(&'\'')
                && !i
                    .checked_sub(1)
                    .and_then(|p| chars.get(p))
                    .is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == ')') =>
            {
                i += 2;
            }
            _ => {}
        }
        i += 1;
    }
    !in_string
}

/// The directory of the project `path` is in, which Verilog include
/// directories are relative to.
fn root_of(path: Option<&Path>) -> PathBuf {
    let dir = path.and_then(Path::parent).unwrap_or(Path::new("."));
    find_root(dir).dir
}

/// Whether a file name looks like Verilog or SystemVerilog, by the
/// extensions vfl reads as such unless configured otherwise.
pub fn is_verilog_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        vfl_config::VerilogConfig::default()
            .standard_for_extension(e)
            .is_some()
    })
}

/// Whether a file name looks like VHDL.
/// Whether `path` is an FPGA vendor file vfl lints: Quartus settings
/// (`.qsf`, `.qip`), SDC or XDC constraints, a Tcl script.
pub fn is_vendor_path(path: &Path) -> bool {
    vfl_lint::vendor::is_vendor_file(path)
}

pub fn is_vhdl_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["vhd", "vhdl", "vho", "vht"]
            .iter()
            .any(|v| e.eq_ignore_ascii_case(v))
    })
}

/// Whether saving `path` changes how projects load, so they need reloading.
pub fn is_project_file(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        matches!(
            n,
            "vfl.toml" | ".vfl.toml" | "vhdl_ls.toml" | ".vhdl_ls.toml"
        )
    }) || vfl_project::is_tool_file(path)
}

/// A buffer's bytes as text, and how to map offsets back.
///
/// Notepad++ buffers are UTF-8 or a single-byte code page. Single-byte
/// buffers are read as Latin-1, byte for byte, like `vfl` reads files.
pub struct BufferText {
    pub text: String,
    pub encoding: Encoding,
}

impl BufferText {
    pub fn new(bytes: &[u8], utf8: bool) -> BufferText {
        match (utf8, std::str::from_utf8(bytes)) {
            (true, Ok(text)) => BufferText {
                text: text.to_owned(),
                encoding: Encoding::Utf8,
            },
            _ => BufferText {
                text: bytes.iter().map(|&b| char::from(b)).collect(),
                encoding: Encoding::Latin1,
            },
        }
    }

    /// The byte offset into [`Self::text`] of a buffer position.
    pub fn offset(&self, position: usize) -> usize {
        match self.encoding {
            Encoding::Utf8 => position.min(self.text.len()),
            Encoding::Latin1 => self
                .text
                .char_indices()
                .nth(position)
                .map_or(self.text.len(), |(i, _)| i),
        }
    }

    /// How many bytes `text` takes in the buffer's encoding.
    pub fn encoded_len(&self, text: &str) -> usize {
        match self.encoding {
            Encoding::Utf8 => text.len(),
            Encoding::Latin1 => text.chars().count(),
        }
    }

    /// The buffer position of a byte offset into [`Self::text`].
    pub fn position(&self, offset: usize) -> usize {
        let offset = offset.min(self.text.len());
        match self.encoding {
            Encoding::Utf8 => offset,
            Encoding::Latin1 => self.text[..offset].chars().count(),
        }
    }

    /// Text in the buffer's encoding.
    pub fn encode(&self, text: &str) -> Vec<u8> {
        vfl_project::encode(text, self.encoding)
    }
}

/// A change to a buffer: replace positions `start..end` by `text`, in the
/// buffer's encoding.
#[derive(Debug, PartialEq, Eq)]
pub struct BufferEdit {
    pub start: usize,
    pub end: usize,
    pub text: Vec<u8>,
}

/// The edits turning the buffer's text into `new`, only where lines
/// changed, sorted. Applied from the last one up, they leave the rest of
/// the buffer, and so the caret and the view, in place.
pub fn buffer_edits(buffer: &BufferText, new: &str) -> Vec<BufferEdit> {
    let edits = vfl_fmt::minimal_edits(&buffer.text, new);
    let mut out = Vec::with_capacity(edits.len());
    // Positions counted incrementally: in Latin-1 a position is a character.
    let (mut offset, mut position) = (0, 0);
    let mut advance = |to: usize| {
        position += buffer.encoded_len(&buffer.text[offset..to]);
        offset = to;
        position
    };
    for edit in edits {
        let start = advance(edit.range.start);
        let end = advance(edit.range.end);
        out.push(BufferEdit {
            start,
            end,
            text: buffer.encode(&edit.text),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNUSED: &str = "\
entity e is
end entity;

architecture a of e is
  signal s : bit;
begin
end architecture;
";

    #[test]
    fn formats_unsaved_buffers() {
        let mut engine = Engine::default();
        let out = engine
            .format(None, "ENTITY e IS\nEND ENTITY;\n")
            .expect("formats");
        assert!(out.is_some_and(|t| t.contains("entity e is")));
        assert_eq!(engine.format(None, "entity e is\nend entity;\n"), Ok(None));
    }

    #[test]
    fn plugin_settings_override_the_config_file() {
        let dir = tempfile::tempdir().unwrap();
        if !vfl_config::config_chain(dir.path()).unwrap().is_empty() {
            return; // A stray config above the temporary directory.
        }
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        let path = dir.path().join("e.vhd");
        std::fs::write(&path, UNUSED).unwrap();
        let mut engine = Engine::default();
        let unused = |out: &LintOutput| out.findings.iter().any(|f| f.rule == "sema/unused-signal");
        assert!(unused(&engine.lint(Some(&path), UNUSED)));

        let none = toml::Table::new();
        assert!(editor_config(None, None, &none).is_empty());
        engine.set_defaults(editor_config(
            Some(Preset::None),
            Some(Style::Classic),
            &none,
        ));
        assert!(!unused(&engine.lint(Some(&path), UNUSED)));
        let formatted = engine.format(Some(&path), UNUSED).unwrap().unwrap();
        assert!(formatted.starts_with("ENTITY e IS"), "{formatted}");
        let unsaved = engine.format(None, UNUSED).unwrap().unwrap();
        assert!(unsaved.starts_with("ENTITY e IS"), "{unsaved}");

        let generated = engine.project_config(Some(&path), UNUSED).unwrap();
        assert_eq!(generated.path, dir.path().join("vfl.toml"));
        assert!(!generated.exists);
        assert!(generated.text.contains("preset = \"none\""));
        assert!(engine.project_config(None, UNUSED).is_err());

        // The settings win over a config file, for the keys they set.
        std::fs::write(&generated.path, "[lint]\npreset = \"recommended\"\n").unwrap();
        engine.reload();
        assert!(!unused(&engine.lint(Some(&path), UNUSED)));
        engine.set_defaults(editor_config(None, Some(Style::Classic), &none));
        assert!(unused(&engine.lint(Some(&path), UNUSED)));
        // Any key of the user's settings file, nested ones included.
        let mine = crate::overrides::parse(
            "[lint]\npreset = \"none\"\n[format]\nkeyword_case = \"upper\"\nalign.port_colon = false\n",
        )
        .unwrap();
        engine.set_defaults(editor_config(None, None, &mine));
        assert!(!unused(&engine.lint(Some(&path), UNUSED)));
        let formatted = engine.format(Some(&path), UNUSED).unwrap().unwrap();
        assert!(formatted.starts_with("ENTITY e IS"), "{formatted}");
        // The menu's preset wins over the file's.
        let both = editor_config(Some(Preset::Recommended), None, &mine);
        assert_eq!(both["lint"]["preset"].as_str(), Some("recommended"));
        assert_eq!(both["format"]["keyword_case"].as_str(), Some("upper"));
        engine.set_defaults(editor_config(None, None, &none));
        assert_eq!(
            engine.format(Some(&path), "entity e is\nend entity;\n"),
            Ok(None)
        );
    }

    #[test]
    fn verilog_buffers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("top.sv");
        // Names only by default: left alone.
        let mut engine = Engine::default();
        assert_eq!(
            engine.format(Some(&path), "module top;assign a=b;endmodule\n"),
            Ok(None)
        );
        let text = "module top;\n  assign a = ;\nendmodule\n";
        assert!(engine.lint(Some(&path), text).findings.is_empty());
        std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
        let mut engine = Engine::default();
        let out = engine
            .format(Some(&path), "module top;assign a=b;endmodule\n")
            .expect("formats");
        assert_eq!(
            out.as_deref(),
            Some("module top;\n    assign a = b;\nendmodule\n")
        );
        let text = "module top;\n  assign a = ;\nendmodule\n";
        let output = engine.lint(Some(&path), text);
        let findings = output.findings;
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].rule, "syntax/error");
        assert_eq!(&text[..findings[0].start].matches('\n').count(), &1);
        let outline = engine.outline(Some(&path), "module top(input a);\nendmodule\n");
        let names: Vec<&str> = outline.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["top", "a"]);
    }

    /// **My Verilog mode** turns Verilog on without a `vfl.toml`, and wins
    /// over the one there is.
    #[test]
    fn my_verilog_mode_is_over_the_project() {
        use crate::overrides::with_verilog_mode;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("top.sv");
        let text = "module top;assign a=b;endmodule\n";
        let mine = |mode| with_verilog_mode(toml::Table::new(), Some(mode)).unwrap();
        let mut engine = Engine::default();
        assert_eq!(engine.format(Some(&path), text), Ok(None));
        engine.set_defaults(editor_config(None, None, &mine("full")));
        let formatted = engine.format(Some(&path), text).expect("formats");
        assert_eq!(
            formatted.as_deref(),
            Some("module top;\n    assign a = b;\nendmodule\n")
        );
        let output = engine.lint(Some(&path), "module top;\n  assign a = ;\nendmodule\n");
        assert_eq!(output.findings.len(), 1, "{:?}", output.findings);
        std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
        let mut engine = Engine::default();
        engine.set_defaults(editor_config(None, None, &mine("names")));
        assert_eq!(engine.format(Some(&path), text), Ok(None));
    }

    /// The commands that resolve a name answer in a Verilog buffer as in a
    /// VHDL one, which is why the plugin asks by itself there too: only
    /// those of `parity::VHDL_ONLY` find nothing.
    #[test]
    fn the_commands_answer_in_a_verilog_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
        let path = dir.path().join("top.sv");
        let text = "\
module sub (input logic a, output logic y);
  assign y = a;
endmodule
module top (input logic clk, input logic [3:0] d, output logic [3:0] q);
  logic [3:0] r;
  logic w;
  function automatic logic f(input logic x);
    return x;
  endfunction
  always_ff @(posedge clk) r <= d;
  assign q = r;
  sub u (.a(f(clk)), .y(w));
endmodule
";
        let mut engine = Engine::default();
        let p = Some(path.as_path());
        let at = |needle: &str| text.find(needle).unwrap();
        assert!(!engine.outline(p, text).is_empty());
        assert!(!engine.name_colors(p, text).is_empty());

        // Show type, the go-to commands, the references and the rename.
        let hover = engine.hover(p, text, at("r <= d")).unwrap();
        assert!(hover.markdown.starts_with("variable `r`"), "{hover:?}");
        let line = |locations: Vec<Location>| locations.iter().map(|l| l.line).collect::<Vec<_>>();
        assert_eq!(line(engine.definition(p, text, at("r <= d"))), [5]);
        assert_eq!(line(engine.implementation(p, text, at("sub u"))), [1]);
        assert_eq!(line(engine.type_definition(p, text, at("u (.a"))), [1]);
        assert_eq!(line(engine.references(p, text, at("r <= d"))), [5, 10, 11]);
        assert_eq!(engine.highlights(p, text, at("r <= d")).len(), 3);
        assert_eq!(
            engine.prepare_rename(p, text, at("r <= d")),
            Ok(at("r <= d")..at("r <= d") + 1)
        );
        assert_eq!(
            engine.expand_selection(p, text, at("r <= d")..at("r <= d")),
            Some(at("r <= d")..at("r <= d") + 1)
        );
        let found = engine.project_symbols(p, text, "sub");
        assert_eq!(found.len(), 1, "{found:?}");

        // Complete word: the names of the module, and the ports an
        // instance has left.
        let completions = engine.completion(p, text, at("r <= d") + 1).unwrap();
        assert_eq!(completions.start, at("r <= d"));
        let labels: Vec<&str> = completions.items.iter().map(|c| c.label.as_str()).collect();
        for label in ["r", "clk", "f", "sub", "always_ff"] {
            assert!(labels.contains(&label), "{label} missing");
        }
        let typed = text.replace(".y(w)", ".");
        let completions = engine.completion(p, &typed, typed.find(".)").unwrap() + 1);
        let ports = completions.unwrap().items;
        assert_eq!(ports.len(), 1, "{ports:?}");
        assert_eq!(
            (
                ports[0].label.as_str(),
                ports[0].kind,
                ports[0].detail.as_str()
            ),
            (
                "y",
                vfl_lsp::editor::CompletionKind::Field,
                "output logic y"
            )
        );

        // Show parameters: of a call, and of the instance around it.
        let help = engine.signature_help(p, text, at("clk)), .y")).unwrap();
        let (tip, highlight) = signature_tip(&help);
        assert_eq!(tip, "function logic f(input logic x)");
        assert_eq!(highlight.map(|h| &tip[h]), Some("input logic x"));
        let help = engine.signature_help(p, text, at("w));")).unwrap();
        let (tip, highlight) = signature_tip(&help);
        assert_eq!(tip, "module sub (input logic a, output logic y)");
        assert_eq!(highlight.map(|h| &tip[h]), Some("output logic y"));

        // Show call hierarchy: of a function, and of a module.
        let calls = engine.call_hierarchy(p, text, at("f(clk)"));
        let shown = |calls: &[Call]| -> Vec<(bool, String, String, usize)> {
            let call = |c: &Call| (c.incoming, c.name.clone(), c.detail.clone(), c.count);
            calls.iter().map(call).collect()
        };
        assert_eq!(shown(&calls), [(true, "top".into(), "module".into(), 1)]);
        assert_eq!(calls[0].location.line, 12);
        let calls = engine.call_hierarchy(p, text, at("sub u"));
        assert_eq!(shown(&calls), [(true, "top".into(), "module".into(), 1)]);
        let calls = engine.call_hierarchy(p, text, at("top (input"));
        assert_eq!(shown(&calls), [(false, "sub".into(), "module".into(), 1)]);

        // Show design hierarchy: modules are tops and nodes.
        let tree = engine.hierarchy(p, text, None);
        let rows = hierarchy_rows(&tree);
        let lines: Vec<(usize, &str, bool)> = (rows.iter())
            .map(|r| (r.depth, r.label.as_str(), r.module))
            .collect();
        assert_eq!(lines, [(0, "top", true), (1, "u : sub", true)]);
        assert_eq!(rows[1].unit.as_deref(), Some("work.sub"));
        assert_eq!(rows[1].icon, crate::icons::Icon::ModuleInstance);

        // The commands for VHDL only find nothing.
        for o in 0..text.len() {
            assert!(engine.fixtures(p, text, o..o).is_empty(), "{o}");
        }
        // Nor does any without `mode = "full"`.
        std::fs::write(dir.path().join("vfl.toml"), "").unwrap();
        let mut engine = Engine::default();
        assert!(engine.completion(p, text, at("r <= d") + 1).is_none());
        assert!(engine.signature_help(p, text, at("w));")).is_none());
        assert!(engine.call_hierarchy(p, text, at("sub u")).is_empty());
    }

    #[test]
    fn completes_where_verilog_names_follow() {
        let ok = |text: &str| completes_in_verilog(text, text.len());
        // After a name, an index or a call, and where a port is named.
        assert!(ok("assign x = bus."));
        assert!(ok("assign x = mem[0]."));
        assert!(ok("sub u (."));
        assert!(ok("sub u (.a(a), ."));
        assert!(ok("sub u (.a(a),\n  ."));
        // After the two colons of a package, a backtick and a `$`.
        assert!(ok("assign x = pkg::"));
        assert!(!ok("assign x = c ? a :"));
        assert!(!ok("begin : blk ::"));
        assert!(ok("assign x = `"));
        assert!(ok("initial $"));
        // Not in a number, a comment or a string.
        assert!(!ok("x = 1."));
        assert!(!ok("// see bus."));
        assert!(!ok("$display(\"bus."));
        assert!(!ok("x = + ."));
    }

    #[test]
    fn formats_a_selection() {
        let mut engine = Engine::default();
        let text = "ENTITY e IS\nEND ENTITY;\nENTITY f IS\nEND ENTITY;\n";
        assert_eq!(
            engine.format_range(None, text, 0..3),
            Ok(Some(
                "entity e is\nEND ENTITY;\nENTITY f IS\nEND ENTITY;\n".into()
            ))
        );
        assert_eq!(
            engine.format_range(None, "entity e is\nend;\n", 0..0),
            Ok(None)
        );
    }

    #[test]
    fn formats_the_line_just_typed() {
        let mut engine = Engine::default();
        let text = "entity e is\nend;\narchitecture a of e is\nbegin\nx<=y;\nend;\n";
        let cursor = text.find("y;").unwrap() + 2;
        assert_eq!(
            engine.format_typed(None, text, cursor, ';'),
            Some("entity e is\nend;\narchitecture a of e is\nbegin\n    x <= y;\nend;\n".into())
        );
        let text = "entity e is\nend;\narchitecture a of e is\nbegin\nx<=y;\n  \nend;\n";
        let cursor = text.find("  \n").unwrap() + 2;
        assert_eq!(
            engine.format_typed(None, text, cursor, '\n'),
            Some(
                "entity e is\nend;\narchitecture a of e is\nbegin\n    x <= y;\n  \nend;\n".into()
            )
        );
        assert_eq!(engine.format_typed(None, text, cursor, 'x'), None);
    }

    #[test]
    fn reports_syntax_errors_when_formatting() {
        let mut engine = Engine::default();
        let err = engine
            .format(None, "entity e is\nend;\nfoo bar;\n")
            .unwrap_err();
        assert!(err.message.starts_with("syntax error"), "{}", err.message);
        assert!(err.offset.is_some());
    }

    #[test]
    fn lints_unsaved_buffers() {
        let mut engine = Engine::default();
        let output = engine.lint(None, UNUSED);
        let unused = output
            .findings
            .iter()
            .find(|f| f.rule == "sema/unused-signal")
            .expect("unused signal reported");
        assert_eq!(&UNUSED[unused.start..unused.end], "s");
        assert_eq!(unused.severity, Severity::Warning);
    }

    /// A `.qsf` is linted with the ports of its project, and never read as
    /// VHDL.
    #[test]
    fn lints_vendor_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("vfl.toml"), "").unwrap();
        std::fs::write(
            root.join("top.vhd"),
            "entity top is\n  port (clk : in bit);\nend entity;\n",
        )
        .unwrap();
        let qsf = root.join("top.qsf");
        let text =
            "set_location_assignment PIN_A1 -to clk\nset_location_assignment PIN_A2 -to rst\n";
        let output = engine_lint(&qsf, text);
        let rules: Vec<&str> = output.findings.iter().map(|f| f.rule).collect();
        assert_eq!(rules, ["vendor/unknown-port"]);
        assert_eq!(
            &text[output.findings[0].start..output.findings[0].end],
            "rst"
        );
        assert!(engine_hover(&qsf, text).is_none());
    }

    fn engine_lint(path: &Path, text: &str) -> LintOutput {
        Engine::default().lint(Some(path), text)
    }

    fn engine_hover(path: &Path, text: &str) -> Option<HoverInfo> {
        let mut engine = Engine::default();
        engine.lint(Some(path), text);
        engine.hover(Some(path), text, 30)
    }

    #[test]
    fn lints_buffers_within_their_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("vfl.toml"), "").unwrap();
        std::fs::write(
            root.join("pkg.vhd"),
            "package pkg is\n  constant c : integer := 1;\nend package;\n",
        )
        .unwrap();
        let top = root.join("top.vhd");
        let text = "\
use work.pkg.all;
entity top is
end entity;
architecture a of top is
  signal s : integer := c;
begin
  s <= d;
end architecture;
";
        std::fs::write(&top, "").unwrap();
        let mut engine = Engine::default();
        let output = engine.lint(Some(&top), text);
        let messages: Vec<&str> = output.findings.iter().map(|f| f.message.as_str()).collect();
        // `c` resolves through the package on disk; `d` does not exist.
        assert!(messages.iter().all(|m| !m.contains("`c`")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("`d`")), "{messages:?}");

        // Editing the package in the editor is seen by the next lint.
        let pkg = root.join("pkg.vhd");
        engine.lint(
            Some(&pkg),
            "package pkg is\n  constant d : integer := 1;\nend package;\n",
        );
        let output = engine.lint(Some(&top), text);
        let messages: Vec<&str> = output.findings.iter().map(|f| f.message.as_str()).collect();
        assert!(messages.iter().any(|m| m.contains("`c`")), "{messages:?}");

        // Closing it without saving goes back to the file on disk.
        engine.forget(&pkg);
        let output = engine.lint(Some(&top), text);
        let messages: Vec<&str> = output.findings.iter().map(|f| f.message.as_str()).collect();
        assert!(messages.iter().all(|m| !m.contains("`c`")), "{messages:?}");
    }

    #[test]
    fn files_outside_the_project_leave_it_when_closed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("vfl.toml"),
            "[project]\nexclude = [\"scratch.vhd\"]\n",
        )
        .unwrap();
        let outside = root.join("scratch.vhd");
        let mut engine = Engine::default();
        engine.lint(Some(&outside), UNUSED);
        engine.forget(&outside);
        let world = engine.worlds.values().next().unwrap();
        assert!(world.project.file_index(&outside).is_none());
    }

    const TYPES: &str = "\
entity e is
end entity;

architecture a of e is
  type rec is record
    valid : bit;
    count : integer;
  end record;
  signal r : rec;
  function scale(x : integer; factor : integer := 2) return integer is
  begin
    return x * factor;
  end function;
  signal n : integer;
begin
  n <= scale(r.count, 3);
end architecture;
";

    fn at(text: &str, needle: &str) -> usize {
        text.find(needle).expect("needle in text")
    }

    #[test]
    fn hovers_show_types() {
        let mut engine = Engine::default();
        let offset = at(TYPES, "r.count");
        let hover = engine.hover(None, TYPES, offset).expect("hover over r");
        assert_eq!(&TYPES[hover.range.clone()], "r");
        let text = plain_text(&hover.markdown);
        assert!(text.contains("type rec"), "{text}");
        assert!(text.contains("count : integer"), "{text}");
        assert!(!text.contains('`'), "{text}");

        // A record element has no declaration but still has a type.
        let hover = engine
            .hover(None, TYPES, at(TYPES, "count, 3"))
            .expect("hover over the element");
        assert!(plain_text(&hover.markdown).contains("element count of rec"));
    }

    #[test]
    fn colors_names_by_meaning() {
        let mut engine = Engine::default();
        let colors: Vec<(&str, NameColor)> = engine
            .name_colors(None, TYPES)
            .into_iter()
            .map(|(range, color)| (&TYPES[range], color))
            .collect();
        for expected in [
            ("rec", NameColor::Type),
            ("r", NameColor::Signal),
            ("scale", NameColor::Subprogram),
            ("x", NameColor::Variable),
            ("integer", NameColor::Type),
            ("n", NameColor::Signal),
        ] {
            assert!(colors.contains(&expected), "{expected:?} in {colors:?}");
        }
        // Units and labels keep the lexer's colors.
        assert!(!colors.iter().any(|(name, _)| *name == "e" || *name == "a"));
    }

    #[test]
    fn colors_ports_by_mode() {
        const PORTS: &str = "\
entity e is
  port (clk : in bit; q : out bit; d : inout bit; b : buffer bit);
end entity;

architecture a of e is
begin
  q <= clk;
end architecture;
";
        let mut engine = Engine::default();
        let colors: Vec<(&str, NameColor)> = engine
            .name_colors(None, PORTS)
            .into_iter()
            .map(|(range, color)| (&PORTS[range], color))
            .collect();
        for expected in [
            ("clk", NameColor::PortIn),
            ("q", NameColor::PortOut),
            ("d", NameColor::PortInout),
            ("b", NameColor::PortInout),
        ] {
            assert!(colors.contains(&expected), "{expected:?} in {colors:?}");
        }
        // Uses are colored like the declaration.
        assert_eq!(
            colors
                .iter()
                .filter(|c| **c == ("clk", NameColor::PortIn))
                .count(),
            2,
            "{colors:?}"
        );
    }

    #[test]
    fn shows_parameters_of_calls() {
        let mut engine = Engine::default();
        let offset = at(TYPES, ", 3") + 2;
        let help = engine
            .signature_help(None, TYPES, offset)
            .expect("signature help");
        let (tip, highlight) = signature_tip(&help);
        assert!(tip.starts_with("function scale("), "{tip}");
        assert_eq!(
            &tip[highlight.expect("a parameter")],
            "factor : in integer := 2"
        );
    }

    #[test]
    fn completes_record_elements() {
        let mut engine = Engine::default();
        let text = TYPES.replace("scale(r.count, 3)", "scale(r.co");
        let offset = at(&text, "r.co") + 4;
        let completions = engine.completion(None, &text, offset).expect("completions");
        assert_eq!(&text[completions.start..offset], "co");
        let labels: Vec<&str> = completion_list(&completions)
            .iter()
            .map(|c| c.label.as_str())
            .collect();
        assert_eq!(labels, ["count", "valid"]);

        // Elsewhere: what is visible, and keywords.
        let offset = at(TYPES, "n <=");
        let completions = engine.completion(None, TYPES, offset).unwrap();
        let labels: Vec<&str> = completion_list(&completions)
            .iter()
            .map(|c| c.label.as_str())
            .collect();
        for label in ["scale", "r", "rec", "process", "integer"] {
            assert!(labels.contains(&label), "{label} missing");
        }
    }

    #[test]
    fn completes_only_after_names_in_code() {
        let ok = |text: &str| completes_after_dot(text, text.len());
        assert!(ok("x <= r."));
        assert!(ok("use ieee."));
        assert!(ok("x <= a(1)."));
        assert!(!ok("x := 1."));
        assert!(!ok("-- see r."));
        assert!(!ok("report \"r."));
        assert!(!ok("x <= ."));
        assert!(ok("x <= '1' when r."));
        assert!(ok("x <= a'length + r."));
    }

    /// A project with a package and a top level using it.
    fn project() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("vfl.toml"), "").unwrap();
        let pkg = root.join("pkg.vhd");
        std::fs::write(
            &pkg,
            "package pkg is\n  constant width : integer := 8;\nend package;\n",
        )
        .unwrap();
        let top = root.join("top.vhd");
        std::fs::write(&top, TOP).unwrap();
        (dir, pkg, top)
    }

    const TOP: &str = "\
use work.pkg.all;
entity top is
end entity;
architecture a of top is
  signal n : integer;
  signal m : integer;
begin
  n <= width;
  m <= n + width;
end architecture;
";

    #[test]
    fn goes_to_definitions_and_references() {
        let (_dir, pkg, top) = project();
        let mut engine = Engine::default();
        let found = engine.definition(Some(&top), TOP, at(TOP, "width;"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, pkg);
        assert_eq!(found[0].line, 2);
        assert_eq!(found[0].line_text, "constant width : integer := 8;");

        let refs = engine.references(Some(&top), TOP, at(TOP, "width;"));
        let places: Vec<(&Path, u32)> = refs.iter().map(|l| (l.path.as_path(), l.line)).collect();
        assert_eq!(
            places,
            [(pkg.as_path(), 2), (top.as_path(), 8), (top.as_path(), 9)]
        );

        // `n` is written on line 8 and read on line 9.
        let uses = engine.highlights(Some(&top), TOP, at(TOP, "n <="));
        let kinds: Vec<Use> = uses.iter().map(|(_, u)| *u).collect();
        assert_eq!(kinds, [Use::Other, Use::Write, Use::Read]);
        assert!(uses.iter().all(|(r, _)| &TOP[r.clone()] == "n"));
    }

    #[test]
    fn lists_the_problems_of_the_project() {
        let (_dir, pkg, top) = project();
        let other = top.with_file_name("other.vhd");
        std::fs::write(&other, "entity other is\nend entity;\narchitecture a of other is\n  signal s : bit;\nbegin\nend;\n").unwrap();
        let mut engine = Engine::default();
        // The edited buffer counts, not the file on disk.
        let text = TOP.replace("m <= n + width;", "m <= n + wid;");
        let problems = engine.project_problems(Some(&top), &text);
        let found: Vec<(&Path, u32, &str)> = problems
            .iter()
            .map(|p| (p.location.path.as_path(), p.location.line, p.rule))
            .collect();
        assert!(
            found.contains(&(other.as_path(), 4, "sema/unused-signal")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|(path, line, _)| *path == top.as_path() && *line == 9),
            "{found:?}"
        );
        assert!(
            !found.iter().any(|(path, _, _)| *path == pkg.as_path()),
            "{found:?}"
        );
        assert!(
            found
                .windows(2)
                .all(|w| (w[0].0, w[0].1) <= (w[1].0, w[1].1))
        );
    }

    #[test]
    fn lists_symbols() {
        let (_dir, _pkg, top) = project();
        let mut engine = Engine::default();
        let outline: Vec<(String, usize)> = engine
            .outline(Some(&top), TOP)
            .into_iter()
            .map(|s| (s.name, s.depth))
            .collect();
        assert_eq!(
            outline,
            [
                ("top".to_owned(), 0),
                ("a".to_owned(), 0),
                ("n".to_owned(), 1),
                ("m".to_owned(), 1)
            ]
        );
        let found = engine.project_symbols(Some(&top), TOP, "WID");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "width");
        assert_eq!(found[0].container.as_deref(), Some("pkg"));
    }

    #[test]
    fn generates_from_entities() {
        let (_dir, _pkg, top) = project();
        let mut engine = Engine::default();
        let found = engine.entities(Some(&top), TOP);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].qualified(), "work.top");
        let instance = engine
            .generate(Some(&top), TOP, Kind::Instance, "top")
            .unwrap();
        assert_eq!(instance.text, "u_top : entity work.top;\n");
        assert_eq!(instance.path, None);
        let testbench = engine
            .generate(Some(&top), TOP, Kind::Testbench, "work.top")
            .unwrap();
        assert!(testbench.text.contains("dut : top;"));
        assert_eq!(testbench.path, Some(top.with_file_name("top_tb.vhd")));
        assert!(
            engine
                .generate(Some(&top), TOP, Kind::Component, "nope")
                .is_err()
        );
        // In a Verilog buffer, the instantiation is a Verilog one.
        let user = top.with_file_name("user.sv");
        let text = "module user;\nendmodule\n";
        std::fs::write(&user, text).unwrap();
        let instance = engine
            .generate(Some(&user), text, Kind::Instance, "top")
            .unwrap();
        assert_eq!(instance.text, "top u_top ();\n");
        let found = engine.entities(Some(&user), text);
        let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["top", "user"]);
        // And an instantiation of a module in a VHDL buffer a VHDL one.
        let instance = engine
            .generate(Some(&top), TOP, Kind::Instance, "user")
            .unwrap();
        assert_eq!(instance.text, "u_user : entity work.user;\n");
    }

    #[test]
    fn lists_the_design_hierarchy() {
        let (_dir, _pkg, top) = project();
        let leaf = top.with_file_name("leaf.vhd");
        std::fs::write(
            &leaf,
            "entity leaf is\nend entity;\narchitecture rtl of leaf is\nbegin\nend architecture;\n",
        )
        .unwrap();
        let mut engine = Engine::default();
        // The unsaved buffer counts.
        let text = TOP.replace(
            "  n <= width;\n",
            "  n <= width;\n  gen : for i in 0 to 1 generate\n    u_leaf : entity work.leaf;\n  end generate;\n  u_gone : entity work.gone;\n",
        );
        let tree = engine.hierarchy(Some(&top), &text, None);
        let rows = hierarchy_rows(&tree);
        let labels: Vec<(usize, &str)> = rows.iter().map(|r| (r.depth, r.label.as_str())).collect();
        assert_eq!(
            labels,
            [
                (0, "top (a)  [testbench]"),
                (1, "gen  [for i in 0 to 1]"),
                (2, "u_leaf : leaf (rtl)"),
                (1, "u_gone : gone  [not found]"),
            ]
        );
        // A search keeps the matches, the rows above them, expanded, and
        // the rows below them.
        assert_eq!(
            search_rows(&rows, "LEAF"),
            [(0, true), (1, true), (2, false)]
        );
        assert_eq!(
            search_rows(&rows, "gen"),
            [(0, true), (1, false), (2, false)]
        );
        assert_eq!(
            search_rows(&rows, "rtl)"),
            [(0, true), (1, true), (2, false)]
        );
        assert!(search_rows(&rows, "nothing").is_empty());
        assert_eq!(search_rows(&rows, "").len(), rows.len());
        let place = rows[2].place.as_ref().unwrap();
        assert_eq!((place.path.as_path(), place.line), (top.as_path(), 10));
        assert_eq!(&text[place.range.clone()], "u_leaf");
        // Go to entity / architecture, and the name to set as top.
        let leaf_row = &rows[2];
        assert_eq!(leaf_row.unit.as_deref(), Some("work.leaf"));
        assert_eq!(leaf_row.entity.as_ref().unwrap().path, leaf);
        assert_eq!(leaf_row.architecture.as_ref().unwrap().line, 3);
        assert!(rows[3].unit.is_none() && rows[3].entity.is_none());
        use crate::icons::Icon;
        let icons: Vec<Icon> = rows.iter().map(|r| r.icon).collect();
        assert_eq!(
            icons,
            [
                Icon::Testbench,
                Icon::Generate,
                Icon::EntityInstance,
                Icon::NotFound
            ]
        );
        // Focus on the caret: in the instance's statement, else the unit
        // of the file.
        let in_leaf = at(&text, "entity work.leaf");
        assert_eq!(row_at(&rows, &top, in_leaf), Some(2));
        let in_gone = at(&text, "work.gone");
        assert_eq!(row_at(&rows, &top, in_gone), Some(3));
        assert_eq!(row_at(&rows, &top, at(&text, "n <= width")), Some(0));
        assert_eq!(row_at(&rows, &leaf, 40), Some(2));
        assert_eq!(row_at(&rows, Path::new("/elsewhere.vhd"), 0), None);
        // From a top.
        let tree = engine.hierarchy(Some(&top), &text, Some("work.leaf".into()));
        let rows = hierarchy_rows(&tree);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "leaf (rtl)  [testbench]");
    }

    #[test]
    fn each_project_has_its_own_hierarchy() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for name in ["alpha", "beta"] {
            let root = dir.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("vfl.toml"), "").unwrap();
            let file = root.join(format!("{name}.vhd"));
            let text = format!("entity {name} is\nend entity;\n");
            std::fs::write(&file, &text).unwrap();
            files.push((root, file, text));
        }
        let mut engine = Engine::default();
        for (root, file, text) in &files {
            assert_eq!(Engine::project_of(Some(file)).as_ref(), Some(root));
            let rows = hierarchy_rows(&engine.hierarchy(Some(file), text, None));
            let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
            let name = root.file_name().unwrap().to_str().unwrap();
            assert_eq!(labels, [format!("{name}  [testbench]")]);
        }
        assert_eq!(Engine::project_of(None), None);
    }

    #[test]
    fn renames_across_files() {
        let (_dir, pkg, top) = project();
        let mut engine = Engine::default();
        let offset = at(TOP, "width;");
        assert_eq!(
            engine.prepare_rename(Some(&top), TOP, offset),
            Ok(offset..offset + 5)
        );
        let edits = engine.rename(Some(&top), TOP, offset, "bits").unwrap();
        let files: Vec<(&Path, usize)> = edits
            .iter()
            .map(|e| (e.path.as_path(), e.edits.len()))
            .collect();
        assert_eq!(files, [(pkg.as_path(), 1), (top.as_path(), 2)]);
        assert!(engine.rename(Some(&top), TOP, offset, "2bits").is_err());
        assert!(
            engine
                .prepare_rename(Some(&top), TOP, at(TOP, "integer"))
                .is_err()
        );
    }

    #[test]
    fn fixes_problems() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(
            root.join("vfl.toml"),
            "[lint.rules]\n\"style/trailing-whitespace\" = \"warn\"\n",
        )
        .unwrap();
        let path = root.join("e.vhd");
        let text = "entity e is   \nend entity;\n";
        std::fs::write(&path, text).unwrap();
        let mut engine = Engine::default();
        let all = engine.quick_fixes(Some(&path), text, 11, 11);
        let fixes: Vec<_> = all.iter().filter(|f| !f.silences).collect();
        assert_eq!(fixes.len(), 1, "{fixes:?}");
        assert_eq!(
            all.iter()
                .filter(|f| f.silences)
                .map(|f| f.title.as_str())
                .collect::<Vec<_>>(),
            [
                "Ignore `style/trailing-whitespace` on this line",
                "Ignore `style/trailing-whitespace` in this file"
            ]
        );
        assert_eq!(fixes[0].title, "Remove trailing whitespace");
        assert_eq!(fixes[0].edits, [(11..14, String::new())]);
        let (fixed, count) = engine.fix_all(Some(&path), text).expect("a fix");
        assert_eq!((fixed.as_str(), count), ("entity e is\nend entity;\n", 1));
        assert!(engine.fix_all(Some(&path), &fixed).is_none());
    }

    #[test]
    fn notices_changes_on_disk() {
        let (_dir, pkg, top) = project();
        let mut engine = Engine::default();
        let unresolved = |e: &mut Engine| {
            e.lint(Some(&top), TOP)
                .findings
                .iter()
                .any(|f| f.message.contains("`width`"))
        };
        assert!(!unresolved(&mut engine));
        assert!(!engine.rescan());
        // Make sure the modification time moves on coarse file systems.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(&pkg, "package pkg is\nend package;\n").unwrap();
        assert!(engine.rescan());
        assert!(unresolved(&mut engine));
        assert_eq!(
            engine.analyzed_text(&pkg),
            Some("package pkg is\nend package;\n")
        );
    }

    #[test]
    fn markdown_becomes_plain_text() {
        let text = plain_text(
            "signal `s` in `work.e`\n\ntype `bit`\n\n```vhdl\nsignal s : bit;\n```\n\n---\n\nlibrary `ieee`",
        );
        assert_eq!(
            text,
            "signal s in work.e\ntype bit\nsignal s : bit;\n\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\nlibrary ieee"
        );
    }

    #[test]
    fn maps_latin1_offsets() {
        let buffer = BufferText::new(b"-- caf\xe9\nx", false);
        assert_eq!(buffer.text, "-- caf\u{e9}\nx");
        let x = buffer.text.find('x').unwrap();
        assert_eq!(buffer.position(x), 8);
        assert_eq!(buffer.encode("\u{e9}"), vec![0xe9]);

        assert_eq!(buffer.offset(8), x);
        assert_eq!(buffer.encoded_len("caf\u{e9}"), 4);

        let buffer = BufferText::new("é x".as_bytes(), true);
        assert_eq!(buffer.position(3), 3);
        assert_eq!(buffer.offset(3), 3);
    }

    #[test]
    fn edits_only_the_changed_lines() {
        let buffer = BufferText::new(b"a;\n\n\nx;\nb  :=1;\nc;\n", true);
        let edits = buffer_edits(&buffer, "a;\n\nx;\nb := 1;\nc;\n");
        let text = |t: &str| t.as_bytes().to_vec();
        assert_eq!(
            edits,
            [
                BufferEdit {
                    start: 4,
                    end: 5,
                    text: text("")
                },
                BufferEdit {
                    start: 10,
                    end: 13,
                    text: text(":= ")
                },
            ]
        );
        // Latin-1 positions count characters, not UTF-8 bytes.
        let buffer = BufferText::new(b"-- caf\xe9\nx  ;\n", false);
        let edits = buffer_edits(&buffer, "-- caf\u{e9}\nx;\n");
        assert_eq!(
            edits,
            [BufferEdit {
                start: 9,
                end: 11,
                text: text("")
            }]
        );
        assert!(buffer_edits(&buffer, &buffer.text.clone()).is_empty());
    }

    #[test]
    fn recognizes_vhdl_files() {
        assert!(is_vhdl_path(Path::new("a/top.VHD")));
        assert!(is_vhdl_path(Path::new("tb.vhdl")));
        assert!(!is_vhdl_path(Path::new("top.v")));
        assert!(is_verilog_path(Path::new("top.v")));
        assert!(is_verilog_path(Path::new("pkg.SV")));
        assert!(!is_verilog_path(Path::new("top.vhd")));
        assert!(is_project_file(Path::new("x/vfl.toml")));
        assert!(is_project_file(Path::new("x/sim/run.py")));
    }

    #[test]
    fn verilog_files_are_those_of_the_configured_extensions() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| dir.path().join(name);
        let mut engine = Engine::default();
        assert!(engine.is_verilog(&file("top.sv")));
        assert!(!engine.is_verilog(&file("top.vp")));
        std::fs::write(
            file("vfl.toml"),
            "[verilog]\nextensions = [\"v\", \"vp\"]\n",
        )
        .unwrap();
        engine.reload();
        assert!(engine.is_verilog(&file("top.vp")));
        assert!(engine.is_verilog(&file("top.sv")));
        assert!(!engine.is_verilog(&file("defs.vh")));
        // The plugin's settings are over the config file's.
        let settings: toml::Table =
            toml::from_str("[verilog]\nsv_extensions = [\"svp\"]\n").unwrap();
        engine.set_defaults(settings);
        assert!(engine.is_verilog(&file("top.svp")));
        assert!(!engine.is_verilog(&file("top.sv")));
        // A buffer that is not saved anywhere: the usual extensions.
        assert!(engine.is_verilog(Path::new("new.sv")));
    }
}
