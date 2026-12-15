//! Lint rules for Verilog and SystemVerilog files.
//!
//! The rules read the syntax tree of one file, with its macros expanded
//! when it uses macros (findings in what a macro expands to are reported
//! at the use of the macro), and what the other Verilog files of the
//! project declare: packages, compilation-unit declarations,
//! included files and modules with their ports (a [`Project`]). Rules that
//! mean the same in both languages share the VHDL rules' ids
//! (`sema/inferred-latch`, `style/positional-association`); the others
//! are `verilog/*`.

mod clocks;
mod fsm;
mod instances;
mod members;
mod names;
mod procedures;
pub mod scope;
mod statements;
mod style;
#[cfg(test)]
mod tests;
mod width;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_sema::{Analysis, ForeignModule, foreign_key};
use vfl_syntax::green_walk::{ChildTokens, descendants_where};
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, SyntaxToken, TextRange};

use crate::Finding;
use crate::naming::Convention;
use members::Members;
use scope::{Access, Scope, Use, is_unit, name_token};

/// What a file declares for other files to see, and what it uses of them.
#[derive(Debug, Default, Hash)]
pub struct Exports {
    /// Its modules, interfaces, programs and packages.
    units: Vec<String>,
    /// Its packages, with the names each declares.
    packages: Vec<(String, Vec<String>)>,
    /// Its packages and interfaces, with what each declares for the
    /// names selected in it.
    members: Vec<Members>,
    /// The units it selects names in (`p::x`) or uses as a type.
    selected: Vec<String>,
    /// What it declares outside units, in the compilation unit.
    globals: Vec<String>,
    /// The same with the types, for the names selected in them from a
    /// file that includes this one.
    file: Members,
    /// Every name it declares, for files that include it.
    names: Vec<String>,
    /// The packages it imports.
    imports: Vec<String>,
    /// The modules it instantiates.
    instantiated: Vec<String>,
    /// The names of its instances.
    instances: Vec<String>,
    /// The names it selects in with a `.`: `u_dut` of `u_dut.q`.
    bases: Vec<String>,
    /// The files it includes.
    includes: Vec<String>,
    /// Its units with a macro as an item, which may declare ports and
    /// parameters: `` `NESTED_TEST_SUITE ``.
    open: Vec<String>,
    /// The names it calls as functions or tasks, and every word of what
    /// it keeps as text: what may call a routine of a package.
    called: Vec<String>,
    /// The macros it defines.
    defined: Vec<String>,
    /// The macros it uses that nothing it sees defines.
    undefined: Vec<String>,
}

impl Exports {
    pub fn new(parse: &vfl_verilog_syntax::Parse) -> Exports {
        let mut out = Exports {
            includes: parse.includes().to_vec(),
            defined: parse.defined_macros().to_vec(),
            undefined: (parse.undefined_macros().iter())
                .map(|(name, _)| name.clone())
                .collect(),
            ..Exports::default()
        };
        // What the file declares with its macros expanded.
        let root = &parse.expanded_syntax();
        let file = Scope::collect(root);
        out.globals = file.decls.iter().map(|d| d.name.clone()).collect();
        out.file = Members::new("", root, &file);
        out.called.extend(file.hidden.iter().cloned());
        // A primitive, a checker and an `extern` module can be instantiated.
        let instantiable = |n: &SyntaxNode| {
            matches!(
                n.kind(),
                K::PRIMITIVE_DECL | K::CHECKER_DECL | K::EXTERN_DECL
            )
        };
        for declaration in root.children().filter(instantiable) {
            if let Some(name) = all_tokens(&declaration).find(|t| scope::is_ident(t.kind())) {
                out.globals.push(scope::ident(&name));
            }
        }
        out.names.extend(out.globals.iter().cloned());
        out.imports.extend(file.imports.iter().cloned());
        for unit in descendants_where(root, is_unit) {
            let Some(name) = name_token(&unit) else {
                continue;
            };
            let name = scope::ident(&name);
            let scope = Scope::collect(&unit);
            out.called.extend(scope.hidden.iter().cloned());
            let names: Vec<String> = scope.decls.iter().map(|d| d.name.clone()).collect();
            out.names.extend(names.iter().cloned());
            out.imports.extend(scope.imports.iter().cloned());
            let instances = (scope.decls.iter()).filter(|d| d.kind == scope::Kind::Instance);
            out.instances.extend(instances.map(|d| d.name.clone()));
            if unit.kind() == K::PACKAGE_DECL {
                // What it keeps as tokens declares names too: a class, a
                // covergroup, a DPI import, a `let`.
                let mut names = names;
                let mut hidden: Vec<&String> = scope.hidden.iter().collect();
                hidden.sort();
                names.extend(hidden.into_iter().cloned());
                out.packages.push((name.clone(), names));
            }
            if matches!(unit.kind(), K::PACKAGE_DECL | K::INTERFACE_DECL) {
                out.members.push(Members::new(&name, &unit, &scope));
            }
            if scope.open {
                out.open.push(name.clone());
            }
            out.units.push(name);
        }
        for node in root.descendants() {
            let callee = match node.kind() {
                K::INSTANTIATION => {
                    if let Some(module) = node
                        .first_child()
                        .filter(|n| n.kind() == K::NAME_REF)
                        .and_then(|n| scope::ref_name(&n))
                    {
                        out.instantiated.push(scope::ident(&module));
                    }
                    None
                }
                K::CALL_EXPR => node.first_child(),
                // `init;` enables a task.
                K::EXPR_STMT => node.first_child().filter(|n| n.next_sibling().is_none()),
                k if scope::is_macro(k) => {
                    out.called.extend(
                        all_tokens(&node)
                            .filter(|t| scope::is_ident(t.kind()))
                            .map(|t| scope::ident(&t)),
                    );
                    None
                }
                _ => None,
            };
            if let Some(name) = callee
                .filter(|n| n.kind() == K::NAME_REF)
                .and_then(|n| n.last_child_token(scope::is_ident))
            {
                out.called.push(scope::ident(&name));
            }
            if node.kind() == K::FIELD_EXPR
                && let Some(base) = node
                    .first_child()
                    .filter(|n| n.kind() == K::NAME_REF)
                    .and_then(|n| scope::ref_name(&n))
            {
                out.bases.push(scope::ident(&base));
            }
            if node.kind() != K::NAME_REF {
                continue;
            }
            let scoped = !scope::is_simple_ref(&node);
            if (scoped || node.parent().is_some_and(|p| p.kind() == K::DATA_TYPE))
                && let Some(first) = scope::ref_name(&node)
            {
                out.selected.push(scope::ident(&first));
            }
        }
        for list in [
            &mut out.imports,
            &mut out.called,
            &mut out.selected,
            &mut out.instantiated,
            &mut out.instances,
            &mut out.bases,
            &mut out.names,
            &mut out.defined,
            &mut out.undefined,
        ] {
            list.sort();
            list.dedup();
        }
        out
    }
}

