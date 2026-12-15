//! Configurable VHDL and Verilog linter.
//!
//! [`lint`] runs every enabled rule over the files of an [`Analysis`]:
//! syntax errors, the semantic checks of `vfl-sema` (`sema/*`), style rules
//! that look at one file (`style/*`) and naming conventions (`naming/*`).
//! Verilog and SystemVerilog files get the rules of the [`verilog`]
//! module, which share the VHDL rules' ids where they mean the same and
//! add `verilog/*` ones.
//! Each rule's level comes from the file's `[lint]` config (a preset plus
//! per-rule overrides), and `-- vfl-ignore` comments silence findings.
//! [`lint_cached`] reuses the findings of files nothing changed for. Some
//! findings carry a [`Fix`]; [`apply_fixes`] applies them. [`report`]
//! prints the result for people, tools and CI.

pub mod hazards;
pub mod naming;
pub mod report;
pub mod rules;
mod structure;
mod style;
mod suppress;
pub mod vendor;
mod verilog;
mod waiver;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use vfl_config::{Config, Level};
use vfl_sema::{Analysis, FileId};
use vfl_syntax::green_walk::ChildTokens;
use vfl_syntax::{GreenNode, SyntaxError, TextRange};

pub use hazards::{Target, Vendor};
pub use rules::{NAMING_KINDS, RULES, Rule, VERILOG_NAMING_KINDS};
pub use suppress::{Suppressions, matches as rule_matches};
/// What a Verilog design unit declares and how its names are used: the
/// editor features resolve names as the rules do.
pub use verilog::scope as verilog_scope;
pub use vfl_sema::{Edit, Fix};

/// A problem found by a rule, before its level is applied.
#[derive(Debug, Clone)]
pub struct Finding {
    pub rule: &'static str,
    pub range: TextRange,
    pub message: String,
    pub fix: Option<Fix>,
    /// For a naming finding: a name for the declaration that follows the
    /// convention, which editors offer to rename it to everywhere.
    pub rename: Option<String>,
    /// Another way to fix it, which editors offer beside `fix`.
    pub also: Option<Fix>,
}

impl Finding {
    pub fn new(rule: &'static str, range: TextRange, message: impl Into<String>) -> Self {
        Finding {
            rule,
            range,
            message: message.into(),
            fix: None,
            rename: None,
            also: None,
        }
    }

    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self
    }
}

/// A reported problem.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub rule: &'static str,
    pub level: Level,
    pub file: FileId,
    pub range: TextRange,
    pub message: String,
    pub fix: Option<Fix>,
    /// For a naming problem: a name that follows the convention, to rename
    /// the declaration to everywhere (not applied by `--fix`).
    pub rename: Option<String>,
    /// Another way to fix it, which editors offer beside `fix` (not
    /// applied by `--fix`).
    pub also: Option<Fix>,
}

/// What [`lint`] needs to know about one file.
pub struct FileSettings<'a> {
    pub file: FileId,
    pub syntax_errors: &'a [SyntaxError],
    pub config: &'a Config,
    /// For a Verilog file, its syntax tree. The Verilog rules read what
    /// the other Verilog files given declare (packages, modules), so a
    /// project's Verilog files are best linted together.
    pub verilog: Option<&'a vfl_verilog_syntax::Parse>,
    /// The project root, which the file patterns of `[[lint.waiver]]` are
    /// relative to. Without it they match the path at any depth.
    pub root: Option<&'a Path>,
    /// What the library sources of the project disagree about, shown in
    /// this file, as [`library_conflicts`] gives it: reported as
    /// `project/library-conflict`.
    pub library_conflicts: &'a [(TextRange, String)],
    /// What the project's vendor files say about the target device and
    /// its clocks ([`Target::load`]), for `vendor/inference` and
    /// `sema/logic-depth`.
    pub target: Option<&'a Target>,
}

/// The rule reporting files the library sources of a project disagree
/// about.
pub const LIBRARY_CONFLICT: &str = "project/library-conflict";

/// The `project/library-conflict` messages of `project`, by the file
/// they are shown in: the file the sources disagree about, and where the
/// opinions set aside come from (a list's entry for it, a reference).
/// `text` gives a file's text (the open editor's, or from disk).
pub fn library_conflicts(
    project: &vfl_project::Project,
    text: impl Fn(&Path) -> Option<String>,
) -> FxHashMap<PathBuf, Vec<(TextRange, String)>> {
    let mut out: FxHashMap<PathBuf, Vec<(TextRange, String)>> = FxHashMap::default();
    for conflict in &project.library_conflicts {
        let mut at = |path: &Path, (range, message)| {
            out.entry(path.to_owned())
                .or_default()
                .push((range, message));
        };
        at(
            &conflict.path,
            (TextRange::empty(0.into()), conflict.message()),
        );
        let base = (conflict.path.file_name()).map(|n| n.to_string_lossy().to_lowercase());
        for (origin, _) in &conflict.set_aside {
            let (path, needle) = match origin {
                vfl_project::Origin::List(list) => (list, base.clone()),
                vfl_project::Origin::Reference {
                    file,
                    library,
                    unit,
                } => (file, Some(format!("{library}.{unit}"))),
            };
            let range = needle
                .zip(text(path))
                .and_then(|(needle, text)| find_word(&text, &needle))
                .unwrap_or_else(|| TextRange::empty(0.into()));
            at(path, (range, conflict.message_at(origin)));
        }
    }
    out
}

