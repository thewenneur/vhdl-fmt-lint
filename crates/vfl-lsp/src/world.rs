//! The server's view of the project: files on disk overlaid with open
//! editor buffers, their analysis and lint results.
//!
//! An edit re-parses only the edited file. Library inference runs again
//! only when the set of files, what a file declares or the library names
//! it refers to, or a library list (`vhdl_ls.toml`, tool files) changed.
//! The analysis then reuses the results of every design unit the edit
//! cannot have affected.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_config::Config;
use vfl_lint::FileSettings;
use vfl_project::{
    Encoding, FileSummary, LibrarySources, Project, ProjectRoot, RootKind, SourceFile, VerilogFile,
    collect_project, collect_sources, decode, find_root, verilog_standard,
};
use vfl_sema::{Analysis, FileId};
use vfl_syntax::{LineIndex, TextSize};

pub struct World {
    pub root: ProjectRoot,
    pub project: Project,
    /// Open documents, by path.
    pub overlays: FxHashMap<PathBuf, String>,
    /// Open documents that are not files of the project.
    outside: FxHashSet<PathBuf>,
    pub analysis: Analysis,
    pub lint: Vec<vfl_lint::Diagnostic>,
    pub config_errors: Vec<String>,
    /// Why the project could not be loaded as configured.
    load_error: Option<String>,
    /// The config files left out because they are invalid, with where
    /// in each the problem is: shown on the file itself.
    pub config_file_errors: Vec<vfl_config::FileError>,
    configs: FxHashMap<PathBuf, Arc<Config>>,
    /// The files over `max-file-size`, by path, as they are analyzed.
    outlines: FxHashMap<PathBuf, Outline>,
    lint_cache: vfl_lint::LintCache,
    /// The target device and clocks the project's vendor files give, read
    /// on the first refresh a rule needs them.
    target: Option<Arc<vfl_lint::Target>>,
    /// The library lists the libraries were last inferred from.
    sources: Option<LibrarySources>,
    /// The path and summary of each file (VHDL, then Verilog) when
    /// libraries were last inferred.
    inferred_from: Vec<(PathBuf, FileSummary)>,
    /// Files whose text changed since the last analysis.
    pub dirty: bool,
    /// The Verilog files that changed since the files that include them
    /// were last parsed, and when the last of them did.
    stale_headers: Vec<PathBuf>,
    stale_since: Option<std::time::Instant>,
    /// The files parsed again that the project does not have yet.
    reparsed: Vec<(Arc<str>, VerilogFile)>,
    /// The semantic tokens last sent, for answering with deltas.
    pub(crate) semantic: crate::semantic::Sent,
    /// Whether every file has the project's config.
    fixed_config: bool,
    /// The editor's settings: `vfl.toml` keys over the config files.
    settings: toml::Table,
    /// The inlay hints the editor's settings turn on or off, whatever the
    /// config says.
    pub(crate) inlay_overrides: crate::inlay::Overrides,
}

/// `path` in the form the editor's file URIs give back, which every path
/// the server compares with the project root has: on Windows, `C:\dir`
/// rather than the `\\?\C:\dir` of a canonical path.
pub fn uri_form(path: &Path) -> PathBuf {
    lsp_types::Url::from_file_path(path)
        .ok()
        .and_then(|uri| uri.to_file_path().ok())
        .unwrap_or_else(|| path.to_owned())
}

impl World {
    /// The `project/library-conflict` messages, by the file they are shown
    /// in. Usually none: decided when the library lists are read.
    pub fn library_conflicts(&self) -> FxHashMap<PathBuf, Vec<(vfl_syntax::TextRange, String)>> {
        if self.project.library_conflicts.is_empty() {
            return FxHashMap::default();
        }
        vfl_lint::library_conflicts(&self.project, |path| {
            match self.project.files.iter().find(|f| f.path == path) {
                Some(file) => Some(file.text.to_string()),
                None => std::fs::read(path).ok().map(|t| vfl_project::decode(t).0),
            }
        })
    }

    pub fn new(root: &Path) -> World {
        World::with_settings(root, toml::Table::new())
    }

    /// Like [`World::new`], with the editor's `settings` (`vfl.toml` keys)
    /// over the config files.
    pub fn with_settings(root: &Path, settings: toml::Table) -> World {
        World::with_progress(root, settings, &|_| {})
    }

    /// Like [`World::with_settings`], telling `progress` how loading the
    /// project goes, from the threads that do it.
    pub fn with_progress(
        root: &Path,
        settings: toml::Table,
        progress: &(dyn Fn(Progress) + Sync),
    ) -> World {
        let root = find_root(root);
        let mut config_file_errors = Vec::new();
        let (project, load_error) = load(&root, &settings, &mut config_file_errors, progress);
        progress(Progress::Analyzing {
            files: project.files.len() + project.verilog.len(),
        });
        let mut world = World {
            load_error,
            config_file_errors,
            root,
            analysis: Analysis::empty(),
            project,
            overlays: FxHashMap::default(),
            outside: FxHashSet::default(),
            lint: Vec::new(),
            config_errors: Vec::new(),
            configs: FxHashMap::default(),
            outlines: FxHashMap::default(),
            lint_cache: vfl_lint::LintCache::default(),
            target: None,
            sources: None,
            inferred_from: Vec::new(),
            dirty: true,
            stale_headers: Vec::new(),
            stale_since: None,
            reparsed: Vec::new(),
            semantic: Default::default(),
            fixed_config: false,
            settings,
            inlay_overrides: Default::default(),
        };
        world.refresh();
        world
    }

    /// A world with no project, for documents that are not saved
    /// anywhere: only open documents are analyzed, with default settings.
    pub fn detached() -> World {
        World::detached_with(Config::default(), false)
    }

    /// A world with no project, whose open documents are analyzed with
    /// `config`, or, unless `everywhere`, the config of their directory
    /// when they are saved somewhere.
    pub fn detached_with(config: Config, everywhere: bool) -> World {
        let root = ProjectRoot {
            dir: PathBuf::new(),
            kind: RootKind::Fallback,
        };
        World {
            fixed_config: everywhere,
            settings: toml::Table::new(),
            project: empty(&root, config),
            load_error: None,
            config_file_errors: Vec::new(),
            root,
            analysis: Analysis::empty(),
            overlays: FxHashMap::default(),
            outside: FxHashSet::default(),
            lint: Vec::new(),
            config_errors: Vec::new(),
            configs: FxHashMap::default(),
            outlines: FxHashMap::default(),
            lint_cache: vfl_lint::LintCache::default(),
            target: None,
            sources: None,
            inferred_from: Vec::new(),
            dirty: true,
            stale_headers: Vec::new(),
            stale_since: None,
            reparsed: Vec::new(),
            semantic: Default::default(),
            inlay_overrides: Default::default(),
        }
    }