/// What the Verilog files of a project declare, for the rules of each.
/// A module an instance instantiates.
#[derive(Clone, Copy, Hash)]
pub struct Target<'p> {
    pub module: &'p ForeignModule,
    /// Whether it is a VHDL entity, whose names have no case.
    pub vhdl: bool,
}

impl Target<'_> {
    fn same(&self, declared: &str, written: &str) -> bool {
        if self.vhdl {
            foreign_key(declared) == foreign_key(written)
        } else {
            declared == written
        }
    }

    /// The index of the port `name`.
    pub fn port(&self, name: &str) -> Option<usize> {
        let ports = &self.module.ports;
        ports.iter().position(|p| self.same(&p.name, name))
    }

    pub fn has_parameter(&self, name: &str) -> bool {
        let generics = &self.module.generics;
        generics.iter().any(|g| self.same(&g.name, name))
    }
}

pub struct Project<'a> {
    files: Vec<(PathBuf, Arc<Exports>)>,
    packages: FxHashMap<String, Vec<String>>,
    /// Where the packages and interfaces are: a file and an index in its
    /// `members`. `None` for a name declared twice.
    members: FxHashMap<String, Option<(usize, usize)>>,
    globals: FxHashSet<String>,
    units: FxHashSet<String>,
    /// The names of the instances of every file: what a name of a module
    /// below them may start with (`u_dut.q`, 1800-2017 23.8).
    instances: FxHashSet<String>,
    modules: FxHashMap<&'a str, Option<&'a ForeignModule>>,
    /// The VHDL entities the Verilog files instantiate, by name in lower
    /// case. `None` for a name two libraries have.
    entities: FxHashMap<String, Option<ForeignModule>>,
    /// The units declared more than once in a library, by whether they
    /// are packages and by name: the files that declare each.
    duplicates: FxHashMap<(bool, String), Vec<usize>>,
    /// The files that another file includes.
    included: FxHashSet<PathBuf>,
    /// Every name a file calls, gathered when a rule first asks.
    called: OnceLock<FxHashSet<String>>,
    /// The files by file name, in order, built when an include is first
    /// looked up: a scan of every file for each include of each file is
    /// what a refresh after an edit must not cost.
    by_name: OnceLock<FxHashMap<std::ffi::OsString, Vec<usize>>>,
    /// The first two files that define each macro, built when a definer
    /// is first looked up.
    definers: OnceLock<FxHashMap<String, (usize, Option<usize>)>>,
    /// A hash of what every file sees: the globals and the units.
    shared: u64,
}

