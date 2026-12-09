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
        let parse = parse_verilog(&path, &text, config, root, standard);
        // What the file declares is read with its macros expanded.
        let (modules, binds) = summary::summary_of(&parse);
        let modules: Arc<[Module]> = modules.into();
        let summary = file_summary(&modules, &binds);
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

    /// Reads, decodes and parses a file.
    pub fn read(
        path: PathBuf,
        config: &Config,
        root: &Path,
        standard: VerilogStandard,
    ) -> std::io::Result<Self> {
        let (text, encoding) = decode(std::fs::read(&path)?);
        Ok(Self::new(path, text, encoding, config, root, standard))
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
/// the include directories are not searched.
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
            let wanted = Path::new(include.trim_start_matches("./"));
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

/// The macros of the `[verilog]` `define_files`, read when first asked
/// for and again when one of the files changes.
fn predefined(config: &Config, root: &Path) -> Option<Arc<vfl_verilog_syntax::Predefined>> {
    type Key = (Vec<(PathBuf, Option<SystemTime>)>, Vec<String>, Vec<String>);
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
    let key: Key = (
        files,
        config.verilog.defines.clone(),
        config.verilog.include_dirs.clone(),
    );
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
        .chain(config.verilog.include_dirs.iter().map(|d| root.join(d)))
        .collect();
    let read = |name: &str| read_include(&search, name);
    let options = vfl_verilog_syntax::Options {
        defines: &config.verilog.defines,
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
/// to `root`.
pub fn with_verilog_options<R>(
    path: &Path,
    config: &Config,
    root: &Path,
    standard: VerilogStandard,
    f: impl FnOnce(&vfl_verilog_syntax::Options) -> R,
) -> R {
    let standard = standard
        .as_str()
        .parse()
        .expect("config standards are parser standards");
    let dir = path.parent().unwrap_or(Path::new(".")).to_owned();
    let search: Vec<PathBuf> = std::iter::once(dir)
        .chain(config.verilog.include_dirs.iter().map(|d| root.join(d)))
        .collect();
    let read = |name: &str| {
        read_include(&search, name).or_else(|| read_project_file(path, config, root, name))
    };
    let predefined = predefined(config, root);
    f(&vfl_verilog_syntax::Options {
        standard,
        // The predefined macros hold those of `defines`.
        defines: match predefined {
            Some(_) => &[],
            None => &config.verilog.defines,
        },
        include: Some(&read),
        predefined: predefined.as_deref(),
    })
}

/// The text of the file `name` in the first directory of `search` that has
/// it.
fn read_include(search: &[PathBuf], name: &str) -> Option<String> {
    search
        .iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
        .and_then(|p| std::fs::read(p).ok())
        .map(|bytes| decode(bytes).0)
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
fn read_project_file(includer: &Path, config: &Config, root: &Path, name: &str) -> Option<String> {
    let wanted = Path::new(name.trim_start_matches("./"));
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
    std::fs::read(path).ok().map(|bytes| decode(bytes).0)
}

/// The modules as entities, and the modules they instantiate as implied
/// `work` references: a module goes in the libraries of the units that
/// instantiate it, like a VHDL entity. So does a module the file binds
/// to a module of another file.
fn file_summary(modules: &[Module], binds: &[Bind]) -> FileSummary {
    let units = modules
        .iter()
        .map(|m| UnitSummary {
            kind: UnitKind::Entity,
            name: module_key(&m.name),
            primary: None,
            name_range: m.name_range,
        })
        .collect();
    let mut refs: Vec<UnitRef> = modules
        .iter()
        .flat_map(|m| &m.instances)
        .chain(binds.iter().map(|b| &b.instance))
        .map(|i| UnitRef {
            library: "work".into(),
            unit: module_key(&i.module),
            implicit: true,
        })
        .collect();
    refs.sort_by(|a, b| a.unit.cmp(&b.unit));
    refs.dedup();
    FileSummary { units, refs }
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
        let top = includes(&["defs.svh", "./parts/body.svh"]);
        let none = includes(&[]);
        let files: Vec<(&Path, &[String])> = vec![
            (Path::new("/p/rtl/top.sv"), &top),
            (Path::new("/p/rtl/defs.svh"), &none),
            (Path::new("/p/rtl/parts/body.svh"), &none),
            (Path::new("/p/other/body.svh"), &none),
        ];
        assert_eq!(included_files(&files), [false, true, true, false]);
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
