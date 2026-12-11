//! The Verilog and SystemVerilog files of a project: parsed with the
//! `[verilog]` settings and summarized, so that VHDL can instantiate their
//! modules.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use vfl_config::{Config, VerilogStandard};
use vfl_sema::{ForeignInstance, ForeignModule, ForeignObject, Mode};
use vfl_verilog_syntax::summary::{self, Bind, Direction, Module};

use crate::load::{Encoding, decode};
use crate::summary::{FileSummary, UnitKind, UnitRef, UnitSummary};

/// A parsed Verilog or SystemVerilog file.
#[derive(Debug, Clone)]
pub struct VerilogFile {
    pub path: PathBuf,
    pub text: Arc<str>,
    pub encoding: Encoding,
    pub parse: vfl_verilog_syntax::Parse,
    /// Its modules; shared, so that an analysis can tell an unchanged file
    /// by pointer.
    pub modules: Arc<[Module]>,
    /// The instances it binds to modules of other files.
    pub binds: Vec<Bind>,
    /// Its modules as design units, and the modules it instantiates, for
    /// library inference.
    pub summary: FileSummary,
    /// Its modules as the analysis of VHDL sees them; shared, so that an
    /// analysis can tell an unchanged file by pointer.
    pub foreign: Arc<[ForeignModule]>,
}

impl VerilogFile {
    /// Parses `text` with the settings of `config` and summarizes it.
    /// Included files are looked for in the file's directory, then in the
    /// configured include directories (relative to `root`).
    pub fn new(
        path: PathBuf,
        text: String,
        encoding: Encoding,
        config: &Config,
        root: &Path,
        standard: VerilogStandard,
    ) -> Self {
        Self::with_documents(path, text, encoding, config, root, standard, &|_| None)
    }

    /// As [`VerilogFile::new`], with the included files that `documents`
    /// has (those open in an editor) read from it rather than from disk.
    pub fn with_documents(
        path: PathBuf,
        text: String,
        encoding: Encoding,
        config: &Config,
        root: &Path,
        standard: VerilogStandard,
        documents: Documents,
    ) -> Self {
        let whole = config.verilog.full();
        Self::parsed(
            path, text, encoding, config, root, standard, documents, whole,
        )
    }

    /// With `whole`, the file is also parsed with its macros expanded, as
    /// what checks or documents its code needs. Without, it is read for
    /// the modules VHDL instantiates: one tree, as written, is enough,
    /// and a project of many Verilog files loads as fast as it did
    /// before macros were expanded.
    #[allow(clippy::too_many_arguments)]
    fn parsed(
        path: PathBuf,
        text: String,
        encoding: Encoding,
        config: &Config,
        root: &Path,
        standard: VerilogStandard,
        documents: Documents,
        whole: bool,
    ) -> Self {
        let parse =
            with_verilog_documents(
                &path,
                config,
                root,
                standard,
                documents,
                |options| match whole {
                    true => vfl_verilog_syntax::parse_expanded(&text, options),
                    false => vfl_verilog_syntax::parse_with(&text, options),
                },
            );
        // What the file declares is read with its macros expanded, when
        // they are.
        let (modules, binds) = summary::summary_of(&parse);
        let modules: Arc<[Module]> = modules.into();
        let summary = file_summary(&modules, &binds, &parse, standard);
        let foreign = modules.iter().map(foreign_module).collect();
        VerilogFile {
            path,
            text: text.into(),
            encoding,
            parse,
            modules,
            binds,
            summary,
            foreign,
        }
    }

    /// Reads, decodes and parses a file; with its macros expanded with
    /// `[verilog]` `mode = "full"`, or when `whole` asks for it.
    pub fn read(
        path: PathBuf,
        config: &Config,
        root: &Path,
        standard: VerilogStandard,
        whole: bool,
    ) -> std::io::Result<Self> {
        let (text, encoding) = decode(std::fs::read(&path)?);
        let whole = whole || config.verilog.full();
        let documents: Documents = &|_| None;
        Ok(Self::parsed(
            path, text, encoding, config, root, standard, documents, whole,
        ))
    }
}