impl<'a> Project<'a> {
    pub fn new(analysis: &'a Analysis, files: Vec<(PathBuf, Arc<Exports>)>) -> Project<'a> {
        let mut packages: FxHashMap<String, Vec<String>> = FxHashMap::default();
        let mut globals = FxHashSet::default();
        let mut units = FxHashSet::default();
        let mut instances = FxHashSet::default();
        let mut open = FxHashSet::default();
        let mut members: FxHashMap<String, Option<(usize, usize)>> = FxHashMap::default();
        for (file, (_, exports)) in files.iter().enumerate() {
            for (index, unit) in exports.members.iter().enumerate() {
                members
                    .entry(unit.name.clone())
                    .and_modify(|m| *m = None)
                    .or_insert(Some((file, index)));
            }
        }
        for (_, exports) in &files {
            open.extend(exports.open.iter().map(String::as_str));
            for (name, names) in &exports.packages {
                packages
                    .entry(name.clone())
                    .or_default()
                    .extend(names.iter().cloned());
            }
            globals.extend(exports.globals.iter().cloned());
            units.extend(exports.units.iter().cloned());
            instances.extend(exports.instances.iter().cloned());
        }
        // `export q::*;`: a package gives the names of those it imports
        // as its own, and so does a package that exports its names.
        let exporting: Vec<&Members> = (files.iter())
            .flat_map(|(_, e)| &e.members)
            .filter(|m| !m.reexported().is_empty())
            .collect();
        for _ in 0..exporting.len() {
            let mut grew = false;
            for members in &exporting {
                let imported = members.reexported().iter();
                let given: Vec<String> = (imported.filter_map(|p| packages.get(p)).flatten())
                    .cloned()
                    .collect();
                let Some(names) = packages.get_mut(&members.name) else {
                    continue;
                };
                let before = names.len();
                names.extend(given);
                names.sort();
                names.dedup();
                grew |= names.len() != before;
            }
            if !grew {
                break;
            }
        }
        // A module defined twice (two test benches), or whose macros may
        // declare more ports and parameters, is not looked up.
        let mut modules: FxHashMap<&str, Option<&ForeignModule>> = FxHashMap::default();
        let mut libraries: FxHashMap<&Path, &[String]> = FxHashMap::default();
        for (id, file) in analysis.files().iter().enumerate() {
            let Some(foreign) = analysis.foreign_modules(id as u32) else {
                continue;
            };
            libraries.insert(&file.path, &file.libraries);
            for module in foreign {
                let known = !module.open && !open.contains(module.name.as_str());
                modules
                    .entry(module.name.as_str())
                    .and_modify(|m| *m = None)
                    .or_insert(known.then_some(module));
            }
        }
        // The units declared more than once in a library: a package and a
        // module may share a name.
        let mut declared: FxHashMap<(bool, &str), Vec<usize>> = FxHashMap::default();
        for (index, (_, exports)) in files.iter().enumerate() {
            for name in &exports.units {
                let package = exports.packages.iter().any(|(p, _)| p == name);
                declared.entry((package, name)).or_default().push(index);
            }
        }
        let mut duplicates: FxHashMap<(bool, String), Vec<usize>> = FxHashMap::default();
        for ((package, name), list) in declared {
            let library = |i: usize| libraries.get(files[i].0.as_path()).copied();
            let shared = |a: usize, b: usize| match (library(a), library(b)) {
                (Some(a), Some(b)) => a.iter().any(|l| b.contains(l)),
                _ => true,
            };
            let clash = |&a: &usize| list.iter().filter(|&&b| shared(a, b)).count() > 1;
            let clashing: Vec<usize> = list.iter().copied().filter(clash).collect();
            if !clashing.is_empty() {
                duplicates.insert((package, name.to_owned()), clashing);
            }
        }
        // The VHDL entities the Verilog files instantiate, as modules. A
        // project without VHDL files, or whose Verilog files instantiate
        // only Verilog, looks nothing up.
        let mut entities: FxHashMap<String, Option<ForeignModule>> = FxHashMap::default();
        if !analysis.user_files().is_empty() {
            let wanted: FxHashSet<String> = (files.iter())
                .flat_map(|(_, e)| &e.instantiated)
                .filter(|name| !units.contains(*name))
                .map(|name| foreign_key(name))
                .collect();
            for (unit, info) in analysis.units().iter().enumerate() {
                let file = &analysis.files()[info.file as usize];
                if wanted.is_empty()
                    || info.kind != vfl_sema::DeclKind::Entity
                    || file.builtin
                    || file.foreign.is_some()
                    || !wanted.contains(&info.name)
                {
                    continue;
                }
                let module = analysis.entity_as_module(unit as u32);
                entities
                    .entry(info.name.clone())
                    .and_modify(|m| *m = None)
                    .or_insert(module);
            }
        }
        let mut sorted_globals: Vec<&String> = globals.iter().collect();
        sorted_globals.sort();
        let mut sorted_units: Vec<&String> = units.iter().collect();
        sorted_units.sort();
        let mut hasher = DefaultHasher::new();
        sorted_globals.hash(&mut hasher);
        sorted_units.hash(&mut hasher);
        let includes: Vec<(&Path, &[String])> = files
            .iter()
            .map(|(path, exports)| (path.as_path(), exports.includes.as_slice()))
            .collect();
        let included = vfl_project::included_files(&includes)
            .into_iter()
            .zip(&files)
            .filter(|(included, _)| *included)
            .map(|(_, (path, _))| path.clone())
            .collect();
        Project {
            files,
            packages,
            members,
            globals,
            units,
            instances,
            modules,
            entities,
            duplicates,
            included,
            called: OnceLock::new(),
            by_name: OnceLock::new(),
            definers: OnceLock::new(),
            shared: hasher.finish(),
        }
    }

    /// Whether `path` is a file that another file includes: its macros
    /// may come from that file.
    pub fn included(&self, path: &Path) -> bool {
        self.included.contains(path)
    }

    /// The first file, other than the one at `path`, that defines the
    /// macro `name`.
    fn definer(&self, path: &Path, name: &str) -> Option<&Path> {
        let definers = self.definers.get_or_init(|| {
            let mut definers: FxHashMap<String, (usize, Option<usize>)> = FxHashMap::default();
            for (index, (_, exports)) in self.files.iter().enumerate() {
                for name in &exports.defined {
                    definers
                        .entry(name.clone())
                        .and_modify(|(first, second)| {
                            if *first != index {
                                second.get_or_insert(index);
                            }
                        })
                        .or_insert((index, None));
                }
            }
            definers
        });
        let &(first, second) = definers.get(name)?;
        let file = |index: usize| self.files[index].0.as_path();
        Some(file(first))
            .filter(|file| *file != path)
            .or_else(|| second.map(file))
    }

    /// What the package or interface `name` declares, when one unit of
    /// the project has that name.
    fn members(&self, name: &str) -> Option<&Members> {
        let (file, index) = (*self.members.get(name)?)?;
        Some(&self.files[file].1.members[index])
    }

    /// The file `name` (as written after `` `include ``) names.
    fn include(&self, name: &str) -> Option<&Exports> {
        let name = name.trim_matches(['"', '<', '>']);
        if name.is_empty() {
            return None;
        }
        let wanted = Path::new(name);
        let by_name = self.by_name.get_or_init(|| {
            let mut by_name: FxHashMap<std::ffi::OsString, Vec<usize>> = FxHashMap::default();
            for (index, (path, _)) in self.files.iter().enumerate() {
                if let Some(name) = path.file_name() {
                    by_name.entry(name.to_owned()).or_default().push(index);
                }
            }
            by_name
        });
        (by_name.get(wanted.file_name()?)?.iter())
            .map(|&index| &self.files[index])
            .find(|(path, _)| path.ends_with(wanted))
            .map(|(_, e)| &**e)
    }

    /// The module `name` instantiates: a Verilog module, or else a VHDL
    /// entity, whose names are compared without case.
    pub fn module(&self, name: &str) -> Option<Target<'_>> {
        match self.modules.get(name) {
            Some(module) => module.map(|module| Target {
                module,
                vhdl: false,
            }),
            None => {
                let module = self.entities.get(&foreign_key(name))?.as_ref()?;
                Some(Target { module, vhdl: true })
            }
        }
    }