/// The first place `needle` (lower case) is written in `text`, in any case,
/// not inside a longer name.
fn find_word(text: &str, needle: &str) -> Option<TextRange> {
    let lower = text.to_ascii_lowercase();
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    lower.match_indices(needle).find_map(|(i, _)| {
        let end = i + needle.len();
        (!word(lower[..i].chars().next_back()) && !word(lower[end..].chars().next()))
            .then(|| TextRange::new((i as u32).into(), (end as u32).into()))
    })
}

/// The diagnostics of a lint run, sorted by file and position, and
/// problems with the configuration (unknown rules, bad options).
#[derive(Debug, Default)]
pub struct LintResult {
    pub diagnostics: Vec<Diagnostic>,
    pub config_errors: Vec<String>,
}

/// Lints `files` of `analysis`.
pub fn lint(analysis: &Analysis, files: &[FileSettings]) -> LintResult {
    lint_cached(analysis, files, &mut LintCache::default())
}

/// The findings of a previous lint run, per file.
#[derive(Default)]
pub struct LintCache {
    files: FxHashMap<PathBuf, CachedFile>,
    /// What each Verilog file declares for the others, by its tree.
    exports: FxHashMap<PathBuf, (GreenNode, Arc<verilog::Exports>)>,
}

struct CachedFile {
    green: GreenNode,
    /// A Verilog file's tree, and what its findings depend on in the
    /// other files.
    verilog: Option<(GreenNode, u64)>,
    config: Config,
    library_conflicts: Vec<(TextRange, String)>,
    target: Option<Target>,
    sema: Vec<vfl_sema::Diagnostic>,
    diagnostics: Vec<Diagnostic>,
    errors: Vec<String>,
}