/// The Verilog standard of `path` by its extension, if it is a Verilog or
/// SystemVerilog source as `config` sees it.
pub fn verilog_standard(config: &Config, path: &Path) -> Option<VerilogStandard> {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(|e| config.verilog.standard_for_extension(e))
}

/// Parses a Verilog or SystemVerilog file, as written and with its macros
/// expanded, reading the files it includes (for the macros they define)
/// from its directory and the configured include directories, relative to
/// `root`.
pub fn parse_verilog(
    path: &Path,
    text: &str,
    config: &Config,
    root: &Path,
    standard: VerilogStandard,
) -> vfl_verilog_syntax::Parse {
    with_verilog_options(path, config, root, standard, |options| {
        vfl_verilog_syntax::parse_expanded(text, options)
    })
}

/// Which of `files`, each with the names it includes, another of them
/// includes: a name is taken for the files whose path ends with it, as
/// the include directories are not searched. Its leading `./` and `../`
/// say where the search starts, not what the file is called.
pub fn included_files(files: &[(&Path, &[String])]) -> Vec<bool> {
    let mut by_name: std::collections::HashMap<&std::ffi::OsStr, Vec<usize>> = Default::default();
    for (i, (path, _)) in files.iter().enumerate() {
        if let Some(name) = path.file_name() {
            by_name.entry(name).or_default().push(i);
        }
    }
    let mut included = vec![false; files.len()];
    for (i, (_, includes)) in files.iter().enumerate() {
        for include in includes.iter() {
            let wanted = without_leading_dots(include);
            let candidates = wanted.file_name().and_then(|name| by_name.get(name));
            for &j in candidates.into_iter().flatten() {
                if j != i && files[j].0.ends_with(wanted) {
                    included[j] = true;
                }
            }
        }
    }
    included
}

/// `name` without its leading `./` and `../`.
fn without_leading_dots(name: &str) -> &Path {
    let mut rest = name;
    while let Some(r) = rest.strip_prefix("./").or_else(|| rest.strip_prefix("../")) {
        rest = r.trim_start_matches('/');
    }
    Path::new(rest)
}

/// The include directories and macros that the tool files of a project
/// give its Verilog files (`+incdir+` and `+define+` in a `.f` list, and
/// what other tools have for them). Those of a tool file are for the
/// files it lists: a list for a test bench says nothing of the sources it
/// does not name.
#[derive(Debug, Clone, Default)]
pub struct ToolSettings {
    /// The tool files that give something to the files they list, in path
    /// order.
    pub files: Vec<ToolFile>,
}

/// What one tool file gives the Verilog files it lists.
#[derive(Debug, Clone)]
pub struct ToolFile {
    pub path: PathBuf,
    pub include_dirs: Vec<PathBuf>,
    /// As `NAME` or `NAME=value`.
    pub defines: Vec<String>,
    /// The files it lists, relative to the root.
    sources: globset::GlobSet,
}

impl ToolSettings {
    fn new(root: &Path, imported: &[(PathBuf, crate::import::Imported)]) -> ToolSettings {
        let mut settings = ToolSettings::default();
        for (file, imported) in imported {
            if imported.sources.is_empty() {
                continue;
            }
            let base = file.parent().unwrap_or(root);
            let patterns: Vec<String> = (imported.sources.iter())
                .map(|pattern| crate::explicit::relative_pattern(base, root, pattern))
                .collect();
            // A list that cannot be read lists nothing.
            let Ok(sources) = crate::explicit::glob_set(&patterns, true) else {
                continue;
            };
            settings.files.push(ToolFile {
                path: file.clone(),
                include_dirs: (imported.include_dirs.iter())
                    .map(|dir| crate::explicit::clean(&base.join(dir)))
                    .collect(),
                defines: imported.defines.clone(),
                sources,
            });
        }
        settings
    }
}