    /// Whether a file of the project calls a function or task `name`, or
    /// names it in what it keeps as text.
    pub fn called(&self, name: &str) -> bool {
        let called = self.called.get_or_init(|| {
            let lists = self.files.iter().flat_map(|(_, e)| &e.called);
            lists.cloned().collect()
        });
        called.contains(name)
    }

    /// Whether `name` is something of the project an instantiation can
    /// name: a unit, a primitive, or a VHDL entity.
    pub fn instantiable(&self, name: &str) -> bool {
        self.units.contains(name)
            || self.globals.contains(name)
            || (!self.entities.is_empty() && self.entities.contains_key(&foreign_key(name)))
    }

    /// The other files of its library that declare the unit `name` of the
    /// file at `path` too, and whether that file declares it again.
    pub fn duplicates(&self, path: &Path, package: bool, name: &str) -> (Vec<&Path>, bool) {
        let Some(files) = self.duplicates.get(&(package, name.to_owned())) else {
            return (Vec::new(), false);
        };
        let mut others: Vec<&Path> = (files.iter())
            .map(|&i| self.files[i].0.as_path())
            .filter(|p| *p != path)
            .collect();
        others.sort();
        others.dedup();
        let own = files.iter().filter(|&&i| self.files[i].0 == path).count();
        (others, own > 1)
    }

