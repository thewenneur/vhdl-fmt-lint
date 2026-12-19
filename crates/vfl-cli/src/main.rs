//! The `vfl` command-line tool.

mod baseline;
mod changed;
mod doc;
mod lint;
mod new;
mod order;
mod update;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use vfl_config::{Config, VerilogStandard};
use vfl_fmt::FormatError;
use vfl_lint::report::Format;
use vfl_project::{
    Project, collect_all_sources, decode, encode, find_root, parse_verilog, verilog_standard,
    with_verilog_options,
};

#[derive(Parser)]
#[command(
    name = "vfl",
    version,
    about = "VHDL, Verilog and SystemVerilog formatter and linter"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Format VHDL, Verilog and SystemVerilog files in place.
    Fmt {
        /// Files or directories (default: the project around the current
        /// directory). `-` formats standard input to standard output.
        paths: Vec<PathBuf>,
        /// With `-`: the name of the file read from standard input, which
        /// decides its language and settings.
        #[arg(long, value_name = "PATH")]
        stdin_filename: Option<PathBuf>,
        /// Report files that would change instead of rewriting them.
        #[arg(long)]
        check: bool,
        /// Print a unified diff of the changes instead of rewriting the
        /// files; fails if there are any, like `--check`.
        #[arg(long)]
        diff: bool,
        /// Format only lines FIRST to LAST (1-based, inclusive), and the
        /// statements and aligned lines they are part of. Repeatable; takes
        /// a single file or `-`.
        #[arg(long, value_name = "FIRST:LAST", value_parser = parse_lines)]
        lines: Vec<(usize, usize)>,
    },
    /// Lint VHDL, Verilog and SystemVerilog files.
    ///
    /// The whole project around each path is analyzed, so names are
    /// resolved across files, but only the given files are reported.
    Lint {
        /// Files or directories (default: the project around the current directory).
        paths: Vec<PathBuf>,
        /// Apply safe fixes.
        #[arg(long)]
        fix: bool,
        /// Also apply fixes that may change behavior (with `--fix`).
        #[arg(long)]
        unsafe_fixes: bool,
        /// Apply the fixes of these rules or categories only (implies `--fix`).
        #[arg(long, value_name = "RULES", value_delimiter = ',')]
        fix_only: Vec<String>,
        /// How to print diagnostics.
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        output_format: OutputFormat,
        /// The lowest level of finding that fails: `error` (default), `warn`
        /// or `info`.
        #[arg(long, value_enum, value_name = "LEVEL", default_value_t = lint::FailOn::Error)]
        fail_on: lint::FailOn,
        /// Fail on warnings too: the same as `--fail-on warn`.
        #[arg(long, conflicts_with = "fail_on")]
        deny_warnings: bool,
        /// Colorize output (default: when printing to a terminal).
        #[arg(long, value_name = "WHEN", default_value = "auto")]
        color: ColorChoice,
        /// Do not report the findings this baseline file lists (default:
        /// `lint.baseline`).
        #[arg(long, value_name = "FILE")]
        baseline: Option<PathBuf>,
        /// Write the findings to this baseline file instead of reporting them.
        #[arg(long, value_name = "FILE", conflicts_with = "baseline")]
        write_baseline: Option<PathBuf>,
        /// Report only the files changed since this git revision (the
        /// whole project is still analyzed).
        #[arg(long, value_name = "REF")]
        changed_since: Option<String>,
        /// With `--changed-since`: report only the findings on changed lines.
        #[arg(long, requires = "changed_since")]
        changed_lines: bool,
    },
    /// List the lint rules and their levels in each preset.
    Rules {
        /// Describe one rule in full: what it reports, its options and its fix.
        #[arg(long, value_name = "RULE")]
        explain: Option<String>,
    },
    /// Insert or update the file header of `[header]`, with the git
    /// history of each file.
    Header {
        /// Files or directories (default: the project around the current directory).
        paths: Vec<PathBuf>,
        /// Report files whose header would change instead of rewriting them.
        #[arg(long)]
        check: bool,
        /// Remove comments at the top that are not a header of the template
        /// (instead of keeping them under the new header), saving them at the
        /// end of FILE.
        #[arg(
            long,
            value_name = "FILE",
            num_args = 0..=1,
            default_missing_value = "vfl-old-headers.txt"
        )]
        replace: Option<PathBuf>,
    },
    /// Parse VHDL, Verilog and SystemVerilog files and report syntax errors.
    Check {
        /// Files or directories (default: the project around the current directory).
        paths: Vec<PathBuf>,
        /// Print the syntax tree of each file.
        #[arg(long, hide = true)]
        tree: bool,
    },
    /// Show the project root and sources the tool discovers.
    Project {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Print the libraries as a rust_hdl `vhdl_ls.toml` instead.
        #[arg(long)]
        vhdl_ls: bool,
    },
    /// Print the files of the project in compile order, with their
    /// libraries: as a list, JSON, or a script for GHDL, Questa/ModelSim
    /// or Vivado.
    ///
    /// Each file comes after the files declaring the units it uses. Files
    /// that use each other's units are reported, and the command fails.
    Order {
        /// A directory or file of the project (default: the current directory).
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Output format.
        #[arg(long, short, value_enum, default_value = "list")]
        format: order::OrderFormat,
        /// Keep only the files this entity or configuration needs, as
        /// `name` or `library.name`.
        #[arg(long, value_name = "UNIT")]
        top: Option<String>,
        /// Write absolute paths instead of paths relative to the project root.
        #[arg(long)]
        absolute: bool,
        /// Write to this file instead of standard output.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Inspect configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Generate documentation of the design, with diagrams.
    ///
    /// Writes an index, a page per entity (generics, ports, symbol,
    /// architectures, instances, processes, state machines) and a page per
    /// package, as HTML, Markdown or AsciiDoc. Doc comments are the comments
    /// directly above a declaration or at the end of its line (`--!` ones
    /// if the file has any). Settings are under `[doc]` in vfl.toml.
    Doc {
        /// A directory or file of the project (default: the current directory).
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Output directory (default: `doc.out_dir`, relative to the project root).
        #[arg(long, short)]
        out: Option<PathBuf>,
        /// Output format (default: `doc.format`).
        #[arg(long, value_enum)]
        format: Option<DocFormatArg>,
        /// Title of the index page (default: `doc.title`, else the project directory's name).
        #[arg(long)]
        title: Option<String>,
        /// Print the page of the first entity (else package) this file
        /// declares instead of the index (the index if it declares none).
        #[arg(long, value_name = "FILE")]
        page_for: Option<PathBuf>,
        /// Light, dark, or both following the reader's system (default: `doc.theme.mode`).
        #[arg(long, value_enum)]
        theme: Option<ThemeArg>,
    },
    /// Generate the design specification, from the code and spec comments.
    ///
    /// Writes an index of the units and requirements, and a specification
    /// per entity: overview, interface (with the clock each port is timed
    /// by), clocks and resets, behavior, state machines, registers,
    /// sub-blocks and requirements with the tests that verify them. Spec
    /// comments start with `@spec`, `@req ID` or `@verifies ID, ...`.
    /// Settings are under `[doc.spec]` in vfl.toml.
    Spec {
        /// A directory or file of the project (default: the current directory).
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Output directory (default: `doc.spec.out_dir`, relative to the project root).
        #[arg(long, short)]
        out: Option<PathBuf>,
        /// Output format (default: `doc.spec.format`, else `doc.format`).
        #[arg(long, value_enum)]
        format: Option<DocFormatArg>,
        /// Title of the index page (default: `doc.spec.title`).
        #[arg(long)]
        title: Option<String>,
        /// Print the specification of the first entity (else package) this
        /// file declares instead of the index (the index if it has none).
        #[arg(long, value_name = "FILE")]
        page_for: Option<PathBuf>,
        /// Exit with 1 if a requirement has no ID or is given twice, or a
        /// test verifies an unknown one.
        #[arg(long)]
        check: bool,
        /// Light, dark, or both following the reader's system (default: `doc.theme.mode`).
        #[arg(long, value_enum)]
        theme: Option<ThemeArg>,
    },
    /// Draw one diagram: an entity's symbol, the design hierarchy, the block
    /// diagram of an architecture or a state machine.
    Schema {
        #[arg(value_enum)]
        kind: doc::SchemaKind,
        /// The entity, as `name` or `library.name`. For `hierarchy`, the top
        /// (default: every entity no other one instantiates). For `wave`, a
        /// WaveJSON file.
        entity: Option<String>,
        /// For `fsm`, the state signal (default: the entity's only state machine).
        #[arg(long)]
        signal: Option<String>,
        /// For `block`, `port-map`, `dataflow`, `combinational`, `clocks` and `resets`, the architecture (default: the last one).
        #[arg(long)]
        architecture: Option<String>,
        /// For `port-map`, the instance label (default: the only instance).
        #[arg(long)]
        instance: Option<String>,
        /// Output format. Only `hierarchy` and `fsm` have Mermaid and DOT; the others are SVG only.
        #[arg(long, short, value_enum, default_value = "svg")]
        format: doc::SchemaFormat,
        /// Write to this file instead of standard output.
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// A directory or file of the project.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Light, dark, or both following the reader's system (default: `doc.theme.mode`).
        #[arg(long, value_enum)]
        theme: Option<ThemeArg>,
    },
    /// Generate code from an entity or a Verilog module of the project: a
    /// testbench, an instantiation or a component declaration.
    ///
    /// `vfl new tb counter` writes `counter_tb.vhd` next to the entity
    /// (`counter_tb.sv` next to a SystemVerilog module); the other kinds
    /// print to standard output. Names, labels and the clock period come
    /// from `[generate]` in `vfl.toml`, the layout from `[format]`.
    New {
        /// What to generate.
        #[arg(value_enum)]
        kind: new::Kind,
        /// The entity or the module, as `name` or `library.name`.
        entity: String,
        /// The language of a testbench or an instantiation (default: that
        /// of the entity or the module).
        #[arg(long, value_enum)]
        lang: Option<new::Lang>,
        /// Where to write the code (`-` for standard output). Default: a
        /// testbench goes next to the entity, the rest to standard output.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Overwrite the output file if it exists.
        #[arg(long)]
        force: bool,
        /// A directory of the project (default: the current directory).
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Run the language server over stdio.
    Lsp,
    /// Replace this binary with the latest GitHub release, checked against
    /// its SHA256SUMS.
    Update {
        /// Only say whether a newer release exists; exit with `1` if one does.
        #[arg(long)]
        check: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum DocFormatArg {
    Html,
    Markdown,
    Asciidoc,
}

#[derive(Clone, Copy, ValueEnum)]
enum ThemeArg {
    Auto,
    Light,
    Dark,
}

impl From<ThemeArg> for vfl_config::ThemeMode {
    fn from(arg: ThemeArg) -> Self {
        match arg {
            ThemeArg::Auto => vfl_config::ThemeMode::Auto,
            ThemeArg::Light => vfl_config::ThemeMode::Light,
            ThemeArg::Dark => vfl_config::ThemeMode::Dark,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum OutputFormat {
    Human,
    Concise,
    Json,
    Sarif,
    Github,
    Junit,
    Gitlab,
}

#[derive(Clone, Copy, ValueEnum)]
enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the effective configuration for a file or directory.
    Show {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

fn main() -> ExitCode {
    // `print!` panics once the reader of a pipe has gone (`vfl rules | head`): stop
    // quietly instead, with the status a shell gives a process killed by SIGPIPE.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.payload().downcast_ref::<String>().is_some_and(|m| {
            m.starts_with("failed printing to stdout")
                && (m.contains("os error 32)") || m.contains("os error 232)"))
        }) {
            std::process::exit(141);
        }
        default_hook(info);
    }));
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

/// Runs a command; `Ok(false)` means it found problems.
fn run(cli: Cli) -> Result<bool> {
    match cli.command {
        Command::Fmt {
            paths,
            stdin_filename,
            check,
            diff,
            lines,
        } => fmt(&paths, stdin_filename.as_deref(), check, diff, &lines).map(|()| true),
        Command::Lint {
            paths,
            fix,
            unsafe_fixes,
            fix_only,
            output_format,
            fail_on,
            deny_warnings,
            color,
            baseline,
            write_baseline,
            changed_since,
            changed_lines,
        } => lint::run(lint::Options {
            paths,
            fix: fix || !fix_only.is_empty(),
            unsafe_fixes,
            fix_only,
            format: match output_format {
                OutputFormat::Human => Format::Human,
                OutputFormat::Concise => Format::Concise,
                OutputFormat::Json => Format::Json,
                OutputFormat::Sarif => Format::Sarif,
                OutputFormat::Github => Format::Github,
                OutputFormat::Junit => Format::Junit,
                OutputFormat::Gitlab => Format::Gitlab,
            },
            fail_on: if deny_warnings {
                lint::FailOn::Warn
            } else {
                fail_on
            },
            color: match color {
                ColorChoice::Auto => None,
                ColorChoice::Always => Some(true),
                ColorChoice::Never => Some(false),
            },
            baseline,
            write_baseline,
            changed_since,
            changed_lines,
        }),
        Command::Rules { explain } => match explain {
            Some(id) => explain_rule(&id).map(|()| true),
            None => {
                show_rules();
                Ok(true)
            }
        },
        Command::Lsp => vfl_lsp::run_stdio().map(|()| true),
        Command::Update { check } => update::run(check),
        Command::Doc {
            path,
            out,
            format,
            title,
            page_for,
            theme,
        } => doc::doc(
            &path,
            out.as_deref(),
            format.map(|f| match f {
                DocFormatArg::Html => vfl_config::DocFormat::Html,
                DocFormatArg::Markdown => vfl_config::DocFormat::Markdown,
                DocFormatArg::Asciidoc => vfl_config::DocFormat::Asciidoc,
            }),
            title,
            page_for.as_deref(),
            theme.map(Into::into),
        )
        .map(|()| true),
        Command::Spec {
            path,
            out,
            format,
            title,
            page_for,
            check,
            theme,
        } => doc::spec(
            &path,
            out.as_deref(),
            format.map(|f| match f {
                DocFormatArg::Html => vfl_config::DocFormat::Html,
                DocFormatArg::Markdown => vfl_config::DocFormat::Markdown,
                DocFormatArg::Asciidoc => vfl_config::DocFormat::Asciidoc,
            }),
            title,
            page_for.as_deref(),
            theme.map(Into::into),
        )
        .map(|problems| !(check && problems)),
        Command::Schema {
            kind,
            entity,
            signal,
            architecture,
            instance,
            format,
            output,
            project,
            theme,
        } => doc::schema(&doc::SchemaOptions {
            kind,
            entity,
            signal,
            architecture,
            instance,
            format,
            output,
            project,
            theme: theme.map(Into::into),
        })
        .map(|()| true),
        Command::New {
            kind,
            entity,
            lang,
            output,
            force,
            project,
        } => new::run(new::Options {
            kind,
            lang,
            entity,
            project,
            output,
            force,
        })
        .map(|()| true),
        Command::Header {
            paths,
            check,
            replace,
        } => header(&paths, check, replace.as_deref()).map(|()| true),
        Command::Check { paths, tree } => check(&paths, tree).map(|()| true),
        Command::Project { path, vhdl_ls } => show_project(&path, vhdl_ls).map(|()| true),
        Command::Order {
            path,
            format,
            top,
            absolute,
            output,
        } => order::run(order::Options {
            path,
            format,
            top,
            absolute,
            output,
        }),
        Command::Config {
            command: ConfigCommand::Show { path },
        } => show_config(&path).map(|()| true),
    }
}

fn config_dir(path: &Path) -> &Path {
    if path.is_file() {
        path.parent().unwrap_or(Path::new("."))
    } else {
        path
    }
}

/// What vfl does with a source file.
#[derive(Clone, Copy)]
enum Language {
    Vhdl,
    /// A Verilog or SystemVerilog file, with `[verilog]` `mode = "full"`.
    Verilog(VerilogStandard),
    /// A Verilog or SystemVerilog file vfl does not check, format or lint.
    Skipped,
}

/// The language of the file at `path`, by its extension. The first skipped
/// Verilog file says, once, how to turn it on.
fn language(config: &Config, path: &Path) -> Language {
    static SKIPPED: std::sync::Once = std::sync::Once::new();
    match verilog_standard(config, path) {
        None => Language::Vhdl,
        Some(standard) if config.verilog.full() => Language::Verilog(standard),
        Some(_) => {
            SKIPPED.call_once(|| {
                eprintln!(
                    "note: skipping {} and other Verilog files; set `mode = \"full\"` under \
                     [verilog] in vfl.toml to check, format and lint them",
                    path.display()
                )
            });
            Language::Skipped
        }
    }
}

/// Loads each directory's effective config once.
#[derive(Default)]
struct ConfigCache(HashMap<PathBuf, Config>);

impl ConfigCache {
    fn for_file(&mut self, file: &Path) -> Result<&Config> {
        let dir = file.parent().unwrap_or(Path::new(".")).to_owned();
        if !self.0.contains_key(&dir) {
            // The config files above the current directory count too.
            let config = vfl_config::load_for_dir(&absolute(&dir)?)?;
            self.0.insert(dir.clone(), config);
        }
        Ok(&self.0[&dir])
    }
}

/// `path` as an absolute path; the current directory for an empty one,
/// which is what the directory of a bare file name is.
fn absolute(path: &Path) -> std::io::Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return std::env::current_dir();
    }
    std::path::absolute(path)
}

/// The Verilog file at `path`, with this `text`, as an absolute path,
/// with the root of its project. The tool files of the project are read
/// for the include directories and macros they give its Verilog files:
/// once, and only when a file they can matter to comes, as it takes a
/// walk of the project.
fn verilog_root(path: &Path, text: &str, config: &Config) -> (PathBuf, PathBuf) {
    static READ: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let path = absolute(path).unwrap_or_else(|_| path.to_owned());
    let root = find_root(path.parent().unwrap_or(Path::new("."))).dir;
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    if !read.contains(&root) && vfl_project::tool_settings_matter(text) {
        // The walk follows the root's own config.
        let root_config = vfl_config::load_for_dir(&root);
        vfl_project::read_tool_settings(&root, root_config.as_ref().unwrap_or(config));
        read.push(root.clone());
    }
    (path, root)
}

/// Parses every file under `paths` and prints its syntax errors. Fails if any.
fn check(paths: &[PathBuf], tree: bool) -> Result<()> {
    let mut error_count = 0usize;
    let mut file_count = 0usize;
    let mut configs = ConfigCache::default();
    for file in all_source_files(paths)? {
        let config = configs.for_file(&file)?;
        let language = language(config, &file);
        if let Language::Skipped = language {
            continue;
        }
        file_count += 1;
        let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
        let (text, _) = decode(bytes);
        let (dump, errors) = match language {
            Language::Verilog(standard) => {
                let (path, root) = verilog_root(&file, &text, config);
                let parsed = parse_verilog(&path, &text, config, &root, standard);
                (tree.then(|| parsed.debug_tree()), parsed.errors().to_vec())
            }
            _ => {
                let parsed = vfl_syntax::parse(&text, config.standard());
                (tree.then(|| parsed.debug_tree()), parsed.errors().to_vec())
            }
        };
        if let Some(dump) = dump {
            print!("{dump}");
        }
        let index = vfl_syntax::LineIndex::new(&text);
        for error in &errors {
            let at = index.line_col(&text, error.range.start());
            println!(
                "{}:{}:{}: error: {}",
                file.display(),
                at.line + 1,
                at.col + 1,
                error.message
            );
        }
        error_count += errors.len();
    }
    if error_count > 0 {
        bail!("{error_count} syntax errors in {file_count} files");
    }
    eprintln!("{file_count} files checked, no syntax errors");
    Ok(())
}

/// The VHDL, Verilog and SystemVerilog sources under `paths` (the current
/// directory if empty).
/// Replaces the contents of `path`, a source file: written next to it,
/// then renamed over it, so that a full disk or a kill mid-write never
/// leaves it half written. A link is followed, to replace the file itself.
fn replace_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let write = || -> std::io::Result<()> {
        let target = std::fs::canonicalize(path)?;
        let permissions = std::fs::metadata(&target)?.permissions();
        // A rename would get past it: refused, as writing to it would be.
        if permissions.readonly() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let mut new = tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new(".")))?;
        new.write_all(bytes)?;
        new.as_file().set_permissions(permissions)?;
        new.persist(&target)?;
        Ok(())
    };
    write().with_context(|| format!("writing {}", path.display()))
}

