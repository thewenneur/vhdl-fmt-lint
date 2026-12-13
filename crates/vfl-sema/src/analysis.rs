//! Whole-project analysis: indexes the design units of every file by
//! library, orders them so each unit is analyzed after the units it uses,
//! resolves names unit by unit (in parallel within a level), then runs the
//! checks that need several units at once.
//!
//! [`Analysis::update`] analyzes a new version of the same project and
//! reuses the results of every unit an edit cannot have affected.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use vfl_syntax::green_walk::{ChildTokens, descendants_where};
use vfl_syntax::{GreenNode, LineIndex, Standard, SyntaxKind, SyntaxNode, TextRange, TextSize};

use crate::checks;
use crate::decl::{Decl, DeclId, DeclKind, ElementRef, FileId, Reference, Region, Target, UnitId};
use crate::diagnostic::{Diagnostic, Fix};
use crate::foreign::{self, ForeignInput, ForeignModule};
use crate::resolver::{ImportId, Resolver, UseItem};
use crate::stdlib;
use crate::syntax::{designator, simple_name_token};
use crate::typeck;

/// A file to analyze.
#[derive(Debug, Clone)]
pub struct FileInput {
    pub path: PathBuf,
    pub text: Arc<str>,
    pub green: GreenNode,
    /// The libraries the file belongs to (usually one).
    pub libraries: Vec<String>,
}

/// A file of an analysis.
#[derive(Debug, Clone)]
pub struct AnalyzedFile {
    pub path: PathBuf,
    pub text: Arc<str>,
    pub green: GreenNode,
    pub libraries: Vec<String>,
    /// A bundled `std` or `ieee` file.
    pub builtin: bool,
    /// The modules of a file of another language (Verilog). Its tree is
    /// then that of an empty VHDL file.
    pub foreign: Option<Arc<[ForeignModule]>>,
    pub line_index: LineIndex,
    /// What a pass over the whole project last read in the file's text: a
    /// key (what it looked for) and what it found. An unchanged file keeps
    /// it from one analysis to the next, so such a pass reads a file once
    /// and not on each run. See [`AnalyzedFile::memo`].
    memo: Arc<OnceLock<(String, Vec<String>)>>,
}

impl AnalyzedFile {
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }

    /// What `read` finds in the file's text for `key`, read once for as
    /// long as the file is unchanged. A second key is not kept: it is read
    /// each time.
    pub fn memo(&self, key: &str, read: impl Fn(&str) -> Vec<String>) -> Cow<'_, [String]> {
        let (kept, found) = self
            .memo
            .get_or_init(|| (key.to_string(), read(&self.text)));
        if kept == key {
            Cow::Borrowed(found)
        } else {
            Cow::Owned(read(&self.text))
        }
    }
}

/// A design unit, in one library.
#[derive(Debug, Clone)]
pub struct UnitInfo {
    pub file: FileId,
    /// Which `DESIGN_UNIT` of the file.
    pub index: usize,
    pub kind: DeclKind,
    pub name: String,
    /// An architecture's entity or a package body's package.
    pub primary: Option<String>,
    pub library: String,
    pub name_range: TextRange,
}

/// The analysis of one unit.
#[derive(Debug, Default, Clone)]
pub(crate) struct UnitResult {
    pub decls: Vec<Decl>,
    pub region: Arc<Region>,
    pub imports: Vec<crate::resolver::Import>,
    pub libraries: Vec<String>,
    pub refs: Vec<Reference>,
    /// Names of record elements, in source order.
    pub elements: Vec<ElementRef>,
    pub diagnostics: Vec<Diagnostic>,
    pub use_items: Vec<UseItem>,
    pub used_imports: Vec<ImportId>,
    /// Operators whose visible declarations are unknown, and subprogram
    /// names whose overloads may be incomplete, in source order.
    pub opaque_ops: Vec<TextRange>,
}

impl UnitResult {
    /// Gives back what the tables grew beyond their length: results are
    /// kept for the life of the analysis, and often across many.
    fn shrink_to_fit(&mut self) {
        self.decls.shrink_to_fit();
        self.imports.shrink_to_fit();
        self.libraries.shrink_to_fit();
        self.refs.shrink_to_fit();
        self.elements.shrink_to_fit();
        self.diagnostics.shrink_to_fit();
        self.use_items.shrink_to_fit();
        self.used_imports.shrink_to_fit();
        self.opaque_ops.shrink_to_fit();
    }
}

/// Library name -> unit name -> primary units.
type LibraryIndex = FxHashMap<String, FxHashMap<String, Vec<UnitId>>>;

pub(crate) struct Ctx<'a> {
    pub files: &'a [AnalyzedFile],
    pub units: &'a [UnitInfo],
    pub libraries: &'a LibraryIndex,
    pub architectures: &'a FxHashMap<(String, String, String), UnitId>,
    pub results: &'a [OnceLock<Arc<UnitResult>>],
    pub standard: Option<UnitId>,
    /// The vendor libraries whose stubs are analyzed.
    pub stubs: &'a [&'a str],
}

impl Ctx<'_> {
    pub fn standard_region(&self) -> Option<Arc<Region>> {
        self.standard
            .and_then(|u| self.result(u))
            .map(|r| r.region.clone())
    }

    pub fn result(&self, unit: UnitId) -> Option<&UnitResult> {
        self.results.get(unit as usize)?.get().map(|r| &**r)
    }

    pub fn decl(&self, id: DeclId) -> Option<&Decl> {
        self.result(id.unit)?.decls.get(id.index as usize)
    }

    pub fn library_known(&self, library: &str) -> bool {
        self.libraries.contains_key(library)
    }

    /// Whether names from `unit` of `library` are not checked: a unit of a
    /// bundled library that is not bundled, or any unit of a library known
    /// from its stubs only.
    pub fn opaque_unit(&self, library: &str, unit: &str) -> bool {
        stdlib::OPAQUE_UNITS.contains(&(library, unit)) || self.stubs.contains(&library)
    }

    /// Whether `file` is a vendor library's stubs, which declare only part
    /// of each primitive: names they lack are not reported.
    pub fn is_stub(&self, file: FileId) -> bool {
        let file = &self.files[file as usize];
        file.builtin
            && file
                .libraries
                .first()
                .is_some_and(|l| self.stubs.contains(&l.as_str()))
    }

    pub fn unit_decl_kind(&self, unit: UnitId) -> Option<DeclKind> {
        self.units.get(unit as usize).map(|u| u.kind)
    }

    /// The primary unit `name` of `library`; with several, the one whose
    /// file is closest to `from`.
    pub fn unit_in_library(&self, library: &str, name: &str, from: FileId) -> Option<UnitId> {
        let candidates = self.libraries.get(library)?.get(name)?;
        closest(self.files, self.units, candidates, from)
    }

    pub fn architecture(&self, library: &str, entity: &str, name: &str) -> Option<UnitId> {
        self.architectures
            .get(&(library.to_owned(), entity.to_owned(), name.to_owned()))
            .copied()
    }

    /// The one-based line of `offset` in `file`.
    pub fn line_of(&self, file: FileId, offset: TextSize) -> u32 {
        let file = &self.files[file as usize];
        file.line_index.line(offset) + 1
    }
}