    /// A hash of what the findings of the file at `path` depend on beyond
    /// its own text.
    ///
    /// With `public`, the `public` option of `sema/unused-subprogram`,
    /// the routines of its packages are looked for in every file.
    pub fn dependencies(&self, path: &Path, exports: &Exports, public: bool) -> u64 {
        let mut hasher = DefaultHasher::new();
        if public {
            for members in exports.members.iter().filter(|m| !m.interface) {
                for name in members.routines() {
                    self.called(name).hash(&mut hasher);
                }
            }
        }
        self.shared.hash(&mut hasher);
        self.included(path).hash(&mut hasher);
        for package in &exports.imports {
            self.packages.get(package).hash(&mut hasher);
        }
        let included = (exports.includes.iter()).filter_map(|i| self.include(i));
        for include in &exports.includes {
            let include = self.include(include);
            include.map(|e| (&e.names, e.file.hash)).hash(&mut hasher);
        }
        for name in &exports.undefined {
            self.definer(path, name).hash(&mut hasher);
        }
        for name in &exports.bases {
            self.instances.contains(name).hash(&mut hasher);
        }
        for module in &exports.instantiated {
            self.module(module).hash(&mut hasher);
        }
        for name in &exports.units {
            let package = exports.packages.iter().any(|(p, _)| p == name);
            self.duplicates(path, package, name).hash(&mut hasher);
        }
        // The packages and interfaces it names, and those they name.
        let mut seen = FxHashSet::default();
        let mut queue: Vec<&String> = (exports.imports.iter())
            .chain(&exports.selected)
            .chain(&exports.instantiated)
            .chain(included.flat_map(|e| &e.file.mentions))
            .collect();
        while let Some(name) = queue.pop() {
            if !seen.insert(name) {
                continue;
            }
            match self.members.get(name) {
                Some(Some((file, index))) => {
                    let members = &self.files[*file].1.members[*index];
                    members.hash.hash(&mut hasher);
                    queue.extend(&members.mentions);
                }
                found => found.hash(&mut hasher),
            }
        }
        hasher.finish()
    }
}

/// What the rules need to know about one file.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub text: &'a str,
    pub root: &'a SyntaxNode,
    /// The file as parsed: `root` is its tree.
    pub parse: &'a vfl_verilog_syntax::Parse,
    pub path: &'a Path,
    pub includes: &'a [String],
    pub project: &'a Project<'a>,
    pub max_line_length: usize,
    pub indent: usize,
    pub conventions: &'a [(&'static str, Convention)],
    /// The `[lint]` table, for the options of the rules.
    pub lint: &'a vfl_config::LintConfig,
    /// Whether the file parses: the rules that need its meaning are
    /// skipped while it does not.
    pub parses: bool,
    /// Whether the file is SystemVerilog rather than Verilog.
    pub systemverilog: bool,
    /// The `allow` option of `style/magic-number`.
    pub magic_allow: &'a [i64],
    /// The `pattern` option of `style/file-header`.
    pub header: Option<&'a regex::Regex>,
    /// The options of the rules of `crate::structure`.
    pub structure: &'a crate::structure::Options,
}

impl Context<'_> {
    fn line(&self, offset: rowan::TextSize) -> usize {
        self.text[..usize::from(offset)].matches('\n').count() + 1
    }
}

/// A unit being checked, with what the rules share about it.
pub struct Unit<'a> {
    pub ctx: &'a Context<'a>,
    pub node: SyntaxNode,
    pub scope: Scope,
    pub uses: Vec<Use>,
    /// Its assignments, calls and selected names (`a.b`), in order: what
    /// several rules look at, found in the one walk that finds the uses.
    pub sites: Vec<SyntaxNode>,
    /// Whether `` `default_nettype none `` is in effect where it starts.
    pub nettype_none: bool,
    /// Names nothing declares, used where they declare an implicit net.
    pub implicit: FxHashSet<String>,
    /// For the header of an instantiated module: the values the instance
    /// gives its parameters, the others taking their defaults. `None` for
    /// a unit of the file, whose parameters are not known.
    pub given: Option<FxHashMap<String, Option<width::Linear>>>,
    /// The parts between `translate_off` and `translate_on` comments,
    /// found when a rule first asks.
    pub off: std::cell::OnceCell<Vec<TextRange>>,
}

impl Unit<'_> {
    /// The declaration of a name used in the unit, if it is one of its
    /// own.
    pub fn decl(&self, name: &str) -> Option<&scope::Decl> {
        self.scope.lookup(name)
    }

    /// Whether it is a module with ports: taken to be RTL, as a testbench
    /// has none.
    pub fn has_ports(&self) -> bool {
        self.node.kind() == K::MODULE_DECL
            && self.scope.decls.iter().any(|d| {
                matches!(d.kind, scope::Kind::Port(_) | scope::Kind::HeaderPort)
                    && d.region == self.node
            })
    }

    /// Whether `range` is between `// synthesis translate_off` and
    /// `// synthesis translate_on` comments (also `pragma`, `synopsys`,
    /// `synthesis_off`, `RTL_SYNTHESIS OFF`), which synthesis does not
    /// read.
    pub fn translated_off(&self, range: TextRange) -> bool {
        let off = self.off.get_or_init(|| {
            let mut out = Vec::new();
            let mut start = None;
            vfl_syntax::green_walk::for_each_token(&self.node, |kind, range, text| {
                let comment = matches!(kind, K::LINE_COMMENT | K::BLOCK_COMMENT);
                if !comment || !text.contains(['_', 'O']) {
                    return;
                }
                let text = text.to_ascii_lowercase();
                let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
                if has(&["translate_off", "synthesis_off", "rtl_synthesis off"]) {
                    start.get_or_insert(range.start());
                } else if has(&["translate_on", "synthesis_on", "rtl_synthesis on"])
                    && let Some(start) = start.take()
                {
                    out.push(TextRange::new(start, range.end()));
                }
            });
            out.extend(start.map(|start| TextRange::new(start, self.node.text_range().end())));
            out
        });
        off.iter().any(|off| off.contains_range(range))
    }

    /// The sites within `range`.
    pub fn sites_in(&self, range: TextRange) -> &[SyntaxNode] {
        let start = |n: &SyntaxNode| n.text_range().start();
        let from = self.sites.partition_point(|n| start(n) < range.start());
        let len = self.sites[from..].partition_point(|n| start(n) < range.end());
        &self.sites[from..from + len]
    }
}