/// `NAME` of `NAME=value`.
fn macro_name(define: &str) -> &str {
    define.split('=').next().unwrap_or(define).trim()
}

/// What the tool files of the projects loaded give Verilog files, by
/// root; only for the projects whose tool files give something.
static TOOL_SETTINGS: Mutex<Vec<(PathBuf, Arc<ToolSettings>)>> = Mutex::new(Vec::new());

/// Keeps what the tool files of the project at `root` give its Verilog
/// files, for [`with_verilog_options`].
pub(crate) fn set_tool_settings(root: &Path, imported: &[(PathBuf, crate::import::Imported)]) {
    let settings = ToolSettings::new(root, imported);
    let mut all = TOOL_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(r, _)| r != root);
    if !settings.files.is_empty() {
        all.push((root.to_owned(), Arc::new(settings)));
    }
}

/// What the tool files of the project at `root` give its Verilog files,
/// as last read by loading the project or by [`read_tool_settings`].
pub fn tool_settings(root: &Path) -> Option<Arc<ToolSettings>> {
    let all = TOOL_SETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(r, _)| r == root).map(|(_, s)| s.clone())
}

/// Reads the tool files of the project at `root` for what they give its
/// Verilog files: for parsing them without loading the project, which
/// reads them too. The project is walked once.
pub fn read_tool_settings(root: &Path, config: &Config) -> Option<Arc<ToolSettings>> {
    let (_, tool_files) = crate::collect_project(root, config).ok()?;
    let imported = crate::import::import_all(&tool_files, crate::import::verilog_of(config));
    set_tool_settings(root, &imported);
    tool_settings(root)
}

/// Whether what the tool files give can matter to the Verilog file with
/// this `text`: whether it includes a file, tests a macro or uses one.
/// A file that does none of them is parsed the same without the tool
/// files, which are then not worth looking for. Told by the directives it
/// has, so a backtick in a comment counts too.
pub fn tool_settings_matter(text: &str) -> bool {
    text.split('`').skip(1).any(|after| {
        let word = after
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("");
        // The directives that read no macro and no file; an `else` or
        // `endif` comes after an `ifdef`.
        !matches!(
            word,
            "" | "timescale"
                | "default_nettype"
                | "define"
                | "undef"
                | "undefineall"
                | "resetall"
                | "celldefine"
                | "endcelldefine"
                | "else"
                | "endif"
                | "line"
                | "pragma"
                | "begin_keywords"
                | "end_keywords"
                | "unconnected_drive"
                | "nounconnected_drive"
        )
    })
}

/// The include directories and macros the file at `path` under `root` is
/// parsed with: those of `config`, then those of the tool files that list
/// it, whose macros give way to the config's of the same name and to
/// those of the tool files before them.
fn effective_settings(
    config: &Config,
    root: &Path,
    path: &Path,
) -> (Vec<PathBuf>, Option<Vec<String>>) {
    let mut dirs: Vec<PathBuf> = (config.verilog.include_dirs.iter())
        .map(|d| root.join(d))
        .collect();
    let Some(tools) = tool_settings(root) else {
        return (dirs, None);
    };
    let Some(relative) = crate::explicit::relative(root, path) else {
        return (dirs, None);
    };
    let mut defines: Vec<String> = Vec::new();
    for file in (tools.files.iter()).filter(|f| f.sources.is_match(&relative)) {
        for dir in &file.include_dirs {
            if !dirs.contains(dir) {
                dirs.push(dir.clone());
            }
        }
        for define in &file.defines {
            let mut known = defines.iter().chain(&config.verilog.defines);
            if !known.any(|d| macro_name(d) == macro_name(define)) {
                defines.push(define.clone());
            }
        }
    }
    if defines.is_empty() {
        return (dirs, None);
    }
    defines.extend(config.verilog.defines.iter().cloned());
    (dirs, Some(defines))
}

