//! `vfl new`: code generated from an entity or a module of the project.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use vfl_gen::{Found, Source, VerilogSource};
use vfl_project::{Encoding, Project, encode, find_root};

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Kind {
    /// A testbench, written to a new file.
    #[value(alias = "testbench")]
    Tb,
    /// An instantiation: of an entity (`u_e : entity work.e port map
    /// (...)`), or of a module in Verilog (`m u_m (.clk(clk), ...);`).
    #[value(alias = "inst")]
    Instance,
    /// A component declaration.
    #[value(alias = "comp")]
    Component,
    /// A component instantiation (`u_e : e port map (...)`).
    ComponentInstance,
    /// A package of component declarations, one for every entity with
    /// ports of a library: `vfl new package lib` (named by `[generate] components_package_name`, `lib_components` by default)
    /// or `vfl new package lib.name`.
    #[value(alias = "pkg")]
    Package,
    /// A package body with a stub for every subprogram, deferred constant
    /// and protected type a package declares: `vfl new body pkg`.
    Body,
}

/// The language of the generated code.
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Lang {
    Vhdl,
    /// Verilog: `reg` and `wire`.
    #[value(alias = "v")]
    Verilog,
    /// SystemVerilog: `logic`.
    #[value(alias = "systemverilog")]
    Sv,
}

pub struct Options {
    pub kind: Kind,
    pub lang: Option<Lang>,
    pub entity: String,
    pub project: PathBuf,
    pub output: Option<PathBuf>,
    pub force: bool,
}

pub fn run(options: Options) -> Result<()> {
    let root = find_root(&std::path::absolute(&options.project)?);
    let project = Project::load(root)?;
    let sources: Vec<Source> = project
        .files
        .iter()
        .zip(&project.libraries)
        .map(|(file, libraries)| Source {
            path: &file.path,
            root: file.parse.syntax(),
            libraries: libraries.iter().map(|(l, _)| l.clone()).collect(),
        })
        .collect();
    match options.kind {
        Kind::Package => return package(&options, &project, &sources),
        Kind::Body => return body(&options, &project, &sources),
        _ => {}
    }
    let mut found = vfl_gen::find_entities(&sources, Some(&options.entity));
    // Modules are sources too; a project without Verilog files has none.
    let modules: Vec<VerilogSource> = (project.verilog.iter().enumerate())
        .map(|(i, file)| VerilogSource {
            path: &file.path,
            modules: &file.modules,
            parse: &file.parse,
            libraries: (project.verilog_libraries.get(i).into_iter().flatten())
                .map(|(library, _)| library.clone())
                .collect(),
            sv: vfl_gen::is_sv(&project.config, &file.path),
        })
        .collect();
    found.extend(vfl_gen::find_modules(&modules, Some(&options.entity)));
    let found: Found = match found.len() {
        0 => bail!(
            "no entity{} `{}` in the project at {}",
            if modules.is_empty() { "" } else { " or module" },
            options.entity,
            project.root.dir.display()
        ),
        1 => found.pop().unwrap(),
        _ => {
            let places: Vec<String> = found
                .iter()
                .map(|f| {
                    format!(
                        "{}.{} ({})",
                        f.entity.library,
                        f.entity.name,
                        f.path.display()
                    )
                })
                .collect();
            bail!(
                "several entities{} are named `{}`; name one as `library.entity`:\n  {}",
                if modules.is_empty() {
                    ""
                } else {
                    " or modules"
                },
                options.entity,
                places.join("\n  ")
            );
        }
    };
    // The settings of the directory the code is for.
    let dir = found.path.parent().unwrap_or(Path::new("."));
    let config = vfl_config::load_for_dir(dir)?;
    let kind = match options.kind {
        Kind::Tb => vfl_gen::Kind::Testbench,
        Kind::Instance => vfl_gen::Kind::Instance,
        Kind::Component => vfl_gen::Kind::Component,
        Kind::ComponentInstance => vfl_gen::Kind::ComponentInstance,
        Kind::Package | Kind::Body => unreachable!("handled above"),
    };
    let language = match options.lang {
        Some(Lang::Vhdl) => vfl_gen::Language::Vhdl,
        Some(Lang::Verilog) => vfl_gen::Language::Verilog,
        Some(Lang::Sv) => vfl_gen::Language::SystemVerilog,
        None => vfl_gen::default_language(&found, kind),
    };
    let text = vfl_gen::generate(&found, kind, language, &config)?;
    // A testbench goes to a new file next to the unit; the rest to stdout.
    let output = match (&options.output, options.kind) {
        (Some(path), _) if path == Path::new("-") => None,
        (Some(path), _) => Some(path.clone()),
        (None, Kind::Tb) => Some(vfl_gen::testbench_path(&found, language, &config.generate)),
        (None, _) => None,
    };
    write(&options, output, &text, &project, &found.path)
}