/// Like [`lint`], but reuses a file's findings from `cache` when its tree,
/// its config, its semantic diagnostics and its declarations are the same
/// as in the run that filled the cache; then updates the cache.
pub fn lint_cached(
    analysis: &Analysis,
    files: &[FileSettings],
    cache: &mut LintCache,
) -> LintResult {
    // `project/constant-port` looks at every instance of the project:
    // once per run, and only when a file has it on. Its findings count as
    // semantic diagnostics, so that a file's cached findings are reused
    // only while they are the same.
    let constant_ports = if files
        .iter()
        .any(|s| rules::level(&s.config.lint, vfl_sema::codes::CONSTANT_PORT) != Level::Off)
    {
        analysis.constant_ports()
    } else {
        Vec::new()
    };
    let mut sema: FxHashMap<FileId, Vec<&vfl_sema::Diagnostic>> = FxHashMap::default();
    for d in analysis.diagnostics().iter().chain(&constant_ports) {
        sema.entry(d.file).or_default().push(d);
    }
    // What the Verilog files declare, reused for unchanged trees. A VHDL
    // project skips all of it.
    let any_verilog = files.iter().any(|s| s.verilog.is_some());
    let exports: Vec<(PathBuf, Arc<verilog::Exports>)> = if any_verilog {
        files
            .par_iter()
            .filter_map(|settings| {
                let parse = settings.verilog?;
                let path = &analysis.files()[settings.file as usize].path;
                let exports = match cache.exports.get(path) {
                    Some((green, exports)) if std::ptr::eq(&**green, &**parse.green()) => {
                        exports.clone()
                    }
                    _ => Arc::new(verilog::Exports::new(parse)),
                };
                Some((path.clone(), exports))
            })
            .collect()
    } else {
        Vec::new()
    };
    if any_verilog || !cache.exports.is_empty() {
        cache.exports = files
            .iter()
            .filter_map(|s| s.verilog)
            .zip(&exports)
            .map(|(parse, (path, e))| (path.clone(), (parse.green().clone(), e.clone())))
            .collect();
    }
    let project = any_verilog.then(|| verilog::Project::new(analysis, exports.clone()));
    // What each Verilog file sees of the others, for reuse.
    let dependencies: FxHashMap<FileId, u64> = match &project {
        Some(project) => files
            .iter()
            .filter(|s| s.verilog.is_some())
            .zip(&exports)
            .map(|(s, (path, e))| {
                let lint = &s.config.lint;
                let public = rules::level(lint, vfl_sema::codes::UNUSED_SUBPROGRAM) != Level::Off
                    && rules::bool_option(
                        lint,
                        vfl_sema::codes::UNUSED_SUBPROGRAM,
                        "public",
                        false,
                    ) == Ok(true);
                (s.file, project.dependencies(path, e, public))
            })
            .collect(),
        None => FxHashMap::default(),
    };
    let verilog_key = |settings: &FileSettings| {
        settings
            .verilog
            .map(|parse| (parse.green().clone(), dependencies[&settings.file]))
    };
    // Which files can reuse their findings.
    let reuse: Vec<bool> = files
        .par_iter()
        .map(|settings| {
            let file = &analysis.files()[settings.file as usize];
            let file_sema = sema.get(&settings.file).map(Vec::as_slice).unwrap_or(&[]);
            let key = verilog_key(settings);
            cache.files.get(&file.path).is_some_and(|cached| {
                std::ptr::eq(&*cached.green, &*file.green)
                    && match (&cached.verilog, &key) {
                        (Some((g, d)), Some((green, deps))) => {
                            std::ptr::eq(&**g, &**green) && d == deps
                        }
                        (None, None) => true,
                        _ => false,
                    }
                    && cached.config == *settings.config
                    && cached.library_conflicts == settings.library_conflicts
                    && cached.target.as_ref() == settings.target
                    && cached.sema.len() == file_sema.len()
                    && cached.sema.iter().zip(file_sema).all(|(a, b)| a == *b)
                    && !analysis.file_reanalyzed(settings.file)
            })
        })
        .collect();
    // The declarations of the files to lint again.
    let relint: FxHashSet<FileId> = files
        .iter()
        .zip(&reuse)
        .filter(|(_, reuse)| !**reuse)
        .map(|(settings, _)| settings.file)
        .collect();
    let decls: FxHashMap<FileId, Vec<&vfl_sema::Decl>> = relint
        .iter()
        .map(|&file| {
            let decls = analysis
                .file_units(file)
                .flat_map(|unit| analysis.unit_decls(unit))
                .collect();
            (file, decls)
        })
        .collect();
    let results: Vec<(Vec<Diagnostic>, Vec<String>, Option<CachedFile>)> = files
        .par_iter()
        .zip(&reuse)
        .map(|(settings, &reuse)| {
            let file = &analysis.files()[settings.file as usize];
            let file_sema = sema.get(&settings.file).map(Vec::as_slice).unwrap_or(&[]);
            if reuse {
                let cached = &cache.files[&file.path];
                let mut diagnostics = cached.diagnostics.clone();
                for d in &mut diagnostics {
                    d.file = settings.file;
                }
                return (diagnostics, cached.errors.clone(), None);
            }
            let (diagnostics, errors) = lint_file(
                analysis,
                settings,
                file_sema,
                decls.get(&settings.file).map(Vec::as_slice).unwrap_or(&[]),
                project.as_ref(),
            );
            let cached = CachedFile {
                green: file.green.clone(),
                verilog: verilog_key(settings),
                config: settings.config.clone(),
                library_conflicts: settings.library_conflicts.to_vec(),
                target: settings.target.cloned(),
                sema: file_sema.iter().map(|d| (*d).clone()).collect(),
                diagnostics: diagnostics.clone(),
                errors: errors.clone(),
            };
            (diagnostics, errors, Some(cached))
        })
        .collect();
    let mut out = LintResult::default();
    let mut kept: FxHashMap<PathBuf, CachedFile> = FxHashMap::default();
    for ((diagnostics, errors, cached), settings) in results.into_iter().zip(files) {
        let path = &analysis.files()[settings.file as usize].path;
        match cached {
            Some(cached) => {
                kept.insert(path.clone(), cached);
            }
            None => {
                if let Some(cached) = cache.files.remove(path) {
                    kept.insert(path.clone(), cached);
                }
            }
        }
        out.diagnostics.extend(diagnostics);
        for e in errors {
            if !out.config_errors.contains(&e) {
                out.config_errors.push(e);
            }
        }
    }
    cache.files = kept;
    out.diagnostics
        .sort_by_key(|d| (d.file, d.range.start(), d.range.end(), d.rule));
    out
}