/// The include directories and macros the Verilog file at `path` of the
/// project at `root` is parsed with: those of `config`, then those of the
/// tool files that list it.
pub fn verilog_settings(config: &Config, root: &Path, path: &Path) -> (Vec<PathBuf>, Vec<String>) {
    let (dirs, defines) = effective_settings(config, root, path);
    (
        dirs,
        defines.unwrap_or_else(|| config.verilog.defines.clone()),
    )
}

/// The macros of the `[verilog]` `define_files`, read when first asked
/// for and again when one of the files changes. `defines` and
/// `include_dirs` are those in effect.
fn predefined(
    config: &Config,
    root: &Path,
    defines: &[String],
    include_dirs: &[PathBuf],
) -> Option<Arc<vfl_verilog_syntax::Predefined>> {
    type Key = (
        Vec<(PathBuf, Option<SystemTime>)>,
        Vec<String>,
        Vec<PathBuf>,
    );
    type Cache = Vec<(Key, Arc<vfl_verilog_syntax::Predefined>)>;
    static CACHE: Mutex<Cache> = Mutex::new(Vec::new());
    if config.verilog.define_files.is_empty() {
        return None;
    }
    let files = (config.verilog.define_files.iter())
        .map(|file| {
            let path = root.join(file);
            let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            (path, modified)
        })
        .collect();
    let key: Key = (files, defines.to_vec(), include_dirs.to_vec());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, predefined)) = cache.iter().find(|(k, _)| *k == key) {
        return Some(predefined.clone());
    }
    // A file that cannot be read defines nothing.
    let texts: Vec<String> = (key.0.iter())
        .filter_map(|(path, _)| std::fs::read(path).ok())
        .map(|bytes| decode(bytes).0)
        .collect();
    // What they include is looked for next to them, then in the include
    // directories.
    let dirs = key.0.iter().filter_map(|(path, _)| path.parent());
    let search: Vec<PathBuf> = dirs
        .map(Path::to_owned)
        .chain(include_dirs.iter().cloned())
        .collect();
    let read = |name: &str| read_include(&search, name, &|_| None);
    let options = vfl_verilog_syntax::Options {
        defines,
        include: Some(&read),
        ..Default::default()
    };
    let predefined = Arc::new(vfl_verilog_syntax::predefine(&texts, &options));
    // A few configs at most are in use at once.
    if cache.len() >= 8 {
        cache.remove(0);
    }
    cache.push((key, predefined.clone()));
    Some(predefined)
}

/// Calls `f` with the options a Verilog or SystemVerilog file is parsed
/// with: the configured standard and defines, and included files read from
/// the file's directory and the configured include directories, relative
/// to `root`. The include directories and defines of the tool files that
/// list the file come after the configured ones.
pub fn with_verilog_options<R>(
    path: &Path,
    config: &Config,
    root: &Path,
    standard: VerilogStandard,
    f: impl FnOnce(&vfl_verilog_syntax::Options) -> R,
) -> R {
    with_verilog_documents(path, config, root, standard, &|_| None, f)
}

/// The text of a file that is not to be read from disk, such as a
/// document open in an editor.
pub type Documents<'a> = &'a dyn Fn(&Path) -> Option<String>;

/// As [`with_verilog_options`], with the included files that `documents`
/// has read from it rather than from disk.
pub fn with_verilog_documents<R>(
    path: &Path,
    config: &Config,
    root: &Path,
    standard: VerilogStandard,
    documents: Documents,
    f: impl FnOnce(&vfl_verilog_syntax::Options) -> R,
) -> R {
    let standard = standard
        .as_str()
        .parse()
        .expect("config standards are parser standards");
    let dir = path.parent().unwrap_or(Path::new(".")).to_owned();
    let (mut search, tool_defines) = effective_settings(config, root, path);
    let defines = tool_defines.as_deref().unwrap_or(&config.verilog.defines);
    let predefined = predefined(config, root, defines, &search);
    search.insert(0, dir);
    let read = |name: &str| {
        read_include(&search, name, documents)
            .or_else(|| read_project_file(path, config, root, name, documents))
    };
    f(&vfl_verilog_syntax::Options {
        standard,
        // The predefined macros hold those of `defines`.
        defines: match predefined {
            Some(_) => &[],
            None => defines,
        },
        include: Some(&read),
        predefined: predefined.as_deref(),
    })
}