fn closest(
    files: &[AnalyzedFile],
    units: &[UnitInfo],
    candidates: &[UnitId],
    from: FileId,
) -> Option<UnitId> {
    if candidates.len() <= 1 {
        return candidates.first().copied();
    }
    let here = files[from as usize].path.parent().unwrap_or(Path::new(""));
    candidates.iter().copied().max_by_key(|&u| {
        let there = files[units[u as usize].file as usize]
            .path
            .parent()
            .unwrap_or(Path::new(""));
        let shared = here
            .components()
            .zip(there.components())
            .take_while(|(a, b)| a == b)
            .count();
        // Prefer the same file, then the closest directory, then the most
        // similar file name, then the first declared.
        let same = units[u as usize].file == from;
        let name = |f: FileId| {
            files[f as usize]
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default()
        };
        let (a, b) = (name(from), name(units[u as usize].file));
        let similar = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
        (same, shared, similar, std::cmp::Reverse(u))
    })
}

/// The result of analyzing a set of files.
pub struct Analysis {
    files: Vec<AnalyzedFile>,
    units: Vec<UnitInfo>,
    results: Vec<Arc<UnitResult>>,
    /// Per unit: a hash of what other units can see of it (its
    /// declarations without their positions, its region and imports).
    interfaces: Vec<u64>,
    /// Per unit: the other units its results refer to.
    uses: Vec<Vec<UnitId>>,
    /// Per file: its units with the names they mention.
    per_file: Vec<Arc<Vec<UnitWithDeps>>>,
    /// Every library of the files, sorted: what `per_file` was built with.
    library_names: Vec<String>,
    diagnostics: Vec<Diagnostic>,
    user_files: usize,
    /// Per unit: whether it was analyzed rather than reused.
    fresh: Vec<bool>,
    /// Whether `interfaces` and `uses` were computed, so that a later
    /// [`Analysis::update`] can reuse this analysis.
    incremental: bool,
}

impl std::fmt::Debug for Analysis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Analysis")
            .field("files", &self.files.len())
            .field("units", &self.units.len())
            .field("diagnostics", &self.diagnostics.len())
            .finish()
    }
}

/// A bundled source: library, file name, text and tree.
type Bundled = (String, String, Arc<str>, GreenNode);

/// A unit with the names it mentions that may be other units.
type UnitWithDeps = (UnitInfo, UnitNames);

/// The selected names of a design unit that may name other units.
#[derive(Debug, Clone, Default)]
struct UnitNames {
    /// `(library, unit)`: those whose prefix is `work`, `std` or a library
    /// that the unit's own context names.
    units: Vec<(String, String)>,
    /// The libraries that the unit's own library clauses name.
    libraries: Vec<String>,
    /// The other `(library, unit)` pairs, of a unit that may see libraries
    /// its own context does not name: units too when it sees the library
    /// through its primary unit or a context it references.
    others: Vec<(String, String)>,
    /// `(library, entity, architecture)`: the architectures that the block
    /// configurations of a configuration declaration configure, whose
    /// declarations its component configurations name.
    architectures: Vec<(String, String, String)>,
}

/// The bundled libraries, parsed once.
fn bundled() -> &'static [Bundled] {
    static BUNDLED: OnceLock<Vec<Bundled>> = OnceLock::new();
    BUNDLED.get_or_init(|| {
        stdlib::SOURCES
            .par_iter()
            .map(|(library, name, text)| {
                let parse = vfl_syntax::parse(text, Standard::Vhdl2019);
                (
                    library.to_string(),
                    name.to_string(),
                    Arc::<str>::from(*text),
                    parse.green().clone(),
                )
            })
            .collect()
    })
}

/// The stubs of vendor library `library`, parsed once: its package of
/// components, then an entity for each component, so that `entity
/// unisim.bufg` resolves too.
fn vendor_stubs(library: &str) -> &'static [Bundled] {
    const N: usize = stdlib::VENDOR.len();
    static STUBS: [OnceLock<Vec<Bundled>>; N] = [const { OnceLock::new() }; N];
    let Some(index) = stdlib::VENDOR.iter().position(|(l, _, _)| *l == library) else {
        return &[];
    };
    STUBS[index].get_or_init(|| {
        let (library, name, text) = stdlib::VENDOR[index];
        let parse = vfl_syntax::parse(text, Standard::Vhdl2019);
        let root = parse.syntax();
        let context = descendants_where(&root, |k| k == SyntaxKind::CONTEXT_CLAUSE)
            .into_iter()
            .next()
            .map(|c| c.text().to_string())
            .unwrap_or_default();
        let mut entities = String::new();
        for component in descendants_where(&root, |k| k == SyntaxKind::COMPONENT_DECL) {
            let Some(name) = designator(&component) else {
                continue;
            };
            entities.push_str(&format!("{context}\nentity {} is\n", name.text()));
            for clause in component.children().filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::GENERIC_CLAUSE | SyntaxKind::PORT_CLAUSE
                )
            }) {
                entities.push_str(&format!("  {}\n", clause.text()));
            }
            entities.push_str("end entity;\n\n");
        }
        let entities_parse = vfl_syntax::parse(&entities, Standard::Vhdl2019);
        vec![
            (
                library.to_owned(),
                name.to_owned(),
                Arc::<str>::from(text),
                parse.green().clone(),
            ),
            (
                library.to_owned(),
                "entities.vhd".to_owned(),
                Arc::<str>::from(entities.as_str()),
                entities_parse.green().clone(),
            ),
        ]
    })
}