fn all_source_files(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let default = [PathBuf::from(".")];
    let paths = if paths.is_empty() {
        &default[..]
    } else {
        paths
    };
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            // From the absolute path: the root may be above the current
            // directory.
            let root = find_root(&absolute(path)?);
            let config = vfl_config::load_for_dir(&root.dir)?;
            let (vhdl, verilog) = collect_all_sources(path, &config.project, &config.verilog)
                .with_context(|| format!("scanning {}", path.display()))?;
            files.extend(vhdl);
            files.extend(verilog);
        } else {
            files.push(path.clone());
        }
    }
    Ok(files)
}

fn parse_lines(arg: &str) -> Result<(usize, usize), String> {
    let (first, last) = arg.split_once(':').unwrap_or((arg, arg));
    let number = |s: &str| match s.trim().parse::<usize>() {
        Ok(n) if n > 0 => Ok(n),
        _ => Err(format!("`{s}` is not a line number")),
    };
    let (first, last) = (number(first)?, number(last)?);
    if first > last {
        return Err(format!("{first} is after {last}"));
    }
    Ok((first, last))
}

/// Formats `text`, the text of `path`, or only `lines` of it when there
/// are some. A Verilog file is left as it is unless `[verilog]` `mode` is
/// full.
fn format_text(
    path: &Path,
    text: &str,
    config: &Config,
    lines: &[(usize, usize)],
) -> Result<String, FormatError> {
    let language = language(config, path);
    if let Language::Skipped = language {
        return Ok(text.to_owned());
    }
    if let Language::Verilog(standard) = language {
        let (path, root) = verilog_root(path, text, config);
        return with_verilog_options(&path, config, &root, standard, |options| {
            if lines.is_empty() {
                return vfl_fmt::format_verilog(text, &config.format, options);
            }
            let ranges = line_ranges(text, lines);
            let edits = vfl_fmt::format_ranges_verilog(text, &ranges, &config.format, options)?;
            Ok(vfl_fmt::apply_edits(text, &edits))
        });
    }
    if lines.is_empty() {
        return vfl_fmt::format(text, &config.format, config.standard());
    }
    let ranges = line_ranges(text, lines);
    let edits = vfl_fmt::format_ranges(text, &ranges, &config.format, config.standard())?;
    Ok(vfl_fmt::apply_edits(text, &edits))
}