/// The text of the file `name` in the first directory of `search` that has
/// it.
fn read_include(search: &[PathBuf], name: &str, documents: Documents) -> Option<String> {
    search.iter().map(|d| d.join(name)).find_map(|p| {
        documents(&crate::explicit::clean(&p)).or_else(|| {
            let bytes = p.is_file().then(|| std::fs::read(&p).ok())??;
            Some(decode(bytes).0)
        })
    })
}

/// The Verilog files under a root, by file name.
type FileNames = std::collections::HashMap<std::ffi::OsString, Vec<PathBuf>>;

/// The files of the projects where an included file was looked for, by
/// root.
static PROJECT_FILES: Mutex<Vec<(PathBuf, Arc<FileNames>)>> = Mutex::new(Vec::new());

/// Forgets which files the projects have, for included files that are
/// not in the directories searched: to call when a file is created or
/// deleted.
pub fn forget_project_files() {
    PROJECT_FILES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// The text of the Verilog file under `root` whose path ends with `name`,
/// other than `includer`: an included file that is in none of the
/// directories searched is taken for the file of the project with that
/// name, as the lint rules take it. The files are listed the first time
/// one is looked for.
fn read_project_file(
    includer: &Path,
    config: &Config,
    root: &Path,
    name: &str,
    documents: Documents,
) -> Option<String> {
    let wanted = without_leading_dots(name);
    let file_name = wanted.file_name()?;
    let files = {
        let mut cache = PROJECT_FILES.lock().unwrap_or_else(|e| e.into_inner());
        match cache.iter().find(|(r, _)| r == root) {
            Some((_, files)) => files.clone(),
            None => {
                let mut files = FileNames::new();
                let paths = crate::collect_verilog_sources(root, &config.project, &config.verilog);
                for path in paths.unwrap_or_default() {
                    if let Some(name) = path.file_name() {
                        files.entry(name.to_owned()).or_default().push(path);
                    }
                }
                let files = Arc::new(files);
                // A few projects at most are open at once.
                if cache.len() >= 8 {
                    cache.remove(0);
                }
                cache.push((root.to_owned(), files.clone()));
                files
            }
        }
    };
    let path = (files.get(file_name)?.iter()).find(|p| p.ends_with(wanted) && *p != includer)?;
    documents(path).or_else(|| std::fs::read(path).ok().map(|bytes| decode(bytes).0))
}

/// The include directories of the Verilog files of the project at `root`:
/// those of `config` and those its tool files give, for watching the
/// headers in them. None when Verilog files are not read.
pub fn include_dirs(root: &Path, config: &Config) -> Vec<PathBuf> {
    if !config.verilog.loaded() {
        return Vec::new();
    }
    let mut dirs: Vec<PathBuf> = (config.verilog.include_dirs.iter())
        .map(|d| crate::explicit::clean(&root.join(d)))
        .collect();
    if let Some(settings) = tool_settings(root) {
        dirs.extend(settings.files.iter().flat_map(|f| f.include_dirs.clone()));
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

/// The modules as entities, and the modules they instantiate as implied
/// `work` references: a module goes in the libraries of the units that
/// instantiate it, like a VHDL entity. So does a module the file binds
/// to a module of another file. The packages, interfaces and programs of a
/// SystemVerilog file are units too, and the names it uses that may be
/// theirs are references: the compile order puts a package before the
/// files that import it.
fn file_summary(
    modules: &[Module],
    binds: &[Bind],
    parse: &vfl_verilog_syntax::Parse,
    standard: VerilogStandard,
) -> FileSummary {
    let mut units: Vec<UnitSummary> = modules
        .iter()
        .map(|m| UnitSummary {
            kind: UnitKind::Entity,
            name: module_key(&m.name),
            primary: None,
            name_range: m.name_range,
        })
        .collect();
    let mut refs: Vec<String> = modules
        .iter()
        .flat_map(|m| &m.instances)
        .chain(binds.iter().map(|b| &b.instance))
        .map(|i| module_key(&i.module))
        .collect();
    // Verilog has none of them.
    if standard.as_str().starts_with("1800") {
        let (declared, used) = summary::units_of(parse);
        units.extend(declared.into_iter().map(|u| UnitSummary {
            kind: match u.kind {
                summary::UnitKind::Package => UnitKind::Package,
                summary::UnitKind::Interface | summary::UnitKind::Program => UnitKind::Entity,
            },
            name: module_key(&u.name),
            primary: None,
            name_range: u.name_range,
        }));
        refs.extend(used.iter().map(|name| module_key(name)));
    }
    refs.sort();
    refs.dedup();
    let refs = refs
        .into_iter()
        .map(|unit| UnitRef {
            library: "work".into(),
            unit,
            implicit: true,
        })
        .collect();
    FileSummary {
        units,
        refs,
        libraries: Vec::new(),
    }
}

/// The key a module is known by in VHDL: its name in lower case, as VHDL
/// identifiers are not case sensitive. An escaped identifier keeps its
/// text without the backslash.
pub fn module_key(name: &str) -> String {
    name.strip_prefix('\\')
        .unwrap_or(name)
        .trim_end()
        .to_ascii_lowercase()
}

fn foreign_module(module: &Module) -> ForeignModule {
    ForeignModule {
        name: module.name.clone(),
        name_range: module.name_range,
        range: module.header,
        generics: module
            .parameters
            .iter()
            .map(|p| ForeignObject {
                name: p.name.clone(),
                name_range: p.name_range,
                range: p.range,
                mode: None,
                has_default: p.default.is_some(),
                width: None,
                value: p.value,
                declaration: p.declaration(),
            })
            .collect(),
        ports: module
            .ports
            .iter()
            .map(|p| ForeignObject {
                name: p.name.clone(),
                name_range: p.name_range,
                range: p.range,
                mode: p.direction.map(|d| match d {
                    Direction::Input => Mode::In,
                    Direction::Output => Mode::Out,
                    Direction::Inout | Direction::Ref => Mode::InOut,
                }),
                has_default: p.default.is_some(),
                width: p.width,
                value: None,
                declaration: p.declaration(),
            })
            .collect(),
        open: module.open,
        instances: module
            .instances
            .iter()
            .map(|i| ForeignInstance {
                module: i.module.clone(),
                module_range: i.module_range,
                connections: (i.connections.iter())
                    .map(|(port, value)| (port.clone(), ForeignInstance::constant(value)))
                    .collect(),
                parameters: (i.parameters.iter())
                    .filter(|(name, _)| !name.is_empty())
                    .map(|(name, _)| name.clone())
                    .collect(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_another_file_includes() {
        let includes = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let top = includes(&["defs.svh", "./parts/body.svh", "../inc/up.svh"]);
        let none = includes(&[]);
        let files: Vec<(&Path, &[String])> = vec![
            (Path::new("/p/rtl/top.sv"), &top),
            (Path::new("/p/rtl/defs.svh"), &none),
            (Path::new("/p/rtl/parts/body.svh"), &none),
            (Path::new("/p/other/body.svh"), &none),
            (Path::new("/p/inc/up.svh"), &none),
            (Path::new("/p/up.svh"), &none),
        ];
        assert_eq!(
            included_files(&files),
            [false, true, true, false, true, false]
        );
    }

    #[test]
    fn tool_files_matter_to_a_file_that_includes_or_reads_a_macro() {
        for text in [
            "module m;\nendmodule\n",
            "`timescale 1ns/1ps\n`default_nettype none\nmodule m;\nendmodule\n",
            "`define W 8\n`define S(x) `\"x`\"\n",
        ] {
            assert!(!tool_settings_matter(text), "{text}");
        }
        for text in [
            "`include \"defs.svh\"\n",
            "`ifdef SYNTHESIS\n`endif\n",
            "`ifndef GUARD\n`define GUARD\n`endif\n",
            "module m (input [`WIDTH-1:0] a);\nendmodule\n",
        ] {
            assert!(tool_settings_matter(text), "{text}");
        }
    }

    #[test]
    fn an_included_file_is_found_among_the_files_of_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let include = dir.path().join("include/common");
        std::fs::create_dir_all(&include).unwrap();
        std::fs::create_dir_all(dir.path().join("rtl")).unwrap();
        std::fs::write(include.join("defs.svh"), "`define WIDTH 8\n").unwrap();
        let text = "`include \"common/defs.svh\"\n`include \"common/gone.svh\"\n\
                    module m (input logic [`WIDTH-1:0] a);\nendmodule\n";
        let path = dir.path().join("rtl/m.sv");
        std::fs::write(&path, text).unwrap();
        let config = Config::default();
        let parse = parse_verilog(&path, text, &config, dir.path(), VerilogStandard::Sv2023);
        assert!(parse.undefined_macros().is_empty());
        let missing: Vec<&str> = (parse.missing_includes().iter())
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(missing, ["common/gone.svh"]);
        // A file made later is found once the files are listed again.
        std::fs::write(include.join("gone.svh"), "").unwrap();
        forget_project_files();
        let parse = parse_verilog(&path, text, &config, dir.path(), VerilogStandard::Sv2023);
        assert!(parse.missing_includes().is_empty());
    }

    /// An included file open in an editor is read as it is there.
    #[test]
    fn an_included_file_is_read_from_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let header = dir.path().join("inc/defs.svh");
        std::fs::create_dir_all(dir.path().join("inc")).unwrap();
        std::fs::write(&header, "`define WIDTH 8\n").unwrap();
        let text = "`include \"defs.svh\"\nmodule m (input logic [`DEPTH-1:0] a);\nendmodule\n";
        let mut config = Config::default();
        config.verilog.include_dirs = vec!["inc".into()];
        let file = |documents: Documents| {
            let path = dir.path().join("m.sv");
            let standard = VerilogStandard::Sv2023;
            let (text, root) = (text.to_owned(), dir.path());
            VerilogFile::with_documents(
                path,
                text,
                Encoding::Utf8,
                &config,
                root,
                standard,
                documents,
            )
        };
        assert_eq!(file(&|_| None).parse.undefined_macros().len(), 1);
        let open = |path: &Path| (path == header).then(|| "`define DEPTH 4\n".to_owned());
        assert!(file(&open).parse.undefined_macros().is_empty());
    }

    #[test]
    fn define_files_give_their_macros_to_every_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("defs.svh"), "`define WIDTH 8\n").unwrap();
        let text = "module m (input logic [`WIDTH-1:0] a);\nendmodule\n";
        let parse = |config: &Config| {
            let path = dir.path().join("m.sv");
            parse_verilog(&path, text, config, dir.path(), VerilogStandard::Sv2023)
        };
        let mut config = Config::default();
        assert_eq!(parse(&config).undefined_macros().len(), 1);
        config.verilog.define_files = vec!["defs.svh".into()];
        assert!(parse(&config).undefined_macros().is_empty());
        // The file is read again when it changes.
        std::fs::remove_file(dir.path().join("defs.svh")).unwrap();
        assert_eq!(parse(&config).undefined_macros().len(), 1);
    }
}