fn lint_file(
    analysis: &Analysis,
    settings: &FileSettings,
    sema: &[&vfl_sema::Diagnostic],
    decls: &[&vfl_sema::Decl],
    project: Option<&verilog::Project>,
) -> (Vec<Diagnostic>, Vec<String>) {
    let file = &analysis.files()[settings.file as usize];
    let lint_config = &settings.config.lint;
    let mut errors: Vec<String> = rules::unknown_rules(lint_config)
        .into_iter()
        .map(|id| format!("unknown lint rule `{id}`"))
        .chain(rules::unknown_options(lint_config))
        .collect();
    let mut levels: FxHashMap<&str, Level> = FxHashMap::default();
    let mut level = |id: &str| -> Level {
        *levels
            .entry(rules::find(id).map_or("naming", |r| r.id))
            .or_insert_with(|| rules::level(lint_config, id))
    };
    let enabled_cache: FxHashMap<&'static str, bool> = RULES
        .iter()
        .map(|r| (r.id, rules::rule_level(lint_config, r) != Level::Off))
        .collect();
    let enabled = |id: &str| enabled_cache.get(id).copied().unwrap_or(false);

    let mut findings = Vec::new();
    if enabled(LIBRARY_CONFLICT) {
        for (range, message) in settings.library_conflicts {
            findings.push(Finding::new(LIBRARY_CONFLICT, *range, message));
        }
    }
    for error in settings.syntax_errors {
        findings.push(Finding::new(
            "syntax/error",
            error.range,
            error.message.clone(),
        ));
    }
    // Computed on demand: it costs nothing where the rule is off.
    let branches = if enabled(vfl_sema::codes::MISSING_BRANCH_ASSIGNMENT) {
        let clocked = rules::clocked_branches(lint_config).unwrap_or_else(|error| {
            errors.push(error);
            false
        });
        analysis.missing_branch_assignments(
            settings.file,
            clocked,
            settings.config.generate.placeholder(),
        )
    } else {
        vfl_sema::MissingBranches::default()
    };
    // Computed on demand too.
    let multiple = if enabled(vfl_sema::codes::MULTIPLE_DRIVERS) {
        Some(
            rules::resolved_drivers(lint_config).unwrap_or_else(|error| {
                errors.push(error);
                vfl_sema::ResolvedDrivers::default()
            }),
        )
    } else {
        None
    };
    let drivers = analysis.driver_checks(
        settings.file,
        vfl_sema::DriverChecks {
            multiple,
            loops: enabled(vfl_sema::codes::COMBINATIONAL_LOOP),
        },
    );
    // Computed on demand too, each check only when its rule is on.
    let code = analysis.code_checks(
        settings.file,
        &code_checks(lint_config, &enabled, &mut errors),
    );
    // And the hazard checks.
    let hazards = analysis.hazard_checks(
        settings.file,
        &hazards::checks(lint_config, &enabled, settings.target, &mut errors),
    );
    // Computed on demand too.
    let extra = if vfl_sema::extra_codes::ALL.iter().any(|id| enabled(id)) {
        analysis.extra_checks(settings.file, &enabled, settings.config.standard())
    } else {
        Vec::new()
    };
    // A latch that a missing branch assignment explains is reported as the
    // latter only.
    let explained = |d: &vfl_sema::Diagnostic| {
        d.code == vfl_sema::codes::INFERRED_LATCH && branches.latches.contains(&d.range)
    };
    for d in sema
        .iter()
        .copied()
        .filter(|d| !explained(d))
        .chain(&branches.diagnostics)
        .chain(&drivers)
        .chain(&code)
        .chain(&hazards)
        .chain(&extra)
    {
        let code = d.code;
        let mut finding = Finding::new(code, d.range, d.message.clone());
        finding.fix = d.fix.clone();
        finding.also = d.also.clone();
        findings.push(finding);
    }
    let max_line_length = rules::options(lint_config, "style/line-length")
        .and_then(|o| o.get("max"))
        .and_then(|v| v.as_integer())
        .map_or(120, |v| v.max(1) as usize);
    if let Err(error) = rules::undeclared(lint_config) {
        errors.push(error);
    }
    let (conventions, naming_errors) = naming::conventions(lint_config);
    errors.extend(naming_errors);
    let waivers =
        waiver::Waivers::new(&lint_config.waivers, &file.path, settings.root, &mut errors);
    let suppressions = match (settings.verilog, project) {
        (Some(parse), Some(project)) => {
            // A file that is not there defines nothing: say so.
            for file in &settings.config.verilog.define_files {
                if settings.root.is_some_and(|root| !root.join(file).is_file()) {
                    errors.push(format!(
                        "`define_files` of `[verilog]`: there is no file `{file}`"
                    ));
                }
            }
            let root = parse.syntax();
            // The options of the style rules Verilog shares with VHDL.
            let shared = |id: &str| {
                !matches!(id, "style/port-order" | "style/shared-variable") && enabled(id)
            };
            let options = StyleOptions::new(settings.config, &shared, &mut errors);
            let structure_options = structure_options(lint_config, &enabled, &mut errors);
            let systemverilog = vfl_project::verilog_standard(settings.config, &file.path)
                .is_none_or(|standard| standard.as_str().starts_with("1800"));
            verilog::check(
                &verilog::Context {
                    text: &file.text,
                    root: &root,
                    parse,
                    path: &file.path,
                    includes: parse.includes(),
                    project,
                    max_line_length,
                    indent: settings.config.format.indent as usize,
                    conventions: &conventions,
                    lint: lint_config,
                    parses: (settings.syntax_errors.iter())
                        .all(vfl_verilog_syntax::is_label_mismatch),
                    systemverilog,
                    magic_allow: &options.magic_allow,
                    header: options.header.as_ref(),
                    structure: &structure_options,
                },
                enabled,
                &mut findings,
            );
            let pragmas = settings.config.verilog.verilator_pragmas;
            Suppressions::verilog(&root, &file.text, &file.line_index, pragmas)
        }
        _ => {
            let root = file.syntax();
            let options = StyleOptions::new(settings.config, &enabled, &mut errors);
            style::check(
                &style::StyleContext {
                    text: &file.text,
                    root: &root,
                    file_stem: file
                        .path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned()),
                    extension: file
                        .path
                        .extension()
                        .map(|s| s.to_string_lossy().into_owned()),
                    max_line_length,
                    indent: settings.config.format.indent as usize,
                    standard: settings.config.standard(),
                    magic_allow: &options.magic_allow,
                    header: options.header.as_ref(),
                    clocks: options.clocks.as_ref(),
                    resets: options.resets.as_ref(),
                },
                enabled,
                &mut findings,
            );
            let structure_options = structure_options(lint_config, &enabled, &mut errors);
            structure::check(
                &style::StyleContext {
                    text: &file.text,
                    root: &root,
                    file_stem: None,
                    extension: None,
                    max_line_length,
                    indent: settings.config.format.indent as usize,
                    standard: settings.config.standard(),
                    magic_allow: &[],
                    header: None,
                    clocks: None,
                    resets: None,
                },
                &structure_options,
                enabled,
                &mut findings,
            );
            if enabled(structure::SECONDARY_UNIT_FILE) {
                secondary_unit_files(analysis, settings.file, &mut findings);
            }
            for finding in &mut findings {
                if finding.rule == "style/positional-association" {
                    finding.fix = name_formals(analysis, settings.file, &root, finding.range);
                }
            }
            // Shared variables of protected types are reported only with
            // the `protected` option.
            if enabled("style/shared-variable") && !options.protected_shared {
                findings.retain(|f| {
                    f.rule != "style/shared-variable"
                        || !protected_variable(decls, analysis, f.range)
                });
            }
            // A `case` that `sema/incomplete-case` reports is not reported
            // again: its safe `when others => null;` would hide that error.
            if enabled("style/case-others") {
                let incomplete: Vec<TextRange> = (findings.iter())
                    .filter(|f| f.rule == vfl_sema::codes::INCOMPLETE_CASE)
                    .map(|f| f.range)
                    .collect();
                if !incomplete.is_empty() {
                    findings.retain(|f| {
                        f.rule != "style/case-others" || !incomplete.contains(&f.range)
                    });
                }
            }
            naming::check(decls, &file.text, &root, &conventions, &mut findings);
            if enabled(hazards::LAYERING) {
                hazards::layering(
                    analysis,
                    settings.file,
                    &root,
                    settings.root,
                    lint_config,
                    &mut errors,
                    &mut findings,
                );
            }
            if enabled(hazards::STALE_REFERENCE) {
                hazards::stale_references(
                    analysis,
                    settings.file,
                    &root,
                    settings.config,
                    &mut findings,
                );
            }
            Suppressions::new(&root, &file.text, &file.line_index)
        }
    };
    // Syntax errors come first: the other rules read a tree the parser had
    // to patch up, so until the file parses they only add noise. A Verilog
    // end label naming another construct leaves the tree whole.
    let broken = match settings.verilog {
        Some(_) => !(settings.syntax_errors.iter()).all(vfl_verilog_syntax::is_label_mismatch),
        None => !settings.syntax_errors.is_empty(),
    };
    // With `syntax/error` off, the other rules are all there is to see.
    if broken && enabled("syntax/error") {
        findings.retain(|f| f.rule == "syntax/error" || f.rule == LIBRARY_CONFLICT);
    }

    let mut out = Vec::new();
    for finding in findings {
        let level = if finding.rule.starts_with("naming/") {
            rules::level(lint_config, finding.rule)
        } else {
            level(finding.rule)
        };
        if level == Level::Off {
            continue;
        }
        let line = file
            .line_index
            .line_col(&file.text, finding.range.start())
            .line;
        if suppressions.suppressed(finding.rule, line)
            || !waivers.is_empty() && waivers.waived(finding.rule, line, &finding.message)
        {
            continue;
        }
        out.push(Diagnostic {
            rule: finding.rule,
            level,
            file: settings.file,
            range: finding.range,
            message: finding.message,
            fix: finding.fix,
            rename: finding.rename,
            also: finding.also,
        });
    }
    (out, errors)
}