/// The byte ranges of `lines` (1-based, inclusive) in `text`.
fn line_ranges(text: &str, lines: &[(usize, usize)]) -> Vec<std::ops::Range<usize>> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let line_start = |n: usize| starts.get(n - 1).copied().unwrap_or(text.len());
    lines
        .iter()
        .map(|&(first, last)| {
            let end = starts.get(last).map_or(text.len(), |&next| next - 1);
            line_start(first)..end.max(line_start(first))
        })
        .collect()
}

/// A unified diff from `old` to `new`, the texts of `path`, with `a/` and
/// `b/` prefixes as in git.
fn unified_diff(path: &Path, old: &str, new: &str) -> String {
    let name = path.to_string_lossy().replace('\\', "/");
    let name = name.trim_start_matches("./");
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{name}"), &format!("b/{name}"))
        .missing_newline_hint(true)
        .to_string()
}

/// Formats files in place, or reports which would change with `check`,
/// or prints how with `diff`.
fn fmt(
    paths: &[PathBuf],
    stdin_filename: Option<&Path>,
    check: bool,
    diff: bool,
    lines: &[(usize, usize)],
) -> Result<()> {
    if !lines.is_empty() && (paths.len() != 1 || paths[0].is_dir()) {
        bail!("--lines takes a single file");
    }
    if paths.len() == 1 && paths[0] == Path::new("-") {
        return fmt_stdin(stdin_filename, diff, lines);
    }
    let check = check || diff;
    let mut configs = ConfigCache::default();
    let mut changed = 0usize;
    let mut unchanged = 0usize;
    let mut failed = 0usize;
    for file in all_source_files(paths)? {
        let config = configs.for_file(&file)?;
        if let Language::Skipped = language(config, &file) {
            continue;
        }
        let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
        let (text, encoding) = decode(bytes);
        match format_text(&file, &text, config, lines) {
            Ok(out) if out == text => unchanged += 1,
            Ok(out) => {
                changed += 1;
                if diff {
                    print!("{}", unified_diff(&file, &text, &out));
                } else if check {
                    println!("{}: would reformat", file.display());
                } else {
                    replace_file(&file, &encode(&out, encoding))?;
                }
            }
            Err(err) => {
                failed += 1;
                eprintln!("{}: {err}", file.display());
                if let FormatError::Syntax(errors) = &err {
                    let index = vfl_syntax::LineIndex::new(&text);
                    if let Some(first) = errors.first() {
                        let at = index.line_col(&text, first.range.start());
                        eprintln!(
                            "{}:{}:{}: error: {}",
                            file.display(),
                            at.line + 1,
                            at.col + 1,
                            first.message
                        );
                    }
                }
            }
        }
    }
    let verb = if check {
        "would be reformatted"
    } else {
        "reformatted"
    };
    eprintln!("{changed} files {verb}, {unchanged} unchanged, {failed} not formatted");
    if failed > 0 {
        bail!("{failed} files could not be formatted");
    }
    if check && changed > 0 {
        bail!("{changed} files are not formatted");
    }
    Ok(())
}