pub fn check(ctx: &Context, enabled: impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    if enabled("style/line-length") || enabled("style/trailing-whitespace") || enabled("style/tabs")
    {
        // Asked only for lines that end with blanks; files without a block
        // comment skip the tree lookup.
        let blocks = std::cell::OnceCell::new();
        let in_comment = |at: usize| {
            *blocks.get_or_init(|| ctx.text.contains("/*"))
                && ctx
                    .root
                    .token_at_offset(vfl_verilog_syntax::TextSize::from(at as u32))
                    .right_biased()
                    .is_some_and(|t| t.kind() == vfl_verilog_syntax::SyntaxKind::BLOCK_COMMENT)
        };
        crate::style::lines(
            ctx.text,
            ctx.max_line_length,
            ctx.indent,
            &enabled,
            &in_comment,
            out,
        );
    }
    style::text(ctx, &enabled, out);
    preprocessor(ctx, &enabled, out);
    // The other rules read the code that is compiled: with its macros
    // expanded, when it uses macros.
    let Some(expanded) = ctx.parse.expanded() else {
        check_code(ctx, &enabled, out);
        return;
    };
    let root = expanded.syntax();
    let code = Context {
        text: expanded.text(),
        root: &root,
        ..*ctx
    };
    let mut findings = Vec::new();
    check_code(&code, &enabled, &mut findings);
    // A finding in what a macro expands to is reported at the use of the
    // macro, once, and cannot be fixed there.
    let mut seen = FxHashSet::default();
    for mut finding in findings {
        let written = expanded.written(finding.range);
        finding.range = expanded.range(finding.range);
        if !written {
            // A macro that is a constant is a switch of the configuration.
            if finding.rule == vfl_sema::codes::CONSTANT_CONDITION {
                continue;
            }
            finding.rename = None;
            if !seen.insert((finding.rule, finding.range, finding.message.clone())) {
                continue;
            }
        }
        finding.fix = finding
            .fix
            .filter(|fix| fix.edits.iter().all(|e| expanded.written(e.range)));
        for edit in finding.fix.iter_mut().flat_map(|fix| &mut fix.edits) {
            edit.range = expanded.range(edit.range);
        }
        out.push(finding);
    }
}

/// What the preprocessor could not resolve: files and macros.
fn preprocessor(ctx: &Context, enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    if let Some((kind, convention)) = ctx.conventions.iter().find(|(k, _)| *k == "macro") {
        let tokens = ctx
            .root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token());
        for token in tokens.filter(|t| t.kind() == K::DIRECTIVE) {
            let Some(rest) = token.text().strip_prefix("`define") else {
                continue;
            };
            let name = rest.trim_start();
            let name = &name[..name
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                .unwrap_or(name.len())];
            let Some(problem) = convention.check(name) else {
                continue;
            };
            let start = token.text_range().start()
                + rowan::TextSize::from((token.text().len() - rest.trim_start().len()) as u32);
            out.push(Finding::new(
                crate::naming::leak_id(kind),
                TextRange::at(start, rowan::TextSize::from(name.len() as u32)),
                format!("macro `{name}` {problem}"),
            ));
        }
    }
    let missing = ctx.parse.missing_includes();
    if enabled("verilog/missing-include") {
        for (name, range) in missing {
            let direct = ctx.text[*range].contains(name.as_str());
            let through = if direct {
                ""
            } else {
                ", which a file included here includes,"
            };
            out.push(Finding::new(
                "verilog/missing-include",
                *range,
                format!(
                    "`{name}`{through} is not in the directory of the file that includes it, in \
                     the `include_dirs` of `[verilog]` or among the files of the project"
                ),
            ));
        }
    }
    // A file that was not found may define them, and so may the file
    // that includes this one.
    if enabled("verilog/undefined-macro") && missing.is_empty() && !ctx.project.included(ctx.path) {
        let mut seen = FxHashSet::default();
        for (name, range) in ctx.parse.undefined_macros() {
            if !seen.insert(name) {
                continue;
            }
            let used = ctx.text[*range].trim_start_matches('`');
            let through = if used.starts_with(name.as_str()) {
                String::new()
            } else {
                let word = |c: char| c == '_' || c == '$' || c.is_ascii_alphanumeric();
                let user = used.split(|c: char| !word(c)).next();
                format!(", used in the expansion of `{}`,", user.unwrap_or_default())
            };
            // A file that is not included may define it.
            let definer = ctx.project.definer(ctx.path, name);
            let hint = match definer.and_then(Path::file_name) {
                Some(file) => format!(
                    "`{}` defines it: include that file, or list it in `define_files` of \
                     `[verilog]`",
                    file.to_string_lossy()
                ),
                None => "no `` `define `` before it in the file or in a file it includes, and \
                         none in `defines` or `define_files` of `[verilog]`"
                    .to_owned(),
            };
            out.push(Finding::new(
                "verilog/undefined-macro",
                *range,
                format!("the macro `{name}`{through} is not defined: {hint}"),
            ));
        }
    }
}