/// The options of the structure rules that are on.
fn structure_options(
    config: &vfl_config::LintConfig,
    enabled: &impl Fn(&str) -> bool,
    errors: &mut Vec<String>,
) -> structure::Options {
    let list = |id: &str, key: &str, default: &[&str], errors: &mut Vec<String>| -> Vec<String> {
        if !enabled(id) {
            return Vec::new();
        }
        match rules::options(config, id).and_then(|o| o.get(key)) {
            None => default.iter().map(|s| s.to_string()).collect(),
            Some(toml::Value::Array(values)) => values
                .iter()
                .filter_map(|v| match v.as_str() {
                    Some(s) => Some(s.to_ascii_lowercase()),
                    None => {
                        errors.push(format!("`{key}` of `{id}` must be a list of strings"));
                        None
                    }
                })
                .collect(),
            Some(_) => {
                errors.push(format!("`{key}` of `{id}` must be a list of strings"));
                Vec::new()
            }
        }
    };
    let max_depth =
        match rules::options(config, structure::NESTING_DEPTH).and_then(|o| o.get("max")) {
            None => 5,
            Some(v) => match v.as_integer() {
                Some(n) if n >= 1 => n as usize,
                _ => {
                    errors.push(format!(
                        "`max` of `{}` must be a positive integer",
                        structure::NESTING_DEPTH
                    ));
                    5
                }
            },
        };
    let ascending = match rules::string_option(config, structure::RANGE_DIRECTION, "direction") {
        Ok(None) | Ok(Some("downto")) => false,
        Ok(Some("to")) => true,
        Ok(Some(_)) | Err(_) => {
            errors.push(format!(
                "`direction` of `{}` must be \"to\" or \"downto\"",
                structure::RANGE_DIRECTION
            ));
            false
        }
    };
    structure::Options {
        max_depth,
        ascending,
        keywords: list(structure::PROHIBITED, "keywords", &[], errors),
        operators: list(structure::PROHIBITED, "operators", &[], errors),
        attributes: list(structure::PROHIBITED, "attributes", &[], errors),
        pragmas: list(structure::PROHIBITED, "pragmas", &[], errors),
        labels: list(structure::MISSING_LABEL, "statements", &["loop"], errors),
    }
}