fn header(paths: &[PathBuf], check: bool, replace: Option<&Path>) -> Result<()> {
    let mut configs = ConfigCache::default();
    let mut jobs = Vec::new();
    for file in all_source_files(paths)? {
        let config = configs.for_file(&file)?;
        let header = config.header.clone();
        vfl_fmt::header::check(&header).map_err(|e| anyhow::anyhow!("{}: {e}", file.display()))?;
        let verilog = verilog_standard(config, &file).is_some();
        let path = absolute(&file)?;
        let root = find_root(&path).dir;
        jobs.push((file, path, root, header, verilog));
    }
    // Git for several files at once: one file is a few git processes.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = jobs.len().div_ceil(threads).max(1);
    let data: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .chunks(chunk)
            .map(|jobs| {
                scope.spawn(move || {
                    jobs.iter()
                        .map(|(_, path, root, header, _)| {
                            vfl_fmt::header::collect(header, root, path, false)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("header thread"))
            .collect()
    });
    let mut changed = 0usize;
    let mut unchanged = 0usize;
    let mut removed_headers = 0usize;
    for ((file, _, _, header, verilog), data) in jobs.iter().zip(data) {
        let data = data.map_err(|e| anyhow::anyhow!("{}: {e}", file.display()))?;
        let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
        let (text, encoding) = decode(bytes);
        let new = match replace {
            Some(_) => vfl_fmt::header::replace(&text, header, &data, *verilog),
            None => vfl_fmt::header::apply(&text, header, &data, *verilog).map(|t| (t, Vec::new())),
        };
        match new {
            None => unchanged += 1,
            Some((out, removed)) => {
                changed += 1;
                if check {
                    println!("{}: header would change", file.display());
                } else {
                    if let (Some(backup), false) = (replace, removed.is_empty()) {
                        // Saved before the file is rewritten: never lost.
                        let mut saved = format!("==> {} <==\n", file.display());
                        for line in &removed {
                            saved.push_str(line);
                            saved.push('\n');
                        }
                        saved.push('\n');
                        std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(backup)
                            .and_then(|mut f| std::io::Write::write_all(&mut f, saved.as_bytes()))
                            .with_context(|| format!("writing {}", backup.display()))?;
                        removed_headers += 1;
                    }
                    replace_file(file, &encode(&out, encoding))?;
                }
            }
        }
    }
    let verb = if check { "would change" } else { "updated" };
    eprintln!("{changed} headers {verb}, {unchanged} unchanged");
    if let (Some(backup), 1..) = (replace, removed_headers) {
        eprintln!(
            "{removed_headers} old headers saved in {}",
            backup.display()
        );
    }
    if check && changed > 0 {
        bail!("{changed} file headers are not up to date");
    }
    Ok(())
}

fn fmt_stdin(filename: Option<&Path>, diff: bool, lines: &[(usize, usize)]) -> Result<()> {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    let (text, encoding) = decode(bytes);
    let path = filename.unwrap_or(Path::new("stdin.vhd"));
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
    let config = vfl_config::load_for_dir(&absolute(dir.unwrap_or(Path::new(".")))?)?;
    let out = match format_text(path, &text, &config, lines) {
        // Without a file name, standard input is read as VHDL.
        Err(FormatError::Syntax(_)) if filename.is_none() && looks_like_verilog(&text) => bail!(
            "standard input is read as VHDL, and this looks like Verilog or SystemVerilog: \
             pass --stdin-filename with the name of the file (`--stdin-filename top.sv`), \
             which decides the language and the settings"
        ),
        out => out?,
    };
    if diff {
        if out != text {
            print!("{}", unified_diff(path, &text, &out));
            bail!("{} is not formatted", path.display());
        }
        return Ok(());
    }
    std::io::stdout().write_all(&encode(&out, encoding))?;
    Ok(())
}

/// Whether `text`, which does not parse as VHDL, is Verilog or
/// SystemVerilog by the keywords that end its design units.
fn looks_like_verilog(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| {
            matches!(
                word,
                "endmodule" | "endpackage" | "endinterface" | "endprogram" | "endclass"
            )
        })
}

/// Prints the include directories and macros the tool files of the
/// project at `root` give the Verilog files they list, each line after
/// `prefix`.
fn show_tool_settings(root: &Path, prefix: &str, relative: &dyn Fn(String) -> String) {
    let Some(settings) = vfl_project::tool_settings(root) else {
        return;
    };
    for tool in &settings.files {
        let file = relative(tool.path.display().to_string());
        for dir in &tool.include_dirs {
            let dir = relative(dir.display().to_string());
            println!("{prefix}verilog include directory: {dir} ({file})");
        }
        for define in &tool.defines {
            println!("{prefix}verilog define: {define} ({file})");
        }
    }
}

fn show_project(path: &Path, vhdl_ls: bool) -> Result<()> {
    let root = find_root(&std::path::absolute(path)?);
    if vhdl_ls {
        let project = Project::load(root)?;
        let mut libraries: Vec<(String, Vec<String>)> = Vec::new();
        for (file, libs) in project.files.iter().zip(&project.libraries) {
            let shown = file
                .path
                .strip_prefix(&project.root.dir)
                .unwrap_or(&file.path);
            let shown = shown.to_string_lossy().replace('\\', "/");
            for (library, _) in libs {
                // rust_hdl rejects a library named `work`.
                let library = if library == "work" {
                    "defaultlib"
                } else {
                    library.as_str()
                };
                match libraries.iter_mut().find(|(l, _)| l == library) {
                    Some((_, files)) => files.push(shown.clone()),
                    None => libraries.push((library.to_owned(), vec![shown.clone()])),
                }
            }
        }
        let mut table = toml::Table::new();
        for (library, files) in libraries {
            let mut entry = toml::Table::new();
            entry.insert("files".into(), files.into());
            table.insert(library, entry.into());
        }
        let mut out = toml::Table::new();
        out.insert("libraries".into(), table.into());
        print!("{}", toml::to_string(&out)?);
        return Ok(());
    }
    println!("root: {} ({:?})", root.dir.display(), root.kind);
    let project = Project::load(root)?;
    println!("standard: {}", project.config.standard());
    println!("sources ({}):", project.files.len());
    // Paths relative to the root, with `/` on every platform.
    let prefix = format!(
        "{}{}",
        project.root.dir.display(),
        std::path::MAIN_SEPARATOR
    );
    let relative = |text: String| text.replace(&prefix, "").replace('\\', "/");
    for (file, libraries) in project.files.iter().zip(&project.libraries) {
        let names: Vec<&str> = libraries.iter().map(|(l, _)| l.as_str()).collect();
        let shown = relative(file.path.display().to_string());
        println!("  {shown}  [{}]", names.join(", "));
        for (library, reason) in libraries {
            println!("      {library}: {}", relative(reason.to_string()));
        }
    }
    if !project.verilog.is_empty() {
        println!("verilog sources ({}):", project.verilog.len());
        for (file, libraries) in project.verilog.iter().zip(&project.verilog_libraries) {
            let names: Vec<&str> = libraries.iter().map(|(l, _)| l.as_str()).collect();
            let shown = relative(file.path.display().to_string());
            println!("  {shown}  [{}]", names.join(", "));
            for (library, reason) in libraries {
                println!("      {library}: {}", relative(reason.to_string()));
            }
        }
    }
    show_tool_settings(&project.root.dir, "", &relative);
    for (path, error) in &project.unreadable {
        println!("unreadable: {}: {error}", path.display());
    }
    for note in &project.notes {
        println!("note: {note}");
    }
    Ok(())
}

fn show_rules() {
    let name = |level: vfl_config::Level| match level {
        vfl_config::Level::Off => "off",
        vfl_config::Level::Info => "info",
        vfl_config::Level::Warn => "warn",
        vfl_config::Level::Error => "error",
    };
    println!(
        "{:<36} {:<12} {:<7} {:<4} {:<8} summary",
        "rule", "recommended", "strict", "fix", "verilog"
    );
    for rule in vfl_lint::RULES {
        println!(
            "{:<36} {:<12} {:<7} {:<4} {:<8} {}",
            rule.id,
            name(rule.recommended),
            name(rule.strict),
            if rule.fixable { "yes" } else { "" },
            if rule.verilog() { "yes" } else { "" },
            rule.summary
        );
    }
    for (kind, what) in vfl_lint::NAMING_KINDS {
        println!(
            "{:<36} {:<12} {:<7} {:<4} {:<8} Naming convention for {what} (on when configured).",
            format!("naming/{kind}"),
            "off",
            "off",
            "",
            if vfl_lint::VERILOG_NAMING_KINDS.contains(kind) {
                "yes"
            } else {
                ""
            }
        );
    }
}

/// The rules' descriptions, from the lint reference.
const LINTS_DOC: &str = include_str!("../../../docs/lints.md");

/// Prints a rule's levels and its section of the lint reference.
fn explain_rule(id: &str) -> Result<()> {
    if !vfl_lint::rules::exists(id) {
        bail!("unknown rule `{id}`; `vfl rules` lists them");
    }
    let doc = LINTS_DOC.replace("\r\n", "\n");
    let heading = match vfl_lint::rules::find(id) {
        Some(rule) => {
            let name = |level: vfl_config::Level| format!("{level:?}").to_lowercase();
            println!("{}: {}", rule.id, rule.summary);
            println!(
                "recommended: {}, strict: {}, fix: {}",
                name(rule.recommended),
                name(rule.strict),
                if rule.fixable { "yes" } else { "no" }
            );
            println!("{}", verilog_note(&doc, rule));
            format!("### `{id}`")
        }
        None => {
            let kind = id.trim_start_matches("naming/");
            let what = vfl_lint::NAMING_KINDS
                .iter()
                .find(|(k, _)| *k == kind)
                .map_or("", |(_, what)| what);
            println!("{id}: Naming convention for {what}.");
            println!("recommended: off, strict: off, fix: no (editors rename)");
            if vfl_lint::VERILOG_NAMING_KINDS.contains(&kind) {
                println!("Verilog and SystemVerilog: yes");
            } else {
                println!("Verilog and SystemVerilog: no, VHDL only");
            }
            "## `naming`".to_owned()
        }
    };
    let level = heading.split(' ').next().unwrap_or("##");
    if let Some(start) = doc.find(&format!("\n{heading}\n")) {
        let body = &doc[start + heading.len() + 2..];
        // Up to the next heading of the same level or above.
        let end = body
            .match_indices('\n')
            .map(|(i, _)| i + 1)
            .find(|&i| {
                let line = &body[i..];
                line.starts_with("## ") || (level == "###" && line.starts_with("### "))
            })
            .unwrap_or(body.len());
        println!();
        print!("{}", strip_links(body[..end].trim_matches('\n')));
        println!();
    }
    Ok(())
}

/// Whether Verilog and SystemVerilog files get `rule`, and what it
/// reports there: its row in the table of the lint reference.
fn verilog_note(doc: &str, rule: &vfl_lint::Rule) -> String {
    if !rule.verilog() {
        return "Verilog and SystemVerilog: no, VHDL only".to_owned();
    }
    if rule.id.starts_with("verilog/") {
        return "Verilog and SystemVerilog: yes, and only them".to_owned();
    }
    let section = doc.split("\n## Verilog and SystemVerilog\n").nth(1);
    let row = section
        .into_iter()
        .flat_map(str::lines)
        .find(|l| l.starts_with("| ") && l.contains(&format!("[`{}`]", rule.id)));
    match row.and_then(|r| r.trim_end_matches('|').rsplit(" | ").next()) {
        Some(text) => format!("Verilog and SystemVerilog: {}", strip_links(text.trim())),
        None => "Verilog and SystemVerilog: yes".to_owned(),
    }
}

/// `[text](target)` written as `text`.
fn strip_links(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|i| open + i) else {
            break;
        };
        let Some(end) = rest[close..].find(')').map(|i| close + i) else {
            break;
        };
        if rest[open + 1..close].contains(['[', '\n']) {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
            continue;
        }
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn show_config(path: &Path) -> Result<()> {
    let path = &absolute(path)?;
    let dir = config_dir(path);
    let chain = vfl_config::config_chain(dir)?;
    if chain.is_empty() {
        println!("# no config file found; showing defaults");
    }
    for file in &chain {
        println!("# from {}", file.display());
    }
    let config = vfl_config::load_layered(&chain)?;
    print!("{}", toml::to_string_pretty(&config)?);
    // What the tool files add is not in any config file. They are looked
    // for only where Verilog files are checked: it takes a walk of the
    // project.
    if config.verilog.full() {
        let root = find_root(dir).dir;
        let root_config = vfl_config::load_for_dir(&root);
        vfl_project::read_tool_settings(&root, root_config.as_ref().unwrap_or(&config));
        show_tool_settings(&root, "# from tool files: ", &|text| text);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_file_writes_through_links_and_keeps_read_only_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.vhd");
        std::fs::write(&file, "old").unwrap();
        #[cfg(unix)]
        let path = {
            let link = dir.path().join("link.vhd");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let path = file.clone();
        replace_file(&path, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert!(!std::fs::symlink_metadata(&file).unwrap().is_symlink());
        #[cfg(unix)]
        assert!(std::fs::symlink_metadata(&path).unwrap().is_symlink());

        let mut readonly = std::fs::metadata(&file).unwrap().permissions();
        readonly.set_readonly(true);
        std::fs::set_permissions(&file, readonly).unwrap();
        assert!(replace_file(&file, b"other").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    }
}