/// The rules that read the code of the file: `ctx.root` and `ctx.text`.
fn check_code(ctx: &Context, enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    let units = descendants_where(ctx.root, is_unit);
    if enabled("style/file-name") {
        file_name(ctx, &units, out);
    }
    style::file(&units, enabled, out);
    let directives = nettype_directives(ctx.root);
    if enabled("verilog/default-nettype") {
        default_nettype(ctx.text, &directives, &units, out);
    }
    if enabled(vfl_sema::codes::DUPLICATE_UNIT) {
        duplicate_units(ctx, &units, out);
    }
    for node in units {
        if enabled("style/process-label") {
            process_labels(&node, out);
        }
        if !ctx.parses {
            continue;
        }
        let scope = Scope::collect(&node);
        let port_access = |connection: &SyntaxNode| instances::port_access(ctx.project, connection);
        let (uses, sites) = scope::uses(&node, &port_access);
        let mut unit = Unit {
            ctx,
            nettype_none: nettype_none(&directives, node.text_range().start()),
            node,
            scope,
            uses,
            sites,
            implicit: FxHashSet::default(),
            given: None,
            off: Default::default(),
        };
        names::check(&mut unit, enabled, out);
        let procedures = procedures::procedures(&unit);
        procedures::check(&unit, &procedures, enabled, out);
        statements::check(&unit, &procedures, enabled, out);
        clocks::check(&unit, &procedures, enabled, out);
        fsm::check(&unit, enabled, out);
        width::check(&unit, enabled, out);
        instances::check(&unit, enabled, out);
        style::unit(&unit, &procedures, enabled, out);
    }
}

/// The non-trivia tokens of `node` and its descendants.
fn all_tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + '_ {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
}

fn file_name(ctx: &Context, units: &[SyntaxNode], out: &mut Vec<Finding>) {
    let Some(stem) = ctx.path.file_stem().and_then(|s| s.to_str()) else {
        return;
    };
    let names: Vec<(String, TextRange)> = units
        .iter()
        .filter(|u| u.parent().is_some_and(|p| p.kind() == K::SOURCE_FILE))
        .filter_map(name_token)
        .map(|t| (scope::ident(&t), t.text_range()))
        .collect();
    let Some((first, range)) = names.first() else {
        return;
    };
    if names.iter().all(|(name, _)| name != stem) {
        let extension = ctx
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("sv");
        out.push(Finding::new(
            "style/file-name",
            *range,
            format!(
                "file name does not match the unit it declares; expected `{first}.{extension}`"
            ),
        ));
    }
}

/// Units of the file that it, or another file of its library, declares
/// again.
fn duplicate_units(ctx: &Context, units: &[SyntaxNode], out: &mut Vec<Finding>) {
    let top = |u: &&SyntaxNode| u.parent().is_some_and(|p| p.kind() == K::SOURCE_FILE);
    let named: Vec<(&SyntaxNode, SyntaxToken)> = (units.iter().filter(top))
        .filter_map(|u| Some((u, name_token(u)?)))
        .collect();
    for (unit, name) in &named {
        let package = unit.kind() == K::PACKAGE_DECL;
        let (files, again) = ctx
            .project
            .duplicates(ctx.path, package, &scope::ident(name));
        let mut places: Vec<String> = Vec::new();
        if again {
            let same = |(u, n): &&(&SyntaxNode, SyntaxToken)| {
                u != unit && (u.kind() == K::PACKAGE_DECL) == package && n.text() == name.text()
            };
            for (_, other) in named.iter().filter(same) {
                places.push(format!("at line {}", ctx.line(other.text_range().start())));
            }
        }
        // Each file from where its path leaves that of this one.
        let shown = 3;
        for file in files.iter().take(shown) {
            let common = (file.components().zip(ctx.path.components()))
                .take_while(|(a, b)| a == b)
                .count();
            let rest: std::path::PathBuf = file.components().skip(common).collect();
            places.push(format!("in `{}`", rest.display()));
        }
        if files.len() > shown {
            places.push(format!("and in {} more files", files.len() - shown));
        }
        if places.is_empty() {
            continue;
        }
        let what = match unit.kind() {
            K::PACKAGE_DECL => "package",
            K::INTERFACE_DECL => "interface",
            K::PROGRAM_DECL => "program",
            _ => "module",
        };
        out.push(Finding::new(
            vfl_sema::codes::DUPLICATE_UNIT,
            name.text_range(),
            format!(
                "{what} `{}` is also declared {}",
                scope::ident(name),
                places.join(", ")
            ),
        ));
    }
}