/// `style/secondary-unit-file`: an architecture or package body in
/// another file than its entity or package, in a file whose name does
/// not name it.
fn secondary_unit_files(analysis: &Analysis, file: FileId, out: &mut Vec<Finding>) {
    use vfl_sema::DeclKind;
    let path = &analysis.files()[file as usize].path;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    for unit in analysis.file_units(file) {
        let info = &analysis.units()[unit as usize];
        let primary_kind = match info.kind {
            DeclKind::Architecture => DeclKind::Entity,
            DeclKind::PackageBody => DeclKind::Package,
            _ => continue,
        };
        let Some(primary) = info.primary.as_deref() else {
            continue;
        };
        let same_file = analysis.units().iter().any(|u| {
            u.kind == primary_kind
                && u.name == primary
                && u.library == info.library
                && u.file == file
        });
        let exists = analysis
            .units()
            .iter()
            .any(|u| u.kind == primary_kind && u.name == primary && u.library == info.library);
        if !same_file && exists && !stem.contains(primary) {
            out.push(Finding::new(
                structure::SECONDARY_UNIT_FILE,
                info.name_range,
                format!(
                    "`{}` is not in the file of its {} `{primary}`, and this file's name does not say whose it is",
                    info.name,
                    if primary_kind == DeclKind::Entity { "entity" } else { "package" }
                ),
            ));
        }
    }
}

/// The options of the style rules that are on.
#[derive(Default)]
struct StyleOptions {
    magic_allow: Vec<i64>,
    header: Option<regex::Regex>,
    clocks: Option<regex::Regex>,
    resets: Option<regex::Regex>,
    protected_shared: bool,
}

impl StyleOptions {
    fn new(config: &Config, enabled: &impl Fn(&str) -> bool, errors: &mut Vec<String>) -> Self {
        let lint = &config.lint;
        let mut out = StyleOptions::default();
        if let Some(Err(e)) = lint.ignore_file_zone.as_deref().map(regex::Regex::new) {
            errors.push(format!(
                "`ignore_file_zone` of `[lint]` is not a valid pattern: {e}"
            ));
        }
        let regex = |id: &str, key: &str, default: Option<&str>, errors: &mut Vec<String>| {
            let pattern = match rules::string_option(lint, id, key) {
                Ok(p) => p.or(default),
                Err(e) => {
                    errors.push(e);
                    default
                }
            };
            match pattern.map(regex::Regex::new) {
                Some(Ok(r)) => Some(r),
                Some(Err(e)) => {
                    errors.push(format!("`{key}` of `{id}` is not a valid pattern: {e}"));
                    None
                }
                None => None,
            }
        };
        if enabled("style/magic-number") {
            out.magic_allow = rules::magic_number_allow(lint).unwrap_or_else(|e| {
                errors.push(e);
                vec![0, 1, 2]
            });
        }
        if enabled("style/file-header") {
            out.header = regex("style/file-header", "pattern", None, errors);
            if rules::string_option(lint, "style/file-header", "pattern") == Ok(None) {
                errors.push("`style/file-header` needs a `pattern` option".into());
            }
        }
        if enabled("style/port-order") {
            out.clocks = regex(
                "style/port-order",
                "clocks",
                Some(&config.generate.clock_pattern),
                errors,
            );
            out.resets = regex(
                "style/port-order",
                "resets",
                Some(&config.generate.reset_pattern),
                errors,
            );
        }
        if enabled("style/shared-variable") {
            out.protected_shared =
                rules::bool_option(lint, "style/shared-variable", "protected", false)
                    .unwrap_or_else(|e| {
                        errors.push(e);
                        false
                    });
        }
        out
    }
}