impl Analysis {
    /// Analyzes `files` together with the bundled `std` and `ieee` libraries.
    pub fn new(inputs: Vec<FileInput>) -> Analysis {
        Analysis::build(inputs, Vec::new(), &[], None, Vec::new())
    }

    /// Analyzes `files` together with modules of other languages, which
    /// VHDL instantiates like entities, and the bundled libraries.
    pub fn with_foreign(inputs: Vec<FileInput>, foreign: Vec<ForeignInput>) -> Analysis {
        Analysis::build(inputs, foreign, &[], None, Vec::new())
    }

    /// [`Analysis::with_foreign`], with the bundled stubs of the vendor
    /// libraries named in `stubs` (see [`crate::VENDOR_LIBRARIES`]): their
    /// components and entities resolve, with the ports and generics they
    /// declare, and what they do not declare is not reported.
    pub fn with_stubs(
        inputs: Vec<FileInput>,
        foreign: Vec<ForeignInput>,
        stubs: &[&str],
    ) -> Analysis {
        Analysis::build(inputs, foreign, stubs, None, Vec::new())
    }

    /// Analyzes a new version of the project, reusing the results of the
    /// units that `self` analyzed and that the changes cannot affect: a unit
    /// is analyzed again when its file changed, or when a unit it uses was
    /// affected and what that unit shows to others (its declarations, apart
    /// from their positions) changed. The result is the same as
    /// [`Analysis::new`]'s. When files or design units were added, removed
    /// or renamed, or when `self` was built by [`Analysis::new`] (which
    /// skips the bookkeeping reuse needs), everything is analyzed again.
    pub fn update(&self, inputs: Vec<FileInput>) -> Analysis {
        Analysis::build(inputs, Vec::new(), &[], Some(self), self.results.clone())
    }

    /// [`Analysis::update`] with modules of other languages: a changed
    /// module is analyzed again, and the units that use it only if what
    /// VHDL sees of it changed.
    pub fn update_with_foreign(
        &self,
        inputs: Vec<FileInput>,
        foreign: Vec<ForeignInput>,
    ) -> Analysis {
        Analysis::build(inputs, foreign, &[], Some(self), self.results.clone())
    }

    /// [`Analysis::update_with_foreign`], consuming this analysis: the
    /// results of the units analyzed again are freed as soon as it is known
    /// that they are, rather than kept until the new analysis is built, so
    /// that the old and new results of a large re-analysis are never in
    /// memory together.
    pub fn into_update_with_foreign(
        mut self,
        inputs: Vec<FileInput>,
        foreign: Vec<ForeignInput>,
    ) -> Analysis {
        let results = std::mem::take(&mut self.results);
        Analysis::build(inputs, foreign, &[], Some(&self), results)
    }

    /// [`Analysis::into_update_with_foreign`], with the vendor stubs of
    /// [`Analysis::with_stubs`].
    pub fn into_update_with_stubs(
        mut self,
        inputs: Vec<FileInput>,
        foreign: Vec<ForeignInput>,
        stubs: &[&str],
    ) -> Analysis {
        let results = std::mem::take(&mut self.results);
        Analysis::build(inputs, foreign, stubs, Some(&self), results)
    }

    /// An analysis of nothing, not even the bundled libraries: a
    /// placeholder that costs nothing to build. Updating it analyzes
    /// everything.
    pub fn empty() -> Analysis {
        Analysis {
            files: Vec::new(),
            units: Vec::new(),
            results: Vec::new(),
            interfaces: Vec::new(),
            uses: Vec::new(),
            per_file: Vec::new(),
            library_names: Vec::new(),
            diagnostics: Vec::new(),
            user_files: 0,
            fresh: Vec::new(),
            incremental: false,
        }
    }

    /// How many units were analyzed (not reused) to build this analysis.
    pub fn reanalyzed_units(&self) -> usize {
        self.fresh.iter().filter(|&&f| f).count()
    }

    /// Whether a unit of `file` was analyzed (not reused) to build this
    /// analysis: if not, its declarations are those of the previous one.
    pub fn file_reanalyzed(&self, file: FileId) -> bool {
        self.units
            .iter()
            .zip(&self.fresh)
            .any(|(u, &fresh)| u.file == file && fresh)
    }