    /// Reloads every file from disk, keeping open documents.
    pub fn reload(&mut self) {
        self.configs.clear();
        self.config_file_errors.clear();
        self.root = find_root(&self.root.dir);
        (self.project, self.load_error) = load(
            &self.root,
            &self.settings,
            &mut self.config_file_errors,
            &|_| {},
        );
        self.outside.clear();
        self.sources = None;
        self.inferred_from.clear();
        let overlays: Vec<(PathBuf, String)> = self.overlays.drain().collect();
        for (path, text) in overlays {
            self.set_text(path, text);
        }
        self.dirty = true;
    }

    /// The config for a file. A relative path names a document that is not
    /// saved anywhere, which gets the editor's settings alone (a world with
    /// no project: its config). An invalid config file is left out, as if
    /// it were not there, and reported.
    pub fn config(&mut self, path: &Path) -> &Config {
        let dir = config_dir(path);
        let project = &self.project.config;
        let fixed =
            self.fixed_config || self.root.dir.as_os_str().is_empty() && dir.as_os_str().is_empty();
        let settings = &self.settings;
        let errors = &mut self.config_file_errors;
        self.configs.entry(dir.clone()).or_insert_with(|| {
            Arc::new(if fixed {
                project.clone()
            } else if dir.as_os_str().is_empty() {
                vfl_config::editor_only(settings)
            } else {
                let (config, found) = vfl_config::load_for_dir_checked(&dir, settings);
                add_errors(errors, found);
                config
            })
        })
    }

    /// The editor's settings: `vfl.toml` keys over the config files.
    pub fn settings(&self) -> &toml::Table {
        &self.settings
    }

    /// Changes the editor's settings, and reloads the project when that
    /// changes anything.
    pub fn set_settings(&mut self, settings: toml::Table) {
        if settings != self.settings {
            self.settings = settings;
            // A world with no project only has the open documents.
            if self.fixed_config || self.root.dir.as_os_str().is_empty() {
                self.project.config = vfl_config::editor_only(&self.settings);
                self.configs.clear();
                self.dirty = true;
            } else {
                self.reload();
            }
        }
    }

    /// Sets the text of an open document. Opening a document that matches
    /// the file on disk changes nothing, so it does not analyze again.
    pub fn set_text(&mut self, path: PathBuf, text: String) {
        if verilog_standard(self.config(&path), &path).is_some() {
            self.set_verilog_text(path, text);
            return;
        }
        let index = self.project.file_index(&path);
        if index.is_some_and(|i| *self.project.files[i].text == *text) {
            self.overlays.insert(path, text);
            return;
        }
        let standard = self.config(&path).standard();
        let file = SourceFile::new(path.clone(), &*text, Encoding::Utf8, standard);
        match index {
            Some(i) => self.project.files[i] = file,
            None => {
                self.project.files.push(file);
                self.outside.insert(path.clone());
            }
        }
        self.overlays.insert(path, text);
        self.dirty = true;
    }

    /// Sets the text of an open Verilog document, whose modules VHDL may
    /// instantiate.
    fn set_verilog_text(&mut self, path: PathBuf, text: String) {
        let index = self.project.verilog_index(&path);
        if index.is_some_and(|i| *self.project.verilog[i].text == *text) {
            self.overlays.insert(path, text);
            return;
        }
        let file = self.verilog_file(path.clone(), text.clone(), Encoding::Utf8);
        let Some(file) = file else { return };
        match index {
            Some(i) => self.project.verilog[i] = file,
            None => {
                self.project.verilog.push(file);
                self.outside.insert(path.clone());
            }
        }
        self.overlays.insert(path.clone(), text);
        self.header_changed(path);
        self.semantic.packages.changed();
        self.dirty = true;
    }

    /// Whether the Verilog file `file` includes the file at `path`. A
    /// file is taken to include it when it names the end of its path, as
    /// the include directories are not searched; the names a file gives
    /// hold those of the files it includes.
    fn includes(file: &VerilogFile, path: &Path) -> bool {
        file.path != path
            && (file.parse.includes().iter()).any(|name| {
                let name = name.trim_start_matches(['.', '/', '\\']);
                !name.is_empty() && path.ends_with(name)
            })
    }

    /// The Verilog file at `path` changed: the files that include it are
    /// to be parsed again, as its macros decide what they compile. That
    /// is [`World::start_reparse`], which the server runs off the thread
    /// that takes the edits, once they pause: an edit costs no more than
    /// its own file.
    fn header_changed(&mut self, path: PathBuf) {
        let included = (self.project.verilog.iter()).any(|file| World::includes(file, &path));
        if included {
            // What was parsed with the header as it was is parsed again.
            self.reparsed
                .retain(|(_, file)| !World::includes(file, &path));
            self.stale_headers.push(path);
            self.stale_since = Some(std::time::Instant::now());
        }
    }

    /// Parses again, now, the files that include the headers changed
    /// since they were parsed.
    pub fn reparse_headers(&mut self) {
        if let Some(job) = self.start_reparse() {
            self.finish_reparse(job.run());
            self.take_reparsed(usize::MAX);
        }
    }

    /// When the last header changed, if files that include one are yet
    /// to be parsed again.
    pub fn stale_since(&self) -> Option<std::time::Instant> {
        self.stale_since
    }

    /// Starts parsing again the files that include the headers changed
    /// since they were parsed, with the headers open in an editor as
    /// they are there: what is left to do needs nothing of the world.
    pub fn start_reparse(&mut self) -> Option<Reparse> {
        self.stale_since = None;
        let headers = std::mem::take(&mut self.stale_headers);
        if headers.is_empty() {
            return None;
        }
        let stale = |file: &&VerilogFile| headers.iter().any(|h| World::includes(file, h));
        let stale: Vec<PathBuf> = (self.project.verilog.iter().filter(stale))
            .map(|file| file.path.clone())
            .collect();
        for path in &stale {
            self.config(path);
        }
        let open = |path: &&PathBuf| self.project.file_index(path).is_none();
        let documents: FxHashMap<PathBuf, String> = (self.overlays.iter())
            .filter(|(path, _)| open(path))
            .map(|(path, text)| (path.clone(), text.clone()))
            .collect();
        let files = stale.into_iter().filter_map(|path| {
            let file = &self.project.verilog[self.project.verilog_index(&path)?];
            let config = self.configs.get(&config_dir(&path))?;
            Some(ReparseFile {
                text: file.text.clone(),
                parse: file.parse.clone(),
                encoding: file.encoding,
                standard: verilog_standard(config, &path)?,
                config: config.clone(),
                path,
            })
        });
        Some(Reparse {
            files: files.collect(),
            documents,
            root: self.root.dir.clone(),
        })
    }

    /// Keeps the files a [`Reparse`] parsed for [`World::take_reparsed`].
    pub fn finish_reparse(&mut self, done: Reparsed) {
        self.reparsed.extend(done.files);
    }