/// Whether the shared variable declared at `range` has a protected type.
fn protected_variable(decls: &[&vfl_sema::Decl], analysis: &Analysis, range: TextRange) -> bool {
    use vfl_sema::{DeclKind, TypeDef};
    let Some(decl) = decls
        .iter()
        .find(|d| d.kind == DeclKind::Variable && range.contains_range(d.range))
    else {
        return false;
    };
    let mut mark = decl.subtype;
    for _ in 0..16 {
        let Some(d) = mark.and_then(|m| analysis.decl(m)) else {
            return false;
        };
        match d.kind {
            DeclKind::Subtype => mark = d.subtype,
            DeclKind::Type => {
                return matches!(d.type_def.as_deref(), Some(TypeDef::Protected));
            }
            _ => return false,
        }
    }
    false
}

/// Which of the on-demand checks of `vfl-sema` to run, with their options;
/// a bad option is added to `errors` and its default used.
fn code_checks(
    config: &vfl_config::LintConfig,
    enabled: &impl Fn(&str) -> bool,
    errors: &mut Vec<String>,
) -> vfl_sema::CodeChecks {
    use vfl_sema::codes;
    let mut option = |id: &str, key: &str, default: bool| {
        if !enabled(id) {
            return default;
        }
        rules::bool_option(config, id, key, default).unwrap_or_else(|error| {
            errors.push(error);
            default
        })
    };
    vfl_sema::CodeChecks {
        index_range: enabled(codes::INDEX_RANGE),
        range_generics: option(codes::INDEX_RANGE, "generics", true),
        value_range: enabled(codes::VALUE_RANGE),
        unreachable_code: enabled(codes::UNREACHABLE_CODE),
        constant_condition: enabled(codes::CONSTANT_CONDITION),
        condition_constants: option(codes::CONSTANT_CONDITION, "constants", false),
        unused_subprogram: enabled(codes::UNUSED_SUBPROGRAM),
        public_subprograms: option(codes::UNUSED_SUBPROGRAM, "public", false),
        comparison_width: enabled(codes::COMPARISON_WIDTH),
        comparison_generics: option(codes::COMPARISON_WIDTH, "generics", true),
        width_mismatch: enabled(codes::WIDTH_MISMATCH),
        width_generics: option(codes::WIDTH_MISMATCH, "generics", true),
        synthesis_delay: enabled(codes::SYNTHESIS_DELAY),
        synthesis_file_io: enabled(codes::SYNTHESIS_FILE_IO),
        synthesis_loop: enabled(codes::SYNTHESIS_LOOP),
        synthesis_initial_value: enabled(codes::SYNTHESIS_INITIAL_VALUE),
        synthesis_real_port: enabled(codes::SYNTHESIS_REAL_PORT),
        identifier_case: enabled(codes::IDENTIFIER_CASE),
        case_libraries: option(codes::IDENTIFIER_CASE, "libraries", false),
    }
}

/// Names the formals of the positional associations of the generic or
/// port map at `range`, from the instantiated entity or component.
fn name_formals(
    analysis: &Analysis,
    file: FileId,
    root: &vfl_syntax::SyntaxNode,
    range: TextRange,
) -> Option<Fix> {
    use vfl_sema::{DeclKind, Target};
    use vfl_syntax::SyntaxKind;
    let map = root.covering_element(range).into_node()?;
    let statement = map.parent()?;
    let ports = map.kind() == SyntaxKind::PORT_MAP_ASPECT;
    let reference_at = |range: TextRange| {
        analysis.file_units(file).find_map(|unit| {
            let refs = analysis.unit_references(unit);
            let i = refs.partition_point(|r| r.range.start() < range.start());
            refs[i..].iter().find(|r| r.range == range)
        })
    };
    // The unit's name comes before the maps.
    let unit = statement
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.text_range().end() <= map.text_range().start())
        .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
        .filter_map(|t| reference_at(t.text_range()))
        .flat_map(|r| r.targets.iter())
        .find_map(|t| match t {
            Target::Decl(id) => analysis
                .decl(*id)
                .filter(|d| matches!(d.kind, DeclKind::Entity | DeclKind::Component)),
            _ => None,
        })?;
    let formals: Vec<&str> = unit
        .members
        .as_ref()?
        .iter()
        .filter_map(|m| analysis.decl(m))
        .filter(|d| match d.kind {
            DeclKind::Port { .. } => ports,
            DeclKind::Generic { .. }
            | DeclKind::GenericType
            | DeclKind::GenericSubprogram
            | DeclKind::GenericPackage => !ports,
            _ => false,
        })
        .map(|d| d.spelling.as_str())
        .collect();
    let elements: Vec<vfl_syntax::SyntaxNode> = map
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
        .filter(|n| n.parent().and_then(|p| p.parent()).as_ref() == Some(&map))
        .collect();
    let mut edits = Vec::new();
    for (i, element) in elements.iter().enumerate() {
        if element.has_child(|k| k == SyntaxKind::ARROW) {
            continue;
        }
        let formal = formals.get(i)?;
        let start = element.first_token()?;
        let start = if start.kind().is_trivia() {
            element
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| !t.kind().is_trivia())?
        } else {
            start
        };
        edits.push(Edit {
            range: TextRange::empty(start.text_range().start()),
            text: format!("{formal} => "),
        });
    }
    (!edits.is_empty()).then(|| Fix {
        title: "Name the formals".into(),
        edits,
        safe: true,
    })
}