/// Prints `text`, or writes it to `output` in the encoding of the file at
/// `like`.
fn write(
    options: &Options,
    output: Option<PathBuf>,
    text: &str,
    project: &Project,
    like: &Path,
) -> Result<()> {
    match output {
        None => print!("{text}"),
        Some(path) => {
            if path.exists() && !options.force {
                bail!("{} exists; pass --force to overwrite it", path.display());
            }
            let encodings = (project.files.iter().map(|f| (&f.path, f.encoding)))
                .chain(project.verilog.iter().map(|f| (&f.path, f.encoding)));
            let encoding = { encodings }
                .find(|(path, _)| **path == like)
                .map_or(Encoding::Utf8, |(_, encoding)| encoding);
            std::fs::write(&path, encode(text, encoding))
                .with_context(|| format!("writing {}", path.display()))?;
            eprintln!("wrote {}", path.display());
        }
    }
    Ok(())
}

/// Where `-o` sends the code: standard output by default.
fn output_of(options: &Options) -> Option<PathBuf> {
    options.output.clone().filter(|p| p != Path::new("-"))
}

/// `vfl new package lib[.name]`.
fn package(options: &Options, project: &Project, sources: &[Source]) -> Result<()> {
    let config = vfl_config::load_for_dir(&project.root.dir)?;
    let (library, name) = match options.entity.split_once('.') {
        Some((library, name)) => (library.to_owned(), name.to_owned()),
        None => (
            options.entity.clone(),
            (config.generate.components_package_name).replace("{library}", &options.entity),
        ),
    };
    let text = vfl_gen::component_package(&name, &library, sources, &config)?;
    let like = sources.first().map_or(Path::new(""), |s| s.path);
    write(options, output_of(options), &text, project, like)
}

/// `vfl new body pkg`.
fn body(options: &Options, project: &Project, sources: &[Source]) -> Result<()> {
    let wanted = vfl_syntax::identifier_key(options.entity.rsplit('.').next().unwrap_or_default());
    let found: Vec<(&Source, vfl_syntax::SyntaxNode)> = sources
        .iter()
        .flat_map(|s| {
            s.root
                .children()
                .flat_map(|u| u.children())
                .filter(|n| n.kind() == vfl_syntax::SyntaxKind::PACKAGE_DECL)
                .map(move |n| (s, n))
        })
        .filter(|(_, n)| {
            vfl_gen::package_name(n).is_some_and(|name| vfl_syntax::identifier_key(&name) == wanted)
        })
        .collect();
    let (source, package) = match found.as_slice() {
        [] => bail!("no package `{}` in the project", options.entity),
        [one] => one,
        _ => bail!("several packages are named `{}`", options.entity),
    };
    let config = vfl_config::load_for_dir(source.path.parent().unwrap_or(Path::new(".")))?;
    let text = vfl_gen::package_body(package, &config)?;
    write(options, output_of(options), &text, project, source.path)
}