    /// Gives the project up to `most` of the files parsed again, unless
    /// edited meanwhile: the next refresh reads them. The server takes a
    /// few at a time ([`REPARSED_BATCH`]), so that a request never waits
    /// for the analysis of every file that includes a header. Returns
    /// whether there were any.
    pub fn take_reparsed(&mut self, most: usize) -> bool {
        let most = most.min(self.reparsed.len());
        let from = self.reparsed.len() - most;
        for (text, file) in self.reparsed.split_off(from) {
            let index = self.project.verilog_index(&file.path);
            if let Some(i) = index.filter(|&i| Arc::ptr_eq(&self.project.verilog[i].text, &text)) {
                self.project.verilog[i] = file;
                self.semantic.packages.changed();
                self.dirty = true;
            }
        }
        most > 0
    }

    /// Parses a Verilog file with the settings that apply to it.
    fn verilog_file(
        &mut self,
        path: PathBuf,
        text: String,
        encoding: Encoding,
    ) -> Option<VerilogFile> {
        self.config(&path);
        let config = &self.configs[&config_dir(&path)];
        if !config.verilog.loaded() {
            return None;
        }
        let standard = verilog_standard(config, &path)?;
        // An included file that is open is read as it is in the editor.
        let open = |path: &Path| self.overlays.get(path).cloned();
        Some(VerilogFile::with_documents(
            path,
            text,
            encoding,
            config,
            &self.root.dir,
            standard,
            &open,
        ))
    }

    /// Re-reads a Verilog file from disk (created, changed or deleted).
    /// `members` are the new files the project's patterns take.
    fn reread_verilog(&mut self, path: &Path, members: &FxHashSet<PathBuf>) {
        let index = self.project.verilog_index(path);
        let known = index.is_some() && !self.outside.remove(path);
        let read = std::fs::read(path).ok().map(decode);
        if let (true, Some(i), Some((text, _))) = (known, index, &read)
            && *self.project.verilog[i].text == **text
        {
            return;
        }
        let in_project = read.is_some() && (known || members.contains(path));
        let file = match read.filter(|_| in_project) {
            Some((text, encoding)) => self.verilog_file(path.to_owned(), text, encoding),
            None => None,
        };
        // A file that comes or goes may be one that another includes.
        if index.is_none() != file.is_none() {
            vfl_project::forget_project_files();
        }
        match (index, file) {
            (Some(i), Some(file)) => self.project.verilog[i] = file,
            (None, Some(file)) => self.project.verilog.push(file),
            (Some(i), None) => {
                self.project.verilog.remove(i);
            }
            // A header that is not a file of the project.
            (None, None) => return self.header_changed(path.to_owned()),
        }
        self.header_changed(path.to_owned());
        self.semantic.packages.changed();
        self.dirty = true;
    }

    /// A document was closed: back to the file on disk, if any.
    pub fn close(&mut self, path: &Path) {
        self.overlays.remove(path);
        self.semantic.forget(path);
        self.reread(path);
    }

    /// Re-reads a file from disk (created, changed or deleted). A file
    /// whose text did not change is left as it is.
    pub fn reread(&mut self, path: &Path) {
        self.reread_all(&[path.to_owned()]);
    }

    /// Re-reads files from disk (created, changed or deleted), such as
    /// those a `git checkout` changed. Whether new files belong to the
    /// project takes one walk of it at most, for all of them.
    pub fn reread_all(&mut self, paths: &[PathBuf]) {
        let members = self.members(paths);
        for path in paths {
            self.reread_one(path, &members);
        }
    }

    /// Those of `paths` that the project does not have yet and its file
    /// patterns take. Where the project already has files in the
    /// directory of each, the directories are listed alone; otherwise
    /// the project is walked once.
    fn members(&self, paths: &[PathBuf]) -> FxHashSet<PathBuf> {
        let project = &self.project;
        let loaded = |p: &Path| {
            (project.file_index(p).is_some() || project.verilog_index(p).is_some())
                && !self.outside.contains(p)
        };
        let root = &self.root.dir;
        // Library folders outside the root, from `[project.libraries]`.
        let outside = vfl_project::outside_dirs(root, &project.config, &project.tool_files);
        let new: Vec<&PathBuf> = paths
            .iter()
            .filter(|p| {
                !self.overlays.contains_key(*p)
                    && (p.starts_with(root) || outside.iter().any(|d| p.starts_with(d)))
                    && !loaded(p)
                    && p.is_file()
            })
            .collect();
        if new.is_empty() {
            return FxHashSet::default();
        }
        // The directories the project's walk went into.
        let walked: FxHashSet<&Path> = project
            .files
            .iter()
            .map(|f| &f.path)
            .chain(project.verilog.iter().map(|f| &f.path))
            .filter(|p| !self.outside.contains(*p))
            .filter_map(|p| p.parent())
            .collect();
        let dirs: FxHashSet<&Path> = new.iter().filter_map(|p| p.parent()).collect();
        // A directory outside the root is not listed alone: its files
        // belong to the project only as its library globs take them.
        let found: Vec<PathBuf> = if dirs
            .iter()
            .all(|d| walked.contains(d) && d.starts_with(root))
        {
            dirs.iter()
                .flat_map(|dir| {
                    vfl_project::collect_project_in(root, dir, &project.config).unwrap_or_default()
                })
                .collect()
        } else {
            collect_project(root, &project.config)
                .map(|(paths, _)| paths)
                .unwrap_or_default()
        };
        let new: FxHashSet<&PathBuf> = new.into_iter().collect();
        found.into_iter().filter(|p| new.contains(p)).collect()
    }

    fn reread_one(&mut self, path: &Path, members: &FxHashSet<PathBuf>) {
        if self.overlays.contains_key(path) {
            return;
        }
        if verilog_standard(self.config(path), path).is_some() {
            self.reread_verilog(path, members);
            return;
        }
        let index = self.project.file_index(path);
        // A file loaded with the project, rather than a document opened
        // from elsewhere.
        let known = index.is_some() && !self.outside.remove(path);
        let read = std::fs::read(path).ok().map(decode);
        if let (true, Some(i), Some((text, _))) = (known, index, &read)
            && *self.project.files[i].text == **text
        {
            return;
        }
        // Whether the file belongs to the project: a file loaded with it
        // does; another one, if the project's file patterns take it.
        let in_project = read.is_some() && (known || members.contains(path));
        let standard = self.config(path).standard();
        let file = read
            .filter(|_| in_project)
            .map(|(text, encoding)| SourceFile::new(path.to_owned(), text, encoding, standard));
        match (index, file) {
            (Some(i), Some(file)) => self.project.files[i] = file,
            (None, Some(file)) => self.project.files.push(file),
            (Some(i), None) => {
                self.project.files.remove(i);
            }
            (None, None) => return,
        }
        self.dirty = true;
    }