    fn build(
        inputs: Vec<FileInput>,
        foreign: Vec<ForeignInput>,
        stubs: &[&str],
        previous: Option<&Analysis>,
        previous_results: Vec<Arc<UnitResult>>,
    ) -> Analysis {
        let user_files = inputs.len();
        // A file unchanged since the previous analysis (same tree, or same
        // modules) keeps its line index and its units.
        let same_modules =
            |a: &Option<Arc<[ForeignModule]>>, b: &Option<Arc<[ForeignModule]>>| match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
        let unchanged = |id: usize,
                         path: &Path,
                         green: &GreenNode,
                         modules: &Option<Arc<[ForeignModule]>>|
         -> Option<usize> {
            let old = previous?.files.get(id)?;
            (old.path == path
                && std::ptr::eq(&*old.green, &**green)
                && same_modules(&old.foreign, modules))
            .then_some(id)
        };
        // What an unchanged file keeps.
        let kept = |id: usize| {
            let old = &previous.expect("unchanged").files[id];
            (old.line_index.clone(), old.memo.clone())
        };
        let mut files: Vec<AnalyzedFile> = inputs
            .into_par_iter()
            .enumerate()
            .map(|(id, input)| {
                let (line_index, memo) = match unchanged(id, &input.path, &input.green, &None) {
                    Some(id) => kept(id),
                    None => (LineIndex::new(&input.text), Arc::default()),
                };
                AnalyzedFile {
                    line_index,
                    memo,
                    path: input.path,
                    text: input.text,
                    green: input.green,
                    libraries: input.libraries,
                    builtin: false,
                    foreign: None,
                }
            })
            .collect();
        for input in foreign {
            let modules = Some(input.modules);
            let green = empty_tree();
            let (line_index, memo) = match unchanged(files.len(), &input.path, green, &modules) {
                Some(id) => kept(id),
                None => (LineIndex::new(&input.text), Arc::default()),
            };
            files.push(AnalyzedFile {
                memo,
                path: input.path,
                text: input.text,
                green: green.clone(),
                libraries: input.libraries,
                builtin: false,
                foreign: modules,
                line_index,
            });
        }
        let stub_files = stubs.iter().flat_map(|library| vendor_stubs(library));
        for (library, name, text, green) in bundled().iter().chain(stub_files) {
            let path = PathBuf::from(format!("<bundled>/{library}/{name}"));
            let (line_index, memo) = match unchanged(files.len(), &path, green, &None) {
                Some(id) => kept(id),
                None => (LineIndex::new(text), Arc::default()),
            };
            files.push(AnalyzedFile {
                memo,
                path,
                line_index,
                text: text.clone(),
                green: green.clone(),
                libraries: vec![library.clone()],
                builtin: true,
                foreign: None,
            });
        }

        // The libraries of the files: a few, each of many files. Which
        // names may be units depends on them.
        let mut names: Vec<&str> = Vec::new();
        for library in files.iter().flat_map(|f| &f.libraries) {
            if !names.contains(&library.as_str()) {
                names.push(library);
            }
        }
        names.sort_unstable();
        let same_libraries = previous.is_some_and(|p| p.library_names.iter().eq(names.iter()));
        let library_names: Vec<String> = match previous {
            Some(p) if same_libraries => p.library_names.clone(),
            _ => names.into_iter().map(str::to_owned).collect(),
        };
        // Units, per file and library.
        let per_file: Vec<Arc<Vec<UnitWithDeps>>> = files
            .par_iter()
            .enumerate()
            .map(|(id, file)| {
                if let Some(p) = previous
                    && same_libraries
                    && unchanged(id, &file.path, &file.green, &file.foreign).is_some()
                    && p.files[id].libraries == file.libraries
                {
                    return p.per_file[id].clone();
                }
                Arc::new(file_units(id as FileId, file, &library_names))
            })
            .collect();
        let mut units = Vec::new();
        let mut raw_deps = Vec::new();
        for file_units in &per_file {
            for (unit, deps) in file_units.iter() {
                units.push(unit.clone());
                raw_deps.push(deps);
            }
        }

        let mut libraries: LibraryIndex = FxHashMap::default();
        let mut architectures = FxHashMap::default();
        for (id, unit) in units.iter().enumerate() {
            match unit.kind {
                DeclKind::Architecture | DeclKind::PackageBody => {
                    if unit.kind == DeclKind::Architecture
                        && let Some(entity) = &unit.primary
                    {
                        architectures
                            .entry((unit.library.clone(), entity.clone(), unit.name.clone()))
                            .or_insert(id as UnitId);
                    }
                }
                _ => libraries
                    .entry(unit.library.clone())
                    .or_default()
                    .entry(unit.name.clone())
                    .or_default()
                    .push(id as UnitId),
            }
        }
        // Libraries named in the project but empty still exist.
        for file in &files {
            for library in &file.libraries {
                libraries.entry(library.clone()).or_default();
            }
        }

        let standard = units.iter().position(|u| {
            files[u.file as usize].builtin && u.library == "std" && u.name == "standard"
        });
        let standard = standard.map(|u| u as UnitId);

        let results: Vec<OnceLock<Arc<UnitResult>>> =
            (0..units.len()).map(|_| OnceLock::new()).collect();
        let ctx = Ctx {
            files: &files,
            units: &units,
            libraries: &libraries,
            architectures: &architectures,
            results: &results,
            standard,
            stubs,
        };

        // Dependencies between units.
        let resolve = |id: usize, (lib, name): &(String, String)| -> Option<UnitId> {
            let unit = &units[id];
            let lib = if lib == "work" { &unit.library } else { lib };
            ctx.unit_in_library(lib, name, unit.file)
                .filter(|&d| d != id as UnitId)
        };
        let primaries: Vec<Option<UnitId>> = units
            .iter()
            .map(|unit| {
                let primary = unit.primary.as_ref()?;
                ctx.unit_in_library(&unit.library, primary, unit.file)
            })
            .collect();
        let mut deps: Vec<Vec<UnitId>> = raw_deps
            .iter()
            .enumerate()
            .map(|(id, names)| {
                let mut out: Vec<UnitId> =
                    names.units.iter().filter_map(|n| resolve(id, n)).collect();
                out.extend(primaries[id]);
                // A configuration reads the architectures it configures.
                out.extend(
                    names
                        .architectures
                        .iter()
                        .filter_map(|(lib, entity, arch)| {
                            let lib = if lib == "work" {
                                &units[id].library
                            } else {
                                lib
                            };
                            ctx.architecture(lib, entity, arch)
                                .filter(|&d| d != id as UnitId)
                        }),
                );
                out.sort_unstable();
                out.dedup();
                out
            })
            .collect();
        // The units a unit names in a library that it sees only through
        // its primary unit or a context: it depends on them as much, or
        // it could be analyzed before them, and then see none of them,
        // unless their results were reused.
        let inherited: Vec<(usize, Vec<UnitId>)> = (0..units.len())
            .filter(|&id| !raw_deps[id].others.is_empty())
            .filter_map(|id| {
                let libraries = inherited_libraries(id, &units, &primaries, &raw_deps, &deps);
                if libraries.is_empty() {
                    return None;
                }
                let extra: Vec<UnitId> = raw_deps[id]
                    .others
                    .iter()
                    .filter(|(prefix, _)| libraries.contains(&prefix.as_str()))
                    .filter_map(|n| resolve(id, n))
                    .collect();
                (!extra.is_empty()).then_some((id, extra))
            })
            .collect();
        for (id, extra) in inherited {
            deps[id].extend(extra);
            deps[id].sort_unstable();
            deps[id].dedup();
        }

        let design_unit = |unit: UnitId| -> SyntaxNode {
            let info = &units[unit as usize];
            let root = files[info.file as usize].syntax();
            root.children()
                .filter(|n| n.kind() == SyntaxKind::DESIGN_UNIT)
                .nth(info.index)
                .expect("unit index is valid")
        };
        let analyze = |unit: UnitId| -> UnitResult {
            let info = &units[unit as usize];
            if let Some(modules) = &files[info.file as usize].foreign {
                return foreign::module_result(info.file, unit, &modules[info.index]);
            }
            let result = Resolver::new(&ctx, unit).run(&design_unit(unit));
            checks::unit_checks(&ctx, unit, result)
        };

        // What can be reused: only with the same files and units, in the
        // same order, since results refer to units and files by index.
        // Only an analysis that may be updated later (the language server's)
        // keeps what reuse needs; a one-off analysis (the CLI's) skips it.
        let incremental = previous.is_some();
        let previous = previous.filter(|p| p.incremental && same_structure(p, &files, &units));
        let changed: Vec<bool> = match previous {
            Some(p) => files
                .iter()
                .zip(&p.files)
                .map(|(new, old)| match (&new.foreign, &old.foreign) {
                    (Some(a), Some(b)) => !Arc::ptr_eq(a, b) && a != b,
                    _ => !std::ptr::eq(&*new.green, &*old.green) && new.green != old.green,
                })
                .collect(),
            None => vec![true; files.len()],
        };
        // A unit is affected when it was analyzed again and what it shows
        // changed, or when a unit it uses was affected.
        let mut affected = vec![false; units.len()];
        let mut fresh = vec![false; units.len()];
        let mut interfaces = vec![0u64; units.len()];
        // Decides whether `unit` must be analyzed again; reuses it if not.
        // Units are analyzed in the same order as in the previous analysis
        // (the order depends only on the units and their dependencies), so
        // a unit whose inputs did not change would get the same result, even
        // where a dependency cycle was broken.
        // The previous results, each taken when its unit is reused or
        // dropped when it is analyzed again (freeing it, unless the caller
        // keeps the previous analysis).
        let mut old: Vec<Option<Arc<UnitResult>>> = match previous {
            Some(_) => previous_results.into_iter().map(Some).collect(),
            None => Vec::new(),
        };
        let reuse =
            |unit: UnitId, affected: &[bool], old: &mut [Option<Arc<UnitResult>>]| -> bool {
                let Some(p) = previous else { return false };
                let u = unit as usize;
                let reusable = !changed[units[u].file as usize]
                    && !deps[u]
                        .iter()
                        .chain(&p.uses[u])
                        .any(|&d| affected[d as usize]);
                let result = old[u].take();
                match result {
                    Some(result) if reusable => {
                        let _ = results[u].set(result);
                        true
                    }
                    _ => false,
                }
            };

        let mut done = vec![false; units.len()];
        let mut remaining: Vec<UnitId> = (0..units.len() as UnitId).collect();
        if let Some(standard) = standard {
            let s = standard as usize;
            if reuse(standard, &affected, &mut old) {
                interfaces[s] = previous.map_or(0, |p| p.interfaces[s]);
            } else {
                let result = analyze(standard);
                interfaces[s] = if incremental {
                    interface_hash(&result)
                } else {
                    0
                };
                affected[s] = previous.is_some_and(|p| p.interfaces[s] != interfaces[s]);
                fresh[s] = true;
                let _ = results[s].set(Arc::new(result));
            }
            done[s] = true;
            remaining.retain(|&u| u != standard);
        }
        while !remaining.is_empty() {
            let mut ready: Vec<UnitId> = remaining
                .iter()
                .copied()
                .filter(|&u| deps[u as usize].iter().all(|&d| done[d as usize]))
                .collect();
            if ready.is_empty() {
                // A dependency cycle: break it at the unit missing the fewest.
                let pick = remaining
                    .iter()
                    .copied()
                    .min_by_key(|&u| {
                        deps[u as usize]
                            .iter()
                            .filter(|&&d| !done[d as usize])
                            .count()
                    })
                    .expect("remaining is not empty");
                ready.push(pick);
            }
            let mut todo = Vec::new();
            for &u in &ready {
                if reuse(u, &affected, &mut old) {
                    let p = previous.expect("reused from a previous analysis");
                    interfaces[u as usize] = p.interfaces[u as usize];
                } else {
                    todo.push(u);
                }
            }
            let analyzed: Vec<(UnitId, UnitResult, u64)> = todo
                .par_iter()
                .map(|&u| {
                    let result = analyze(u);
                    let interface = if incremental {
                        interface_hash(&result)
                    } else {
                        0
                    };
                    (u, result, interface)
                })
                .collect();
            for (unit, result, interface) in analyzed {
                let u = unit as usize;
                interfaces[u] = interface;
                // Without a previous analysis, nothing is reused, so
                // whether a unit is affected does not matter.
                affected[u] = previous.is_some_and(|p| p.interfaces[u] != interface);
                fresh[u] = true;
                let _ = results[u].set(Arc::new(result));
            }
            for &u in &ready {
                let u = u as usize;
                done[u] = true;
                // Units that use an affected unit are affected too, whatever
                // they show: their own dependents may read through them.
                if let Some(p) = previous
                    && fresh[u]
                    && deps[u]
                        .iter()
                        .chain(&p.uses[u])
                        .any(|&d| affected[d as usize])
                {
                    affected[u] = true;
                }
            }
            let ready: FxHashSet<UnitId> = ready.into_iter().collect();
            remaining.retain(|u| !ready.contains(u));
        }

        let mut diagnostics = checks::project_checks(&ctx);
        // Type checking needs only the declarations of the units a unit
        // depends on, and nothing depends on its outcome: it runs for every
        // unit at once, off the dependency order's critical path.
        let outcomes: Vec<Option<typeck::Outcome>> = (0..units.len() as UnitId)
            .into_par_iter()
            .map(|unit| {
                if !fresh[unit as usize]
                    || files[units[unit as usize].file as usize].foreign.is_some()
                {
                    return None;
                }
                let result = ctx.result(unit)?;
                Some(typeck::check_unit(&ctx, unit, &design_unit(unit), result))
            })
            .collect();
        let previous_uses = previous.map(|p| &p.uses);
        let (results, uses): (Vec<Arc<UnitResult>>, Vec<Vec<UnitId>>) = results
            .into_iter()
            .zip(outcomes)
            .enumerate()
            .map(|(u, (result, outcome))| {
                let result = result.into_inner().unwrap_or_default();
                if !fresh[u] {
                    let uses = previous_uses.map(|p| p[u].clone()).unwrap_or_default();
                    return (result, uses);
                }
                let mut result = Arc::try_unwrap(result).unwrap_or_else(|r| (*r).clone());
                if let Some(outcome) = outcome {
                    outcome.apply(&mut result);
                }
                result.shrink_to_fit();
                let uses = if incremental {
                    used_units(u as UnitId, &result)
                } else {
                    Vec::new()
                };
                (Arc::new(result), uses)
            })
            .unzip();
        for result in &results {
            diagnostics.extend(result.diagnostics.iter().cloned());
        }
        diagnostics.retain(|d| (d.file as usize) < user_files);
        // The message breaks ties, so the order does not depend on hash
        // map iteration (a unit in two libraries is reported twice).
        diagnostics.sort_by(|a, b| {
            (a.file, a.range.start(), a.code, &a.message).cmp(&(
                b.file,
                b.range.start(),
                b.code,
                &b.message,
            ))
        });
        diagnostics.dedup();

        Analysis {
            files,
            units,
            results,
            interfaces,
            uses,
            per_file,
            library_names,
            diagnostics,
            user_files,
            fresh,
            incremental,
        }
    }