/// The `` `default_nettype `` in effect at each offset: `(offset, none)`
/// for each directive that sets it.
fn nettype_directives(root: &SyntaxNode) -> Vec<(rowan::TextSize, bool)> {
    let mut out = Vec::new();
    vfl_syntax::green_walk::for_each_token(root, |kind, range, text| {
        if kind != K::DIRECTIVE {
            return;
        }
        let mut words = text.split_whitespace();
        match words.next() {
            Some("`default_nettype") => out.push((range.start(), words.next() == Some("none"))),
            Some("`resetall") => out.push((range.start(), false)),
            _ => {}
        }
    });
    out
}

/// Whether `` `default_nettype none `` is in effect at `offset`.
fn nettype_none(directives: &[(rowan::TextSize, bool)], offset: rowan::TextSize) -> bool {
    directives
        .iter()
        .take_while(|(at, _)| *at < offset)
        .last()
        .is_some_and(|(_, none)| *none)
}

fn default_nettype(
    text: &str,
    directives: &[(rowan::TextSize, bool)],
    units: &[SyntaxNode],
    out: &mut Vec<Finding>,
) {
    for unit in units.iter().filter(|u| u.kind() == K::MODULE_DECL) {
        if nettype_none(directives, unit.text_range().start()) {
            continue;
        }
        let Some(keyword) = all_tokens(unit).next() else {
            continue;
        };
        // On the line before the module; a name the code left undeclared
        // no longer compiles.
        let start = usize::from(keyword.text_range().start());
        let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let newline = if text[start..].contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        out.push(
            Finding::new(
                "verilog/default-nettype",
                keyword.text_range(),
                "`` `default_nettype none `` is not in effect here, so a name nothing declares becomes an implicit wire",
            )
            .with_fix(vfl_sema::Fix {
                title: "Add `` `default_nettype none ``".into(),
                edits: vec![vfl_sema::Edit {
                    range: TextRange::empty((line as u32).into()),
                    text: format!("`default_nettype none{newline}"),
                }],
                safe: false,
            }),
        );
    }
}

/// The body of a procedure: the statement after its keyword and its
/// event control, if any.
fn procedure_body(procedure: &SyntaxNode) -> Option<SyntaxNode> {
    let mut statement = procedure.children().next()?;
    while statement.kind() == K::TIMED_STMT {
        statement = statement
            .children()
            .find(|n| !matches!(n.kind(), K::EVENT_CONTROL | K::DELAY))?;
    }
    Some(statement)
}

/// The label of a block: `begin : name`.
fn block_label(block: &SyntaxNode) -> Option<SyntaxToken> {
    if block.kind() != K::BLOCK_STMT {
        return None;
    }
    let label = block
        .children()
        .find(|n| n.kind() == K::END_LABEL)
        .filter(|l| {
            l.prev_sibling_or_token()
                .into_iter()
                .flat_map(|e| std::iter::successors(Some(e), |e| e.prev_sibling_or_token()))
                .find(|e| !e.kind().is_trivia())
                .is_some_and(|e| e.kind() == K::BEGIN_KW)
        })?;
    scope::tokens(&label).find(|t| scope::is_ident(t.kind()))
}

fn process_labels(unit: &SyntaxNode, out: &mut Vec<Finding>) {
    for procedure in descendants_where(unit, |k| k == K::PROCEDURE) {
        let Some(keyword) = scope::tokens(&procedure).next() else {
            continue;
        };
        if !matches!(
            keyword.kind(),
            K::ALWAYS_KW | K::ALWAYS_COMB_KW | K::ALWAYS_FF_KW | K::ALWAYS_LATCH_KW
        ) {
            continue;
        }
        let labeled = procedure_body(&procedure).is_some_and(|b| block_label(&b).is_some());
        if !labeled {
            out.push(Finding::new(
                "style/process-label",
                keyword.text_range(),
                format!("`{}` block without a label", keyword.text()),
            ));
        }
    }
}

/// The ranges of a node's first and last non-trivia tokens, joined.
fn trimmed_range(node: &SyntaxNode) -> TextRange {
    let mut tokens = all_tokens(node);
    let Some(first) = tokens.next() else {
        return node.text_range();
    };
    let last = tokens.last().unwrap_or_else(|| first.clone());
    first.text_range().cover(last.text_range())
}

/// The uses within `range`.
fn uses_in(uses: &[Use], range: TextRange) -> impl Iterator<Item = &Use> {
    let start = uses.partition_point(|u| u.range.start() < range.start());
    uses[start..]
        .iter()
        .take_while(move |u| u.range.end() <= range.end())
}

/// The uses within `range` that read.
fn reads_in(uses: &[Use], range: TextRange) -> impl Iterator<Item = &Use> {
    uses_in(uses, range).filter(|u| u.access != Access::Write)
}