    /// Re-analyzes and re-lints the project if anything changed.
    pub fn refresh(&mut self) {
        // Without a server that does it on a thread of its own: once
        // the changes of the headers pause, not at each.
        if (self.stale_since).is_some_and(|since| since.elapsed() >= HEADER_PAUSE) {
            self.reparse_headers();
        }
        if let Some(job) = self.start_refresh() {
            self.finish_refresh(job.run());
        }
    }

    /// Starts re-analyzing the project if anything changed: what is left
    /// to do needs nothing of the world and can run on another thread,
    /// while edits go on. The analysis is the job's until
    /// [`World::finish_refresh`] takes its result; meanwhile the world has
    /// none.
    pub fn start_refresh(&mut self) -> Option<Refresh> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        self.infer();
        // Every file's config, loaded first.
        let unloaded: Vec<PathBuf> = (self.project.files.iter().map(|f| &f.path))
            .chain(self.project.verilog.iter().map(|f| &f.path))
            .filter(|path| !self.configs.contains_key(&config_dir(path)))
            .cloned()
            .collect();
        for path in &unloaded {
            self.config(path);
        }
        let inputs = self.analysis_inputs();
        let paths: Vec<&PathBuf> = (self.project.files.iter().map(|f| &f.path))
            .chain(self.project.verilog.iter().map(|f| &f.path))
            .collect();
        let configs: Vec<&Arc<Config>> = paths
            .iter()
            .map(|p| &self.configs[&config_dir(p)])
            .collect();
        if self.target.is_none()
            && self.root.kind != RootKind::Fallback
            && configs.iter().any(|c| vfl_lint::Target::wanted(c))
        {
            self.target = Some(Arc::new(vfl_lint::Target::load(
                &self.root.dir,
                &self.project.config,
            )));
        }
        // Verilog files follow the VHDL ones in the analysis, linted only
        // with `[verilog]` `mode = "full"`. Files over the size limit are
        // not linted.
        let vhdl = self.project.files.len();
        let outlines = &self.outlines;
        // Usually none: decided when the library lists are read.
        let mut conflicts = self.library_conflicts();
        let files: Vec<LintFile> = (self.project.files.iter())
            .map(|file| (file.parse.errors(), None))
            .chain(
                (self.project.verilog.iter()).map(|file| (file.parse.errors(), Some(&file.parse))),
            )
            .zip(&configs)
            .enumerate()
            .filter(|(i, (_, config))| {
                if *i < vhdl {
                    !outlines.contains_key(paths[*i])
                } else {
                    config.verilog.full()
                }
            })
            .map(|(i, ((syntax_errors, verilog), config))| LintFile {
                file: i as FileId,
                syntax_errors: syntax_errors.to_vec(),
                config: Arc::clone(config),
                verilog: verilog.cloned(),
                library_conflicts: conflicts.remove(paths[i].as_path()).unwrap_or_default(),
            })
            .collect();
        let too_large: Vec<vfl_lint::Diagnostic> = (paths[..vhdl].iter().enumerate())
            .filter(|(_, path)| outlines.contains_key(**path))
            .map(|(i, _)| too_large(i as FileId, self.project.files[i].text.len(), configs[i]))
            .collect();
        let foreign = vfl_lint::foreign_inputs(&self.project);
        Some(Refresh {
            previous: std::mem::replace(&mut self.analysis, Analysis::empty()),
            inputs,
            foreign,
            stubs: self.project.vendor_stubs(),
            files,
            too_large,
            root: self.root.dir.clone(),
            cache: std::mem::take(&mut self.lint_cache),
            target: self.target.clone(),
        })
    }

    /// Takes the result of a [`Refresh`].
    pub fn finish_refresh(&mut self, done: Refreshed) {
        self.analysis = done.analysis;
        self.lint_cache = done.cache;
        self.lint = done.lint;
        self.config_errors = done.config_errors;
        let files = self.config_file_errors.iter().map(ToString::to_string);
        self.config_errors
            .splice(0..0, self.load_error.iter().cloned().chain(files));
    }

    /// A refresh that failed (a bug): the next one analyzes everything.
    pub fn refresh_failed(&mut self) {
        self.analysis = Analysis::empty();
        self.lint.clear();
        self.lint_cache = vfl_lint::LintCache::default();
    }

    /// The VHDL files as the analysis takes them: those over their
    /// `max-file-size` as outlines, which an edit elsewhere does not
    /// build again. Every file's config must be loaded.
    fn analysis_inputs(&mut self) -> Vec<vfl_sema::FileInput> {
        let mut inputs = vfl_lint::analysis_inputs(&self.project);
        let mut previous = std::mem::take(&mut self.outlines);
        for (input, file) in inputs.iter_mut().zip(&self.project.files) {
            let config = &self.configs[&config_dir(&file.path)];
            if !config.project.max_file_size.exceeded_by(file.text.len()) {
                continue;
            }
            let outline = match previous.remove(&file.path) {
                Some(outline) if Arc::ptr_eq(&outline.source, &file.text) => outline,
                _ => Outline::new(file, config.standard()),
            };
            input.text = outline.text.clone();
            input.green = outline.green.clone();
            self.outlines.insert(file.path.clone(), outline);
        }
        inputs
    }

    /// Infers libraries again if what they depend on changed.
    fn infer(&mut self) {
        if self.sources.as_ref().is_none_or(LibrarySources::is_stale) {
            self.inferred_from.clear();
            match self.project.library_sources() {
                Ok(sources) => self.sources = Some(sources),
                Err(_) => {
                    // An invalid library pattern: analyze with what
                    // inference had.
                    self.sources = None;
                    self.project
                        .libraries
                        .resize(self.project.files.len(), Vec::new());
                    self.project
                        .verilog_libraries
                        .resize(self.project.verilog.len(), Vec::new());
                    return;
                }
            }
        }
        let project = &self.project;
        let files = project
            .files
            .iter()
            .map(|f| (&f.path, &f.summary))
            .chain(project.verilog.iter().map(|f| (&f.path, &f.summary)));
        let unchanged = self.inferred_from.len() == project.files.len() + project.verilog.len()
            && project.libraries.len() == project.files.len()
            && project.verilog_libraries.len() == project.verilog.len()
            && files
                .zip(&self.inferred_from)
                .all(|((p, s), (path, summary))| p == path && s == summary);
        if unchanged {
            return;
        }
        let Some(sources) = &self.sources else {
            return;
        };
        self.project.infer_with(sources);
        let project = &self.project;
        self.inferred_from = project
            .files
            .iter()
            .map(|f| (f.path.clone(), f.summary.clone()))
            .chain(
                project
                    .verilog
                    .iter()
                    .map(|f| (f.path.clone(), f.summary.clone())),
            )
            .collect();
    }

    /// The analyzed VHDL file at `path`. A Verilog file is analyzed only
    /// for its modules, with no VHDL tree to answer requests from.
    pub fn file_id(&self, path: &Path) -> Option<FileId> {
        let file = self.analysis.file_id(path)?;
        self.analysis
            .foreign_modules(file)
            .is_none()
            .then_some(file)
    }

    /// The analyzed file at `path`, VHDL or Verilog.
    pub fn any_file_id(&self, path: &Path) -> Option<FileId> {
        self.analysis.file_id(path)
    }

    /// Whether the Verilog file at `path` gets editor features: with
    /// `[verilog]` `mode = "full"` only.
    pub fn verilog_features(&self, path: &Path) -> bool {
        self.config_of(path).verilog.full()
    }

    /// The config of the file at `path` as last loaded, or the project's.
    pub(crate) fn config_of(&self, path: &Path) -> &Config {
        self.configs
            .get(&config_dir(path))
            .map_or(&self.project.config, |c| &**c)
    }

    /// The standard the Verilog file at `path` is read with.
    pub(crate) fn verilog_standard(&self, path: &Path) -> Option<vfl_verilog_syntax::Standard> {
        let standard = verilog_standard(self.config_of(path), path)?;
        standard.as_str().parse().ok()
    }

    /// What the project's vendor files say about the target, once a rule
    /// that needs it is on.
    pub(crate) fn target(&self) -> Option<&vfl_lint::Target> {
        self.target.as_deref()
    }

    /// Whether an analyzed file is a VHDL one.
    pub fn is_vhdl(&self, file: FileId) -> bool {
        self.analysis.foreign_modules(file).is_none()
    }

    /// The text and line index of an analyzed file.
    pub fn doc(&self, file: FileId) -> Doc<'_> {
        let f = &self.analysis.files()[file as usize];
        Doc {
            text: &f.text,
            index: &f.line_index,
        }
    }
}