    /// Every analyzed file: the inputs, in order, then the files of other
    /// languages, then the bundled ones.
    pub fn files(&self) -> &[AnalyzedFile] {
        &self.files
    }

    /// The VHDL inputs only.
    pub fn user_files(&self) -> &[AnalyzedFile] {
        &self.files[..self.user_files]
    }

    /// The modules of a file of another language, if it is one.
    pub fn foreign_modules(&self, file: FileId) -> Option<&[ForeignModule]> {
        self.files.get(file as usize)?.foreign.as_deref()
    }

    pub fn file_id(&self, path: &Path) -> Option<FileId> {
        self.files
            .iter()
            .position(|f| f.path == path)
            .map(|i| i as FileId)
    }

    pub fn units(&self) -> &[UnitInfo] {
        &self.units
    }

    /// All diagnostics of the input files, sorted by file and position.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn decl(&self, id: DeclId) -> Option<&Decl> {
        self.results
            .get(id.unit as usize)?
            .decls
            .get(id.index as usize)
    }

    /// The type a type or subtype mark denotes, through subtypes and
    /// incomplete type declarations.
    pub fn base_type(&self, mut mark: DeclId) -> Option<DeclId> {
        for _ in 0..32 {
            let decl = self.decl(mark)?;
            match decl.kind {
                DeclKind::Type | DeclKind::GenericType => return Some(mark),
                DeclKind::Subtype | DeclKind::IncompleteType => mark = decl.subtype?,
                _ => return None,
            }
        }
        None
    }

    /// The declarations of a unit; index 0 is the unit itself.
    pub fn unit_decls(&self, unit: UnitId) -> &[Decl] {
        &self.results[unit as usize].decls
    }

    /// The resolved references of a unit, in source order.
    pub fn unit_references(&self, unit: UnitId) -> &[Reference] {
        &self.results[unit as usize].refs
    }

    /// The units of a file.
    pub fn file_units(&self, file: FileId) -> impl Iterator<Item = UnitId> + '_ {
        self.units
            .iter()
            .enumerate()
            .filter(move |(_, u)| u.file == file)
            .map(|(i, _)| i as UnitId)
    }

    /// Every declaration, with its id.
    pub fn decls(&self) -> impl Iterator<Item = (DeclId, &Decl)> {
        self.results.iter().enumerate().flat_map(|(unit, result)| {
            result.decls.iter().enumerate().map(move |(index, decl)| {
                (
                    DeclId {
                        unit: unit as UnitId,
                        index: index as u32,
                    },
                    decl,
                )
            })
        })
    }

    /// A textual dump of everything the analysis found (declarations,
    /// references, diagnostics), in a stable order: for checking that an
    /// [`Analysis::update`] gives the same result as [`Analysis::new`].
    #[doc(hidden)]
    pub fn dump(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for (id, decl) in self.decls() {
            let _ = writeln!(
                out,
                "decl {}:{} {} {:?} {}:{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                id.unit,
                id.index,
                decl.name,
                decl.kind,
                decl.file,
                decl.range,
                decl.full_range,
                decl.parent,
                decl.subtype,
                decl.type_def,
                decl.params,
                decl.width,
                decl.value,
            );
            if let Some(members) = &decl.members {
                let _ = writeln!(out, "  members {:?}", members.iter().collect::<Vec<_>>());
            }
        }
        for (file, r) in self.references() {
            let _ = writeln!(
                out,
                "ref {file}:{:?} {:?} {:?}",
                r.range, r.targets, r.access
            );
        }
        for (file, e) in self.element_references() {
            let _ = writeln!(
                out,
                "element {file}:{:?} {:?} {}",
                e.range, e.record, e.name
            );
        }
        for d in &self.diagnostics {
            let _ = writeln!(
                out,
                "diag {}:{:?} {} {}",
                d.file, d.range, d.code, d.message
            );
        }
        out
    }

    /// The names of record elements in a unit, in source order.
    pub fn unit_element_references(&self, unit: UnitId) -> &[ElementRef] {
        &self.results[unit as usize].elements
    }

    /// Every name of a record element, with the file it is in.
    pub fn element_references(&self) -> impl Iterator<Item = (FileId, &ElementRef)> {
        self.units
            .iter()
            .zip(&self.results)
            .flat_map(|(unit, result)| result.elements.iter().map(move |r| (unit.file, r)))
    }

    /// Every reference, with the file it is in.
    pub fn references(&self) -> impl Iterator<Item = (FileId, &Reference)> {
        self.units
            .iter()
            .zip(&self.results)
            .flat_map(|(unit, result)| result.refs.iter().map(move |r| (unit.file, r)))
    }

    /// The edits removing signal `id` everywhere: its declaration, its
    /// assignments, its name in sensitivity lists, and `open` where it is
    /// the actual of a port. `Err` with why not, when a use is anything
    /// else or is in another file.
    pub fn remove_signal(&self, id: DeclId) -> Result<Fix, String> {
        let decl = self.decl(id).ok_or("the signal is gone")?;
        if decl.kind != DeclKind::Signal {
            return Err(format!("`{}` is not a signal", decl.spelling));
        }
        let file = &self.files[decl.file as usize];
        let mut refs = Vec::new();
        for (f, r) in self.references() {
            if r.targets.contains(&Target::Decl(id)) {
                if f != decl.file {
                    return Err(format!(
                        "`{}` is used in {}",
                        decl.spelling,
                        self.files[f as usize].path.display()
                    ));
                }
                refs.push(r);
            }
        }
        let decls = self.unit_decls(id.unit);
        crate::checks::remove_signal(&file.text, &file.syntax(), decls, decl, refs.into_iter())
            .map(|mut fix| {
                fix.title = format!("Remove signal `{}` everywhere", decl.spelling);
                fix
            })
            .map_err(|at| {
                format!(
                    "`{}` is read on line {}: only assignments, sensitivity lists and port maps \
                     can lose it",
                    decl.spelling,
                    file.line_index.line(at.start()) + 1
                )
            })
    }
}