/// Analyzes a loaded project: every readable file with its inferred
/// libraries.
pub fn analyze(project: &vfl_project::Project) -> Analysis {
    Analysis::with_stubs(
        analysis_inputs(project),
        foreign_inputs(project),
        &project.vendor_stubs(),
    )
}

/// Analyzes a new version of a project, reusing what `previous` found for
/// the units the changes cannot affect. `previous` is consumed so that
/// what the new analysis does not reuse is freed while it is built.
pub fn reanalyze(project: &vfl_project::Project, previous: Analysis) -> Analysis {
    previous.into_update_with_stubs(
        analysis_inputs(project),
        foreign_inputs(project),
        &project.vendor_stubs(),
    )
}

/// The Verilog files of a project, whose modules VHDL instantiates.
pub fn foreign_inputs(project: &vfl_project::Project) -> Vec<vfl_sema::ForeignInput> {
    project
        .verilog
        .iter()
        .zip(&project.verilog_libraries)
        .map(|(file, libraries)| vfl_sema::ForeignInput {
            path: file.path.clone(),
            text: file.text.clone(),
            libraries: libraries.iter().map(|(l, _)| l.clone()).collect(),
            modules: file.foreign.clone(),
        })
        .collect()
}

/// The VHDL files of a project, as the analysis takes them.
pub fn analysis_inputs(project: &vfl_project::Project) -> Vec<vfl_sema::FileInput> {
    project
        .files
        .iter()
        .zip(&project.libraries)
        .map(|(file, libraries)| vfl_sema::FileInput {
            path: file.path.clone(),
            text: file.text.clone(),
            green: file.parse.green().clone(),
            libraries: libraries.iter().map(|(l, _)| l.clone()).collect(),
        })
        .collect()
}

/// Whether two edits cannot both be made: their ranges overlap, or one
/// inserts at the edge of or inside what the other replaces.
pub fn edits_overlap(a: TextRange, b: TextRange) -> bool {
    a.start() < b.end() && b.start() < a.end()
        || (b.is_empty() && a.contains_inclusive(b.start()))
        || (a.is_empty() && b.contains_inclusive(a.start()))
}

/// Applies the fixes' edits to `text`, skipping any that overlap an edit
/// already applied. Returns the new text and how many fixes were applied.
pub fn apply_fixes<'a>(text: &str, fixes: impl IntoIterator<Item = &'a Fix>) -> (String, usize) {
    let mut fixes: Vec<&Fix> = fixes.into_iter().filter(|f| !f.edits.is_empty()).collect();
    fixes.sort_by_key(|f| f.edits.iter().map(|e| e.range.start()).min());
    let mut taken: Vec<TextRange> = Vec::new();
    let mut edits: Vec<&Edit> = Vec::new();
    let mut applied = 0;
    for fix in fixes {
        let overlaps = (fix.edits.iter()).any(|e| taken.iter().any(|t| edits_overlap(*t, e.range)));
        if overlaps {
            continue;
        }
        taken.extend(fix.edits.iter().map(|e| e.range));
        edits.extend(&fix.edits);
        applied += 1;
    }
    edits.sort_by_key(|e| (e.range.start(), e.range.end()));
    let mut out = String::with_capacity(text.len());
    let mut at = 0usize;
    for edit in edits {
        let start = usize::from(edit.range.start());
        out.push_str(&text[at..start]);
        out.push_str(&edit.text);
        at = usize::from(edit.range.end());
    }
    out.push_str(&text[at..]);
    (out, applied)
}

#[cfg(test)]
mod tests {
    #[test]
    fn find_word_skips_longer_names() {
        let text = "use Good.Pkg_x.all; use GOOD.PKG.all;";
        let range = super::find_word(text, "good.pkg").unwrap();
        assert_eq!(&text[range], "GOOD.PKG");
        assert!(super::find_word(text, "ood.pkg").is_none());
    }

    use super::*;
    use vfl_syntax::TextSize;

    fn edit(start: u32, end: u32, text: &str) -> Fix {
        Fix {
            title: String::new(),
            edits: vec![Edit {
                range: TextRange::new(TextSize::from(start), TextSize::from(end)),
                text: text.into(),
            }],
            safe: true,
        }
    }

    #[test]
    fn fixes_apply_without_overlap() {
        let fixes = [edit(0, 1, "X"), edit(0, 2, "YY"), edit(4, 4, "!")];
        let (out, applied) = apply_fixes("abcd", &fixes);
        assert_eq!(out, "Xbcd!");
        assert_eq!(applied, 2);
    }
}