/// The analysis and lint of a refresh, which needs nothing of the world:
/// [`World::start_refresh`] gives it, [`Refresh::run`] does it and
/// [`World::finish_refresh`] takes the result.
pub struct Refresh {
    previous: Analysis,
    inputs: Vec<vfl_sema::FileInput>,
    foreign: Vec<vfl_sema::ForeignInput>,
    /// The vendor libraries whose bundled declarations the analysis loads.
    stubs: Vec<&'static str>,
    files: Vec<LintFile>,
    /// The findings on files over `max-file-size`, which are not linted.
    too_large: Vec<vfl_lint::Diagnostic>,
    root: PathBuf,
    cache: vfl_lint::LintCache,
    target: Option<Arc<vfl_lint::Target>>,
}

/// How long the changes of a Verilog header pause before the files that
/// include it are parsed again: once for a burst of keys, not for each.
pub const HEADER_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// How many of the files parsed again the server has analyzed at a time.
pub const REPARSED_BATCH: usize = 4;

/// Parsing again the Verilog files that include a header that changed,
/// which needs nothing of the world: [`World::start_reparse`] gives it,
/// [`Reparse::run`] does it and [`World::finish_reparse`] takes the
/// result.
pub struct Reparse {
    files: Vec<ReparseFile>,
    /// The documents open in an editor, by path.
    documents: FxHashMap<PathBuf, String>,
    root: PathBuf,
}

struct ReparseFile {
    path: PathBuf,
    text: Arc<str>,
    /// As it was parsed before.
    parse: vfl_verilog_syntax::Parse,
    encoding: Encoding,
    standard: vfl_config::VerilogStandard,
    config: Arc<Config>,
}

/// The files a [`Reparse`] parsed that read otherwise than before, each
/// with the text it was parsed from.
pub struct Reparsed {
    files: Vec<(Arc<str>, VerilogFile)>,
}

impl Reparse {
    pub fn run(self) -> Reparsed {
        let open = |path: &Path| self.documents.get(path).cloned();
        let parse = |file: ReparseFile| {
            let parsed = VerilogFile::with_documents(
                file.path,
                file.text.to_string(),
                file.encoding,
                &file.config,
                &self.root,
                file.standard,
                &open,
            );
            // A file that the change of the header leaves as it was,
            // most of them at most keys, is not linted again.
            (parsed.parse != file.parse).then_some((file.text, parsed))
        };
        Reparsed {
            files: self.files.into_iter().filter_map(parse).collect(),
        }
    }
}

/// What linting a file needs.
struct LintFile {
    file: FileId,
    syntax_errors: Vec<vfl_syntax::SyntaxError>,
    config: Arc<Config>,
    verilog: Option<vfl_verilog_syntax::Parse>,
    library_conflicts: Vec<(vfl_syntax::TextRange, String)>,
}

/// The result of a [`Refresh`].
pub struct Refreshed {
    analysis: Analysis,
    cache: vfl_lint::LintCache,
    lint: Vec<vfl_lint::Diagnostic>,
    config_errors: Vec<String>,
}

impl Refresh {
    pub fn run(self) -> Refreshed {
        let Refresh {
            previous,
            inputs,
            foreign,
            stubs,
            files,
            too_large,
            root,
            mut cache,
            target,
        } = self;
        let analysis = previous.into_update_with_stubs(inputs, foreign, &stubs);
        let settings: Vec<FileSettings> = files
            .iter()
            .map(|f| FileSettings {
                file: f.file,
                syntax_errors: &f.syntax_errors,
                config: &f.config,
                verilog: f.verilog.as_ref(),
                root: Some(&root),
                library_conflicts: &f.library_conflicts,
                target: target.as_deref(),
            })
            .collect();
        let result = vfl_lint::lint_cached(&analysis, &settings, &mut cache);
        drop(settings);
        let mut lint = result.diagnostics;
        lint.extend(too_large);
        Refreshed {
            analysis,
            cache,
            lint,
            config_errors: result.config_errors,
        }
    }
}

/// The code of the information diagnostic on a file over `max-file-size`.
pub const TOO_LARGE: &str = "vfl/max-file-size";

/// What a file over `max-file-size`, a generated netlist say, is analyzed
/// as: its text with the design units that hold an architecture or a
/// package body blanked out, so that its entities and packages are still
/// there for other files, at the same places, without the cost of
/// analyzing (and linting) the rest.
struct Outline {
    /// The text of the file the outline is of.
    source: Arc<str>,
    text: Arc<str>,
    green: vfl_syntax::GreenNode,
}

impl Outline {
    fn new(file: &SourceFile, standard: vfl_syntax::Standard) -> Outline {
        use vfl_syntax::SyntaxKind;
        let mut bytes = file.text.as_bytes().to_vec();
        for unit in file.parse.syntax().children() {
            let body = unit.kind() == SyntaxKind::DESIGN_UNIT
                && unit.children().any(|c| {
                    matches!(
                        c.kind(),
                        SyntaxKind::ARCHITECTURE_BODY | SyntaxKind::PACKAGE_BODY
                    )
                });
            if body {
                // Spaces keep every offset, and line breaks every line.
                let range = std::ops::Range::<usize>::from(unit.text_range());
                for b in &mut bytes[range] {
                    if *b != b'\n' && *b != b'\r' {
                        *b = b' ';
                    }
                }
            }
        }
        let text = String::from_utf8(bytes).unwrap_or_default();
        let green = vfl_syntax::parse(&text, standard).green().clone();
        Outline {
            source: file.text.clone(),
            text: text.into(),
            green,
        }
    }
}