/// The tree of an empty VHDL file: that of every file of another language.
fn empty_tree() -> &'static GreenNode {
    static EMPTY: OnceLock<GreenNode> = OnceLock::new();
    EMPTY.get_or_init(|| vfl_syntax::parse("", Standard::Vhdl2008).green().clone())
}

/// The design units of a file, one per library it is in, with the
/// `(library, unit)` pairs each refers to.
/// `libraries` are those of every file, sorted.
fn file_units(file_id: FileId, file: &AnalyzedFile, libraries: &[String]) -> Vec<UnitWithDeps> {
    if let Some(modules) = &file.foreign {
        let mut out = Vec::new();
        for (index, module) in modules.iter().enumerate() {
            for library in &file.libraries {
                out.push((
                    UnitInfo {
                        file: file_id,
                        index,
                        kind: DeclKind::Entity,
                        name: foreign::foreign_key(&module.name),
                        primary: None,
                        library: library.clone(),
                        name_range: module.name_range,
                    },
                    UnitNames::default(),
                ));
            }
        }
        return out;
    }
    let root = file.syntax();
    let mut out = Vec::new();
    for (index, design_unit) in root
        .children()
        .filter(|n| n.kind() == SyntaxKind::DESIGN_UNIT)
        .enumerate()
    {
        let Some(node) = design_unit
            .children()
            .find(|n| n.kind() != SyntaxKind::CONTEXT_CLAUSE)
        else {
            continue;
        };
        let kind = match node.kind() {
            SyntaxKind::ENTITY_DECL => DeclKind::Entity,
            SyntaxKind::ARCHITECTURE_BODY => DeclKind::Architecture,
            SyntaxKind::PACKAGE_DECL => DeclKind::Package,
            SyntaxKind::PACKAGE_BODY => DeclKind::PackageBody,
            SyntaxKind::PACKAGE_INSTANTIATION_DECL => DeclKind::PackageInstance,
            SyntaxKind::CONTEXT_DECL => DeclKind::Context,
            SyntaxKind::CONFIGURATION_DECL => DeclKind::Configuration,
            _ => continue,
        };
        let Some(name) = designator(&node) else {
            continue;
        };
        let primary = match kind {
            DeclKind::Architecture => node
                .children()
                .find(|n| n.kind() == SyntaxKind::NAME)
                .and_then(|n| simple_name_token(&n))
                .map(|t| vfl_syntax::identifier_key(t.text())),
            DeclKind::PackageBody => Some(vfl_syntax::identifier_key(name.text())),
            _ => None,
        };
        // Only a secondary unit or one that references a context sees
        // libraries its own context does not name.
        let inherits = matches!(kind, DeclKind::Architecture | DeclKind::PackageBody)
            || design_unit
                .children()
                .filter(|n| {
                    matches!(
                        n.kind(),
                        SyntaxKind::CONTEXT_CLAUSE | SyntaxKind::CONTEXT_DECL
                    )
                })
                .flat_map(|n| n.children())
                .any(|n| n.kind() == SyntaxKind::CONTEXT_REFERENCE);
        let mut names = unit_names(&design_unit, inherits.then_some(libraries));
        // Only a configuration has block configurations: no walk for the others.
        if kind == DeclKind::Configuration {
            names.architectures = configured_architectures(&node);
        }
        for library in &file.libraries {
            out.push((
                UnitInfo {
                    file: file_id,
                    index,
                    kind,
                    name: vfl_syntax::identifier_key(name.text()),
                    primary: primary.clone(),
                    library: library.clone(),
                    name_range: name.text_range(),
                },
                names.clone(),
            ));
        }
    }
    out
}