/// The information diagnostic saying that a file is over its
/// `max-file-size`.
fn too_large(file: FileId, size: usize, config: &Config) -> vfl_lint::Diagnostic {
    vfl_lint::Diagnostic {
        rule: TOO_LARGE,
        level: vfl_config::Level::Info,
        file,
        range: vfl_syntax::TextRange::empty(TextSize::from(0)),
        message: format!(
            "This file ({:.1} MB) is over `max-file-size` ({}): only its entities and \
             packages are analyzed, and it is not linted. Raise `[project] max-file-size` \
             in vfl.toml to analyze it.",
            size as f64 / (1024.0 * 1024.0),
            config.project.max_file_size,
        ),
        fix: None,
        rename: None,
        also: Vec::new(),
    }
}

/// The directory whose config applies to `path`; empty for a document
/// that is not saved anywhere.
fn config_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(dir) if path.is_absolute() => dir.to_owned(),
        _ => PathBuf::new(),
    }
}

/// How loading a project goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// `done` of the project's `total` files are read and parsed.
    Parsing { done: usize, total: usize },
    /// The project's files are read; their analysis starts.
    Analyzing { files: usize },
}

/// Loads the project. When its config is invalid, it is loaded with the
/// valid config files that apply (under the editor's settings), and
/// `errors` says what was left out. When it fails otherwise, its sources
/// are still loaded, and the error is returned to be reported.
fn load(
    root: &ProjectRoot,
    settings: &toml::Table,
    errors: &mut Vec<vfl_config::FileError>,
    progress: &(dyn Fn(Progress) + Sync),
) -> (Project, Option<String>) {
    let (config, found) = vfl_config::load_for_dir_checked(&root.dir, settings);
    add_errors(errors, found);
    let report = |done, total| progress(Progress::Parsing { done, total });
    match Project::load_with(root.clone(), config.clone(), &report) {
        Ok(project) => (project, None),
        Err(error) => {
            let project = collect_sources(&root.dir, &config.project)
                .ok()
                .and_then(|paths| Project::from_paths(root.clone(), config.clone(), paths).ok())
                .unwrap_or_else(|| empty(root, config));
            (project, Some(error.to_string()))
        }
    }
}

/// Adds the errors of `found` that `errors` does not have yet.
fn add_errors(errors: &mut Vec<vfl_config::FileError>, found: Vec<vfl_config::FileError>) {
    for error in found {
        if !errors.contains(&error) {
            errors.push(error);
        }
    }
}

fn empty(root: &ProjectRoot, config: Config) -> Project {
    Project {
        root: root.clone(),
        config,
        files: Vec::new(),
        libraries: Vec::new(),
        verilog: Vec::new(),
        verilog_libraries: Vec::new(),
        unreadable: Vec::new(),
        notes: Vec::new(),
        library_conflicts: Vec::new(),
        tool_files: Vec::new(),
        paths: Default::default(),
    }
}

/// A text with its line index, for converting LSP positions (UTF-16).
#[derive(Clone, Copy)]
pub struct Doc<'a> {
    pub text: &'a str,
    pub index: &'a LineIndex,
}

impl Doc<'_> {
    pub fn position(&self, offset: TextSize) -> lsp_types::Position {
        let line = self.index.line(offset);
        let start = usize::from(self.index.line_start(line).unwrap_or_default());
        let character = self.text[start..usize::from(offset)].encode_utf16().count();
        lsp_types::Position::new(line, character as u32)
    }

    pub fn range(&self, range: vfl_syntax::TextRange) -> lsp_types::Range {
        lsp_types::Range::new(self.position(range.start()), self.position(range.end()))
    }

    pub fn offset(&self, position: lsp_types::Position) -> TextSize {
        offset(self.text, self.index, position)
    }
}

/// The offset of a UTF-16 `position` in `text`, clamped to the line, its
/// line break (`\r\n` or `\n`) excluded, and to the text.
pub fn offset(text: &str, index: &LineIndex, position: lsp_types::Position) -> TextSize {
    let start = index.line_start(position.line).map(usize::from);
    offset_from(text, start, position)
}