/// The architectures that the block configurations of a configuration
/// declaration name, each with its entity: that of the declaration, or the
/// one a component configuration binds (`use entity lib.e`), or else names
/// like the component.
fn configured_architectures(design_unit: &SyntaxNode) -> Vec<(String, String, String)> {
    let key = |n: Option<SyntaxNode>| {
        let token = n?
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
            .last()?;
        Some(vfl_syntax::identifier_key(token.text()))
    };
    let name = |n: &SyntaxNode| {
        n.children()
            .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::SELECTED_NAME))
    };
    let mut out = Vec::new();
    for block in descendants_where(design_unit, |k| k == SyntaxKind::BLOCK_CONFIGURATION) {
        let Some(parent) = block.parent() else {
            continue;
        };
        let entity = match parent.kind() {
            SyntaxKind::CONFIGURATION_DECL => key(name(&parent)).map(|e| ("work".to_owned(), e)),
            SyntaxKind::COMPONENT_CONFIGURATION => {
                let bound = parent
                    .children()
                    .find(|c| c.kind() == SyntaxKind::BINDING_INDICATION)
                    .filter(|b| crate::syntax::has_token(b, SyntaxKind::ENTITY_KW))
                    .and_then(|b| {
                        b.children().find(|c| {
                            matches!(
                                c.kind(),
                                SyntaxKind::NAME
                                    | SyntaxKind::SELECTED_NAME
                                    | SyntaxKind::CALL_EXPR
                            )
                        })
                    })
                    .map(|n| match n.kind() {
                        SyntaxKind::CALL_EXPR => n.children().next().unwrap_or(n),
                        _ => n,
                    });
                match bound {
                    Some(bound) => {
                        let library = bound
                            .children()
                            .next()
                            .filter(|_| bound.kind() == SyntaxKind::SELECTED_NAME)
                            .and_then(|p| simple_name_token(&p))
                            .map_or("work".to_owned(), |t| vfl_syntax::identifier_key(t.text()));
                        key(Some(bound)).map(|e| (library, e))
                    }
                    None => key(name(&parent)).map(|e| ("work".to_owned(), e)),
                }
            }
            // A block of the architecture: a generate or block statement.
            _ => None,
        };
        if let (Some((library, entity)), Some(arch)) = (entity, key(name(&block))) {
            out.push((library, entity, arch));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The selected names a design unit mentions that may be other units. The
/// `others` of [`UnitNames`] are only those whose prefix is one of
/// `libraries` (sorted), and none without.
fn unit_names(design_unit: &SyntaxNode, libraries: Option<&[String]>) -> UnitNames {
    let mut own: Vec<String> = Vec::new();
    for clause in descendants_where(design_unit, |k| k == SyntaxKind::LIBRARY_CLAUSE) {
        for list in clause.children() {
            for token in crate::syntax::idents(&list) {
                own.push(vfl_syntax::identifier_key(token.text()));
            }
        }
    }
    own.sort();
    own.dedup();
    let mut units = Vec::new();
    let mut others = Vec::new();
    for node in descendants_where(design_unit, |k| k == SyntaxKind::SELECTED_NAME) {
        let Some(prefix) = node.children().next() else {
            continue;
        };
        let Some(library) =
            simple_name_token(&prefix).map(|t| vfl_syntax::identifier_key(t.text()))
        else {
            continue;
        };
        let list =
            if matches!(library.as_str(), "work" | "std") || own.binary_search(&library).is_ok() {
                &mut units
            } else if libraries.is_some_and(|l| l.binary_search(&library).is_ok()) {
                &mut others
            } else {
                continue;
            };
        if let Some(suffix) =
            node.child_token(|k| matches!(k, SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
        {
            list.push((library, vfl_syntax::identifier_key(suffix.text())));
        }
    }
    for list in [&mut units, &mut others] {
        list.sort();
        list.dedup();
    }
    own.retain(|l| l != "work" && l != "std");
    UnitNames {
        architectures: Vec::new(),
        units,
        libraries: own,
        others,
    }
}

/// The libraries unit `id` sees through its primary unit and the contexts
/// it references, and theirs, apart from its own.
fn inherited_libraries<'a>(
    id: usize,
    units: &[UnitInfo],
    primaries: &[Option<UnitId>],
    names: &[&'a UnitNames],
    deps: &[Vec<UnitId>],
) -> Vec<&'a str> {
    let sources = |u: usize| {
        let contexts = deps[u]
            .iter()
            .filter(|&&d| units[d as usize].kind == DeclKind::Context);
        primaries[u].iter().chain(contexts).map(|&d| d as usize)
    };
    let mut seen = vec![id];
    let mut stack: Vec<usize> = sources(id).collect();
    let mut libraries = Vec::new();
    while let Some(u) = stack.pop() {
        if seen.contains(&u) {
            continue;
        }
        seen.push(u);
        libraries.extend(names[u].libraries.iter().map(String::as_str));
        stack.extend(sources(u));
    }
    libraries
}

/// Whether `files` and `units` are those of `previous`, in the same order,
/// texts aside.
fn same_structure(previous: &Analysis, files: &[AnalyzedFile], units: &[UnitInfo]) -> bool {
    previous.files.len() == files.len()
        && previous.units.len() == units.len()
        && previous.files.iter().zip(files).all(|(a, b)| {
            a.path == b.path
                && a.libraries == b.libraries
                && a.builtin == b.builtin
                && a.foreign.is_some() == b.foreign.is_some()
        })
        && previous.units.iter().zip(units).all(|(a, b)| {
            a.file == b.file
                && a.index == b.index
                && a.kind == b.kind
                && a.name == b.name
                && a.primary == b.primary
                && a.library == b.library
        })
}

/// A hash of what other units can see of a unit: its declarations (but not
/// where they are), its region, and the imports and libraries its
/// secondary units inherit.
fn interface_hash(result: &UnitResult) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for decl in &result.decls {
        decl.name.hash(&mut h);
        decl.spelling.hash(&mut h);
        decl.kind.hash(&mut h);
        decl.parent.hash(&mut h);
        decl.subtype.hash(&mut h);
        decl.type_def.hash(&mut h);
        decl.params.hash(&mut h);
        decl.width.hash(&mut h);
        decl.value.hash(&mut h);
        match &decl.members {
            Some(region) => {
                1u8.hash(&mut h);
                region.hash_into(&mut h);
            }
            None => 0u8.hash(&mut h),
        }
    }
    result.region.hash_into(&mut h);
    for import in &result.imports {
        import.hash_into(&mut h);
    }
    result.libraries.hash(&mut h);
    h.finish()
}

/// The other units that a unit's results refer to.
fn used_units(unit: UnitId, result: &UnitResult) -> Vec<UnitId> {
    let mut out: Vec<UnitId> = Vec::new();
    // Neighboring names mostly refer to the same unit.
    let mut add = |id: DeclId| {
        if out.last() != Some(&id.unit) {
            out.push(id.unit);
        }
    };
    for r in &result.refs {
        for t in &r.targets {
            if let crate::decl::Target::Decl(id) = t {
                add(*id);
            }
        }
    }
    for decl in &result.decls {
        decl.parent
            .into_iter()
            .chain(decl.subtype)
            .for_each(&mut add);
        decl.params
            .iter()
            .flat_map(|p| p.iter().copied())
            .for_each(&mut add);
        if let Some(region) = &decl.members {
            region.iter().for_each(&mut add);
        }
        if let Some(def) = &decl.type_def {
            def.decl_ids(&mut add);
        }
    }
    result.region.iter().for_each(&mut add);
    for import in &result.imports {
        import.decl_ids(&mut add);
    }
    out.sort_unstable();
    out.dedup();
    out.retain(|&u| u != unit);
    out.shrink_to_fit();
    out
}