/// [`offset`], given where the position's line starts, if it is in the
/// text.
pub fn offset_from(text: &str, start: Option<usize>, position: lsp_types::Position) -> TextSize {
    let Some(start) = start else {
        return TextSize::of(text);
    };
    let line_end = match text[start..].find('\n') {
        Some(i) if text[start..start + i].ends_with('\r') => start + i - 1,
        Some(i) => start + i,
        None => text.len(),
    };
    let mut units = 0u32;
    for (i, c) in text[start..line_end].char_indices() {
        if units >= position.character {
            return TextSize::from((start + i) as u32);
        }
        units += c.len_utf16() as u32;
    }
    TextSize::from(line_end as u32)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `dir` as the server sees it: canonical, in the form a file URI gives
    /// (no `\\?\` prefix on Windows).
    pub(crate) fn real_dir(dir: &Path) -> PathBuf {
        uri_form(&std::fs::canonicalize(dir).unwrap())
    }

    #[test]
    fn invalid_config_keeps_sources_and_reports() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("vfl.toml"), "[format]\nindent = \"x\"\n").unwrap();
        std::fs::write(dir.path().join("a.vhd"), "entity a is\nend entity;\n").unwrap();
        let world = World::new(dir.path());
        assert_eq!(world.project.files.len(), 1);
        assert_eq!(world.config_errors.len(), 1, "{:?}", world.config_errors);
    }

    #[test]
    fn an_invalid_nested_config_falls_back_to_the_parent_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = real_dir(dir.path());
        std::fs::write(root.join("vfl.toml"), "[format]\nindent = 3\n").unwrap();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/vfl.toml"), "[format\nindent = 5\n").unwrap();
        std::fs::write(root.join("sub/b.vhd"), "entity b is\nend entity;\n").unwrap();
        let mut world = World::new(&root);
        assert_eq!(world.config(&root.join("sub/b.vhd")).format.indent, 3);
        assert_eq!(world.config_file_errors.len(), 1);
        assert_eq!(world.config_file_errors[0].path, root.join("sub/vfl.toml"));
        assert!(
            world.config_errors[0].contains("sub"),
            "{:?}",
            world.config_errors
        );

        // Fixed: the errors go once the configs are read again.
        std::fs::write(root.join("sub/vfl.toml"), "[format]\nindent = 5\n").unwrap();
        world.reload();
        world.refresh();
        assert!(world.config_file_errors.is_empty());
        assert!(world.config_errors.is_empty(), "{:?}", world.config_errors);
        assert_eq!(world.config(&root.join("sub/b.vhd")).format.indent, 5);
    }

    #[test]
    fn new_files_in_known_directories_join_without_a_walk() {
        let dir = tempfile::tempdir().unwrap();
        let root = real_dir(dir.path());
        std::fs::create_dir(root.join("rtl")).unwrap();
        std::fs::write(root.join("rtl/a.vhd"), TOP).unwrap();
        std::fs::write(root.join(".gitignore"), "*_netlist.vhd\n").unwrap();
        std::fs::write(
            root.join("vfl.toml"),
            "[project]\nexclude = [\"rtl/skip_*\"]\n",
        )
        .unwrap();
        let mut world = World::new(&root);
        let new = [
            root.join("rtl/b.vhd"),
            root.join("rtl/b_netlist.vhd"),
            root.join("rtl/skip_c.vhd"),
            root.join("rtl/sub/d.vhd"),
        ];
        for path in &new {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, PKG).unwrap();
        }
        // Known directories only: listed alone.
        assert_eq!(
            world.members(&new[..3]),
            FxHashSet::from_iter([root.join("rtl/b.vhd")])
        );
        // A new directory: one walk.
        assert_eq!(
            world.members(&new),
            FxHashSet::from_iter([root.join("rtl/b.vhd"), root.join("rtl/sub/d.vhd")])
        );
        world.reread_all(&new);
        assert_eq!(world.project.files.len(), 3);
    }

    #[test]
    fn library_conflicts_are_shown_on_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = real_dir(dir.path());
        std::fs::create_dir(root.join(".git")).unwrap();
        std::fs::create_dir(root.join("rtl")).unwrap();
        std::fs::write(root.join("rtl/pkg.vhd"), "package pkg is end;\n").unwrap();
        std::fs::write(
            root.join("tb.vhd"),
            "library good; use good.pkg.all;\nentity tb is end;\n",
        )
        .unwrap();
        std::fs::write(
            root.join("a_old.tcl"),
            "read_vhdl -library stale rtl/pkg.vhd\n",
        )
        .unwrap();
        std::fs::write(
            root.join("build.tcl"),
            "read_vhdl -library good rtl/pkg.vhd\n",
        )
        .unwrap();
        let world = World::new(&root);
        let pkg = world.file_id(&root.join("rtl/pkg.vhd")).unwrap();
        let found: Vec<&vfl_lint::Diagnostic> =
            world.lint.iter().filter(|d| d.file == pkg).collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, vfl_lint::LIBRARY_CONFLICT);
        assert_eq!(found[0].level, vfl_config::Level::Info);
        assert!(found[0].message.contains("vfl uses `good`"));
    }

    #[test]
    fn files_over_the_size_limit_are_outlined() {
        let dir = tempfile::tempdir().unwrap();
        let root = real_dir(dir.path());
        std::fs::write(root.join("vfl.toml"), "[project]\nmax-file-size = 400\n").unwrap();
        let mut netlist = String::from(
            "library ieee;\nuse ieee.std_logic_1164.all;\n\
             entity net is\n  port (a : in std_logic; y : out std_logic);\nend entity;\n\
             architecture structure of net is\n",
        );
        for i in 0..20 {
            netlist.push_str(&format!("  signal \\n{i}~q\\ : std_logic;\n"));
        }
        netlist.push_str("begin\n  y <= undeclared;\nend architecture;\n");
        assert!(netlist.len() > 400);
        std::fs::write(root.join("net.vhd"), &netlist).unwrap();
        std::fs::write(
            root.join("top.vhd"),
            "library ieee;\nuse ieee.std_logic_1164.all;\nentity top is\nend entity;\n\
             architecture rtl of top is\n  signal a, y : std_logic;\nbegin\n\
             u : entity work.net port map (a => a, y => y);\nend architecture;\n",
        )
        .unwrap();
        let world = World::new(&root);
        let net = world.file_id(&root.join("net.vhd")).unwrap();
        // Only the information that says so, not the undeclared name.
        let found: Vec<&str> = world
            .lint
            .iter()
            .filter(|d| d.file == net)
            .map(|d| d.rule)
            .collect();
        assert_eq!(found, [TOO_LARGE]);
        // The entity is there for the instantiation, at its place.
        let top = world.file_id(&root.join("top.vhd")).unwrap();
        assert!(
            world
                .lint
                .iter()
                .all(|d| d.file != top || d.level != vfl_config::Level::Error),
            "{:?}",
            world.lint
        );
        let doc = world.doc(net);
        assert_eq!(doc.text.len(), netlist.len());
        assert!(doc.text.contains("entity net is"));
        assert!(!doc.text.contains("undeclared"));
        // The project keeps the text, for formatting.
        assert_eq!(
            &*world.project.files[world.project.file_index(&root.join("net.vhd")).unwrap()].text,
            netlist
        );
    }

    #[test]
    fn a_workspace_in_a_submodule_opens_the_superproject() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".git/modules/ip")).unwrap();
        std::fs::write(root.join("vfl.toml"), "[format]\nindent = 3\n").unwrap();
        std::fs::write(root.join("top.vhd"), "entity top is\nend entity;\n").unwrap();
        let ip = root.join("ip");
        std::fs::create_dir(&ip).unwrap();
        std::fs::write(ip.join(".git"), "gitdir: ../.git/modules/ip\n").unwrap();
        std::fs::write(ip.join("fifo.vhd"), "entity fifo is\nend entity;\n").unwrap();

        let mut world = World::new(&ip);
        assert_eq!(world.root.dir, root);
        assert_eq!(world.project.files.len(), 2);
        assert_eq!(world.config(&ip.join("fifo.vhd")).format.indent, 3);
    }

    #[test]
    fn unchanged_files_are_not_analyzed_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.vhd");
        let text = "entity a is\nend entity;\n";
        std::fs::write(&path, text).unwrap();
        let mut world = World::new(dir.path());
        assert!(!world.dirty);

        // Opening and closing a file as it is on disk.
        world.set_text(path.clone(), text.into());
        assert!(!world.dirty);
        world.close(&path);
        assert!(!world.dirty);

        // An edit, then closing without saving: back to the disk text.
        world.set_text(path.clone(), format!("{text}-- edit\n"));
        assert!(world.dirty);
        world.refresh();
        world.close(&path);
        assert!(world.dirty);
        assert_eq!(&*world.project.files[0].text, text);
        world.refresh();

        // A document from outside the project leaves it once closed.
        let other = tempfile::tempdir().unwrap();
        let outside = other.path().join("b.vhd");
        std::fs::write(&outside, text).unwrap();
        world.set_text(outside.clone(), text.into());
        assert_eq!(world.project.files.len(), 2);
        world.refresh();
        world.close(&outside);
        assert_eq!(world.project.files.len(), 1);
    }

    fn libraries(world: &World, name: &str) -> Vec<String> {
        let i = world
            .project
            .files
            .iter()
            .position(|f| f.path.ends_with(name))
            .unwrap();
        world.project.libraries[i]
            .iter()
            .map(|(l, _)| l.clone())
            .collect()
    }

    const PKG: &str = "package p is\nend package;\n";
    const TOP: &str = "entity top is\nend entity;\n";

    #[test]
    fn edits_that_name_a_library_infer_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p.vhd"), PKG).unwrap();
        std::fs::write(dir.path().join("top.vhd"), TOP).unwrap();
        let mut world = World::new(dir.path());
        assert!(!libraries(&world, "p.vhd").contains(&"mylib".into()));
        let top = std::fs::canonicalize(dir.path().join("top.vhd")).unwrap();
        world.set_text(
            top.clone(),
            format!("library mylib;\nuse mylib.p.all;\n{TOP}"),
        );
        world.refresh();
        assert!(libraries(&world, "p.vhd").contains(&"mylib".into()));
        // An edit that changes no library name keeps the inference.
        world.set_text(
            top,
            format!("library mylib;\nuse mylib.p.all;\n{TOP}-- x\n"),
        );
        world.refresh();
        assert!(libraries(&world, "p.vhd").contains(&"mylib".into()));
    }

    #[test]
    fn new_files_join_inference() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p.vhd"), PKG).unwrap();
        let mut world = World::new(dir.path());
        // Under the root as the world sees it (temp dirs can be symlinks).
        let top = world.root.dir.join("top.vhd");
        std::fs::write(&top, format!("library mylib;\nuse mylib.p.all;\n{TOP}")).unwrap();
        world.reread(&top);
        world.refresh();
        assert_eq!(world.project.libraries.len(), 2);
        assert!(libraries(&world, "p.vhd").contains(&"mylib".into()));
    }

    #[test]
    fn library_lists_are_read_again_when_they_change() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("p.vhd"), PKG).unwrap();
        let mut world = World::new(dir.path());
        assert!(!libraries(&world, "p.vhd").contains(&"fromtoml".into()));
        std::fs::write(
            dir.path().join("vhdl_ls.toml"),
            "[libraries]\nfromtoml.files = ['p.vhd']\n",
        )
        .unwrap();
        // Any edit refreshes; the new vhdl_ls.toml is noticed without a
        // file watcher.
        let p = std::fs::canonicalize(dir.path().join("p.vhd")).unwrap();
        world.set_text(p, format!("{PKG}-- x\n"));
        world.refresh();
        assert_eq!(libraries(&world, "p.vhd"), ["fromtoml"]);
    }

    /// The macros a tool file gives are those of the file as it is edited,
    /// and are read again with the project.
    #[test]
    fn edited_verilog_files_keep_the_macros_of_tool_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("files.f"), "+define+W=4\nm.v\n").unwrap();
        std::fs::write(root.join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
        let text = "module m (input [`W-1:0] a);\nendmodule\n";
        std::fs::write(root.join("m.v"), text).unwrap();
        let mut world = World::new(&root);
        let width = |world: &World| {
            let file = world.project.verilog_index(&root.join("m.v")).unwrap();
            world.project.verilog[file].modules[0].ports[0].width
        };
        assert_eq!(width(&world), Some(4));
        world.set_text(root.join("m.v"), format!("{text}// edited\n"));
        assert_eq!(width(&world), Some(4));
        // A changed tool file reloads the project.
        std::fs::write(root.join("files.f"), "+define+W=6\nm.v\n").unwrap();
        world.reload();
        assert_eq!(width(&world), Some(6));
    }

    /// An edit of a header parses its own file alone: the files that
    /// include it are parsed again apart, once its changes pause, and an
    /// edit of one of them meanwhile is kept.
    #[test]
    fn an_edited_header_parses_its_includers_apart() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("defs.svh"), "`define W 4\n").unwrap();
        std::fs::write(root.join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
        let text = "`include \"defs.svh\"\nmodule m (input [`W-1:0] a);\nendmodule\n";
        for name in ["m.sv", "n.sv"] {
            std::fs::write(
                root.join(name),
                text.replace(" m ", &format!(" {} ", &name[..1])),
            )
            .unwrap();
        }
        let mut world = World::new(&root);
        let width = |world: &World, name: &str| {
            let file = world.project.verilog_index(&root.join(name)).unwrap();
            world.project.verilog[file].modules[0].ports[0].width
        };
        assert_eq!(width(&world, "m.sv"), Some(4));
        world.set_text(root.join("defs.svh"), "`define W 6\n".into());
        world.refresh();
        assert_eq!(width(&world, "m.sv"), Some(4));
        assert!(world.stale_since().is_some());
        // What parses them needs nothing of the world.
        let job = world.start_reparse().unwrap();
        assert!(world.stale_since().is_none());
        world.set_text(
            root.join("n.sv"),
            format!("{}// edited\n", text.replace(" m ", " n ")),
        );
        let edited = world.project.verilog_index(&root.join("n.sv")).unwrap();
        let edited = world.project.verilog[edited].text.clone();
        world.finish_reparse(job.run());
        // The project takes them a few at a time.
        assert!(world.take_reparsed(1));
        assert_eq!(width(&world, "m.sv"), Some(4));
        assert!(world.take_reparsed(REPARSED_BATCH));
        assert!(!world.take_reparsed(REPARSED_BATCH));
        assert_eq!(width(&world, "m.sv"), Some(6));
        // Edited meanwhile: parsed by its edit, with the header as it is.
        assert_eq!(width(&world, "n.sv"), Some(6));
        let file = world.project.verilog_index(&root.join("n.sv")).unwrap();
        assert!(Arc::ptr_eq(&world.project.verilog[file].text, &edited));
        assert!(world.dirty);
        // A synchronous refresh waits for the pause too.
        world.set_text(root.join("defs.svh"), "`define W 8\n".into());
        world.refresh();
        assert_eq!(width(&world, "m.sv"), Some(6));
        std::thread::sleep(HEADER_PAUSE);
        world.refresh();
        assert_eq!(width(&world, "m.sv"), Some(8));
        // A change that leaves the files that include it as they were
        // parses them and no more: they are not analyzed again.
        world.set_text(root.join("defs.svh"), "`define W 8\n// width\n".into());
        world.refresh();
        let job = world.start_reparse().unwrap();
        world.finish_reparse(job.run());
        assert!(!world.take_reparsed(REPARSED_BATCH));
        assert!(!world.dirty);
        // A header that changes again leaves what was parsed with it as
        // it was to be parsed again.
        world.set_text(root.join("defs.svh"), "`define W 9\n".into());
        let job = world.start_reparse().unwrap();
        world.finish_reparse(job.run());
        world.set_text(root.join("defs.svh"), "`define W 10\n".into());
        assert!(!world.take_reparsed(REPARSED_BATCH));
        assert_eq!(width(&world, "m.sv"), Some(8));
    }
}
