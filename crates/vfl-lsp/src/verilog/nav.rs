//! What the names of a Verilog file stand for: where each is declared and
//! used, in its file, in the other Verilog files of the project and in the
//! VHDL ones.
//!
//! Names are resolved as the lint rules resolve them
//! ([`vfl_lint::verilog_scope`]), on the tree of the file as it is
//! written, so that every place found is text an editor can show or
//! change. A [`Nav`] is made for one request and reads only the files the
//! request leads to: nothing here runs on an edit.

use std::cell::{OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rowan::NodeOrToken;
use rustc_hash::FxHashMap;
use vfl_lint::verilog_scope::{self as scope, Access, Decl, Kind, Scope};
use vfl_sema::{DeclId, DeclKind, FileId, Mode, foreign_key};
use vfl_syntax::green_walk::{ChildTokens, descendants_where, for_each_token};
use vfl_syntax::{TextRange, TextSize};
use vfl_verilog_syntax::summary::{self, Direction};
use vfl_verilog_syntax::{Standard, SyntaxKind as K, SyntaxNode, SyntaxToken};

use crate::refactor;
use crate::world::World;

/// What a name stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Symbol {
    /// Something a Verilog file declares: the file, by its index in the
    /// project, and the name where it is first declared.
    Decl(usize, TextRange),
    /// A VHDL entity that a Verilog module instantiates, or one of its
    /// ports or generics.
    Vhdl(DeclId),
    /// An included file.
    File(PathBuf),
}

/// A range of a file.
pub(crate) type Site = (PathBuf, TextRange);

/// A place that names a symbol.
pub(crate) struct Occurrence {
    /// The index of the Verilog file in the project.
    pub file: usize,
    pub range: TextRange,
    pub declaration: bool,
    /// How a value is used there; `None` where the name is not a value.
    pub access: Option<Access>,
}

/// What a go-to request asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Goto {
    Definition,
    Type,
    Implementation,
}

/// A design unit of a file. Its declarations are collected when a name is
/// first looked up in it.
struct Unit {
    node: SyntaxNode,
    name: SyntaxToken,
    scope: OnceCell<Scope>,
}

impl Unit {
    fn scope(&self) -> &Scope {
        self.scope.get_or_init(|| Scope::collect(&self.node))
    }

    fn named(&self) -> String {
        scope::ident(&self.name)
    }

    fn word(&self) -> &'static str {
        match self.node.kind() {
            K::MODULE_DECL => "module",
            K::INTERFACE_DECL => "interface",
            K::PROGRAM_DECL => "program",
            _ => "package",
        }
    }
}

struct File {
    root: SyntaxNode,
    /// What the file declares outside its units.
    scope: Scope,
    /// Its units, nested ones after the unit they are in.
    units: Vec<Unit>,
    /// The files of the project it includes.
    included: Vec<usize>,
}

impl File {
    /// The innermost unit around `range`.
    fn unit_at(&self, range: TextRange) -> Option<&Unit> {
        let around = |u: &&Unit| u.node.text_range().contains_range(range);
        self.units.iter().rev().find(around)
    }

    /// The unit whose name is at `range`.
    fn unit(&self, range: TextRange) -> Option<&Unit> {
        self.units.iter().find(|u| u.name.text_range() == range)
    }
}

/// The name of an identifier as written in `text`: without the backslash
/// and the white space of an escaped one.
fn ident_text(text: &str) -> &str {
    text.strip_prefix('\\').map_or(text, str::trim_end)
}

/// The range of a name without the white space that ends an escaped
/// identifier.
fn name_range(token: &SyntaxToken) -> TextRange {
    TextRange::at(
        token.text_range().start(),
        TextSize::of(token.text().trim_end()),
    )
}

/// The declarations of `scope` that are the same thing as `decl`: a port
/// and the net or variable that gives it a type, a type and its forward
/// declaration.
fn same<'s>(scope: &'s Scope, decl: &'s Decl) -> impl Iterator<Item = &'s Decl> {
    scope
        .named(&decl.name)
        .filter(move |d| d.region == decl.region && d.kind != Kind::Import)
}

fn is_port(kind: Kind) -> bool {
    matches!(kind, Kind::Port(_) | Kind::HeaderPort)
}

/// The identifier a data type names: the interface of `bus_if.master`,
/// the type of `pkg::state_t`.
fn type_name(data_type: &SyntaxNode) -> Option<SyntaxToken> {
    let name = data_type.children().find(|n| n.kind() == K::NAME_REF)?;
    if name.has_child(|k| k == K::DOT) {
        name.child_token(scope::is_ident)
    } else {
        name.last_child_token(scope::is_ident)
    }
}

/// Whether `connection` names its port alone (`.clk`), which connects the
/// signal of that name.
fn is_implicit(connection: &SyntaxNode) -> bool {
    connection.has_child(|k| k == K::DOT) && !connection.has_child(|k| k == K::LPAREN)
}

/// The ports and parameters an instantiation names: `(whether a
/// parameter, name)`.
fn named_connections(instantiation: &SyntaxNode) -> Vec<(bool, String)> {
    let lists = instantiation
        .children()
        .filter(|n| matches!(n.kind(), K::PARAM_VALUES | K::INSTANCE));
    lists
        .flat_map(|list| {
            let parameter = list.kind() == K::PARAM_VALUES;
            let connections = list.children().filter(|n| n.kind() == K::CONNECTION);
            connections.filter_map(move |c| {
                let name = scope::name_token(&c).filter(|_| c.has_child(|k| k == K::DOT))?;
                Some((parameter, scope::ident(&name)))
            })
        })
        .collect()
}

/// The names of a Verilog project, looked up for one request.
pub(crate) struct Nav<'w> {
    world: &'w World,
    files: RefCell<FxHashMap<usize, Rc<File>>>,
    /// The units looked up by name so far.
    units: RefCell<FxHashMap<String, Option<(usize, TextRange)>>>,
}

impl<'w> Nav<'w> {
    pub(crate) fn new(world: &'w World) -> Nav<'w> {
        Nav {
            world,
            files: RefCell::default(),
            units: RefCell::default(),
        }
    }

    fn file(&self, index: usize) -> Rc<File> {
        if let Some(file) = self.files.borrow().get(&index) {
            return file.clone();
        }
        let verilog = &self.world.project.verilog;
        let source = &verilog[index];
        let root = source.parse.syntax();
        let units = descendants_where(&root, scope::is_unit)
            .into_iter()
            .filter_map(|node| {
                Some(Unit {
                    name: scope::name_token(&node)?,
                    node,
                    scope: OnceCell::new(),
                })
            })
            .collect();
        // As the lint rules take it: the file whose path ends with the name.
        let included = (source.parse.includes().iter())
            .filter_map(|name| {
                let wanted = Path::new(name.trim_start_matches(['.', '/']));
                let found = |f: &vfl_project::VerilogFile| f.path.ends_with(wanted);
                verilog.iter().position(found).filter(|&i| i != index)
            })
            .collect();
        let file = Rc::new(File {
            scope: Scope::collect(&root),
            root,
            units,
            included,
        });
        self.files.borrow_mut().insert(index, file.clone());
        file
    }

    /// The unit named `name`: the file that declares it and its name
    /// there.
    fn unit(&self, name: &str) -> Option<(usize, TextRange)> {
        if let Some(found) = self.units.borrow().get(name) {
            return *found;
        }
        let key = vfl_project::module_key(name);
        let verilog = self.world.project.verilog.iter().enumerate();
        let found = verilog
            .filter(|(_, f)| f.summary.units.iter().any(|u| u.name == key))
            .find_map(|(i, _)| {
                let file = self.file(i);
                let unit = file.units.iter().find(|u| u.named() == name)?;
                Some((i, unit.name.text_range()))
            });
        self.units.borrow_mut().insert(name.to_owned(), found);
        found
    }

    /// What is declared at `range` of `file`: its unit, when it is in
    /// one, and its declaration, unless it is a unit itself.
    fn declared_at<R>(
        &self,
        file: usize,
        range: TextRange,
        f: impl FnOnce(Option<&Unit>, Option<(&Scope, &Decl)>) -> R,
    ) -> Option<R> {
        let source = self.file(file);
        if let Some(unit) = source.unit(range) {
            return Some(f(Some(unit), None));
        }
        let unit = source.unit_at(range);
        let scope = unit.map_or(&source.scope, Unit::scope);
        let decl = scope.decls.iter().find(|d| d.range == range)?;
        Some(f(unit, Some((scope, decl))))
    }

    /// The symbol `found`, declarations of one name in one region, are.
    /// A name an `import` gives is the one of the package.
    fn declared(&self, file: usize, scope: &Scope, found: &[&Decl], depth: u8) -> Option<Symbol> {
        match found.iter().find(|d| d.kind != Kind::Import) {
            Some(decl) => {
                let first = same(scope, decl)
                    .map(|d| d.range)
                    .min_by_key(|r| r.start())?;
                Some(Symbol::Decl(file, first))
            }
            None => {
                let import = found.first()?;
                let package = scope::tokens(&import.node).find(|t| scope::is_ident(t.kind()))?;
                let package = self.unit(&scope::ident(&package))?;
                self.member(package, &import.name, depth + 1)
            }
        }
    }

    /// What the unit at `unit` declares as `name`, at its own level.
    fn member(&self, unit: (usize, TextRange), name: &str, depth: u8) -> Option<Symbol> {
        // Packages that import from each other.
        if depth > 8 {
            return None;
        }
        let file = self.file(unit.0);
        let unit_node = file.unit(unit.1)?;
        let scope = unit_node.scope();
        let own: Vec<&Decl> = (scope.named(name))
            .filter(|d| d.region == unit_node.node)
            .collect();
        self.declared(unit.0, scope, &own, depth)
    }

    /// What `name` stands for at `at`: a declaration of its unit, of its
    /// file, of a package it imports or of a file it includes, or a unit.
    fn lookup(&self, file: usize, name: &str, at: &SyntaxNode) -> Option<Symbol> {
        let source = self.file(file);
        let unit = source.unit_at(at.text_range());
        if let Some(unit) = unit {
            let scope = unit.scope();
            let found = self.declared(file, scope, &scope.visible(name, at), 0);
            if found.is_some() {
                return found;
            }
        }
        let found = source.scope.visible(name, at);
        if let Some(found) = self.declared(file, &source.scope, &found, 0) {
            return Some(found);
        }
        let imports = unit
            .map(|u| u.scope().imports.as_slice())
            .unwrap_or_default();
        for package in imports.iter().chain(&source.scope.imports) {
            let found = self.unit(package).and_then(|p| self.member(p, name, 0));
            if found.is_some() {
                return found;
            }
        }
        for &other in &source.included {
            let included = self.file(other);
            let found: Vec<&Decl> = (included.scope.named(name))
                .filter(|d| d.region == included.root)
                .collect();
            let found = self.declared(other, &included.scope, &found, 0);
            if found.is_some() {
                return found;
            }
        }
        self.unit(name)
            .map(|(file, range)| Symbol::Decl(file, range))
    }

    /// The module an instantiation names: a Verilog unit, or else a VHDL
    /// entity that has the ports and parameters it names.
    fn module(&self, name: &str, instantiation: &SyntaxNode) -> Option<Symbol> {
        if let Some((file, range)) = self.unit(name) {
            return Some(Symbol::Decl(file, range));
        }
        let analysis = &self.world.analysis;
        if analysis.user_files().is_empty() {
            return None;
        }
        let key = foreign_key(name);
        let named = named_connections(instantiation);
        let mut units = analysis.units().iter().enumerate();
        units.find_map(|(unit, info)| {
            let file = &analysis.files()[info.file as usize];
            let unit = unit as vfl_sema::UnitId;
            let entity = info.kind == DeclKind::Entity
                && info.name == key
                && !file.builtin
                && file.foreign.is_none()
                && analysis.entity_takes(unit, named.iter().map(|(p, n)| (*p, n.as_str())));
            entity.then_some(Symbol::Vhdl(DeclId { unit, index: 0 }))
        })
    }

    /// The port or parameter the connection `connection` names.
    fn connection(&self, connection: &SyntaxNode, name: &str) -> Option<Symbol> {
        let list = connection.parent()?;
        let parameter = match list.kind() {
            K::INSTANCE => false,
            K::PARAM_VALUES => true,
            _ => return None,
        };
        let instantiation = list.parent().filter(|n| n.kind() == K::INSTANTIATION)?;
        let module = instantiation.first_child()?;
        let module = scope::ref_name(&module).filter(|_| module.kind() == K::NAME_REF)?;
        let wanted = |kind: Kind| match parameter {
            true => kind == Kind::Param,
            false => is_port(kind),
        };
        match self.module(&scope::ident(&module), &instantiation)? {
            Symbol::Decl(module_file, range) => {
                let found = self.member((module_file, range), name, 0)?;
                let Symbol::Decl(f, r) = found else {
                    return None;
                };
                let fits = self.declared_at(f, r, |_, decl| {
                    decl.is_some_and(|(scope, decl)| same(scope, decl).any(|d| wanted(d.kind)))
                });
                (fits == Some(true)).then_some(found)
            }
            Symbol::Vhdl(entity) => {
                let key = foreign_key(name);
                let decls = self.world.analysis.unit_decls(entity.unit);
                let index = decls.iter().position(|d| {
                    d.parent == Some(entity)
                        && d.name == key
                        && parameter != matches!(d.kind, DeclKind::Port { .. })
                })?;
                Some(Symbol::Vhdl(DeclId {
                    unit: entity.unit,
                    index: index as u32,
                }))
            }
            Symbol::File(_) => None,
        }
    }

    /// The unit whose declarations are selected in `symbol` (`bus.valid`,
    /// `u_sub.q`): itself, or the interface or module it is a port, an
    /// instance or a modport of.
    fn home(&self, symbol: &Symbol, depth: u8) -> Option<(usize, TextRange)> {
        let &Symbol::Decl(file, range) = symbol else {
            return None;
        };
        let own = self.declared_at(file, range, |unit, decl| match decl {
            None => Some(Some((file, range))),
            Some((_, d)) if d.kind == Kind::Modport => {
                Some(unit.map(|u| (file, u.name.text_range())))
            }
            Some(_) => None,
        })?;
        match own {
            Some(home) => home,
            // A type declared from another.
            None if depth < 4 => self.home(&self.type_of(symbol)?, depth + 1),
            None => None,
        }
    }

    /// The symbol whose declarations the expression `expr` selects in.
    fn selected_in(&self, file: usize, expr: &SyntaxNode) -> Option<Symbol> {
        match expr.kind() {
            K::NAME_REF | K::FIELD_EXPR => {
                self.resolve(file, &expr.last_child_token(scope::is_ident)?)
            }
            K::INDEX_EXPR | K::PAREN_EXPR => self.selected_in(file, &expr.first_child()?),
            _ => None,
        }
    }

    /// What the identifier `token` of `file` stands for.
    pub(crate) fn resolve(&self, file: usize, token: &SyntaxToken) -> Option<Symbol> {
        if !scope::is_ident(token.kind()) {
            return None;
        }
        let parent = token.parent()?;
        let name = scope::ident(token);
        match parent.kind() {
            K::NAME => {
                let owner = parent.parent()?;
                let modport = |n: &SyntaxNode| n.kind() == K::MODPORT_ITEM;
                match owner.kind() {
                    K::CONNECTION => self.connection(&owner, &name),
                    // `modport master (output valid)`: a signal of the
                    // interface.
                    K::PORT if owner.parent().is_some_and(|p| modport(&p)) => {
                        self.lookup(file, &name, &owner)
                    }
                    kind if scope::is_unit(kind) => Some(Symbol::Decl(file, token.text_range())),
                    _ => {
                        let found = self.declared_at(file, token.text_range(), |_, decl| {
                            let (scope, decl) = decl?;
                            self.declared(file, scope, &[decl], 0)
                        });
                        found.flatten()
                    }
                }
            }
            K::NAME_REF => {
                let parts: Vec<SyntaxToken> = scope::tokens(&parent).collect();
                let position = parts.iter().position(|t| t == token)?;
                if position >= 2 {
                    // `pkg::name`, `bus_if.master`.
                    let owner = &parts[position - 2];
                    let selected = matches!(parts[position - 1].kind(), K::COLON2 | K::DOT)
                        && scope::is_ident(owner.kind());
                    let unit = self.unit(&scope::ident(owner)).filter(|_| selected)?;
                    return self.member(unit, &name, 0);
                }
                let instantiation = parent.parent().filter(|p| {
                    p.kind() == K::INSTANTIATION && p.first_child().as_ref() == Some(&parent)
                });
                match (instantiation, parts.get(1).map(|t| t.kind())) {
                    (_, Some(K::COLON2)) => self.unit(&name).map(|(f, r)| Symbol::Decl(f, r)),
                    (Some(instantiation), _) => self.module(&name, &instantiation),
                    _ => self.lookup(file, &name, &parent),
                }
            }
            K::LABEL | K::END_LABEL => {
                let owner = parent.parent()?;
                // The name of a unit or of a routine, repeated at its end.
                let declared = scope::name_token(&owner).filter(|_| parent.kind() == K::END_LABEL);
                if let Some(declared) = declared.filter(|d| scope::ident(d) == name) {
                    return self.resolve(file, &declared);
                }
                // The first label of a block declares it.
                let mut labels = owner.children();
                let first = labels
                    .find(|n| matches!(n.kind(), K::LABEL | K::END_LABEL))
                    .and_then(|label| label.child_token(scope::is_ident))?;
                (scope::ident(&first) == name).then(|| Symbol::Decl(file, first.text_range()))
            }
            K::IMPORT_ITEM => {
                let package = scope::tokens(&parent).find(|t| scope::is_ident(t.kind()))?;
                let unit = self.unit(&scope::ident(&package))?;
                if package == *token {
                    Some(Symbol::Decl(unit.0, unit.1))
                } else {
                    self.member(unit, &name, 0)
                }
            }
            // `bus.valid`, `u_sub.q`: a declaration of the interface or of
            // the module.
            K::FIELD_EXPR => {
                let owner = self.selected_in(file, &parent.first_child()?)?;
                self.member(self.home(&owner, 0)?, &name, 0)
            }
            // `foreach (a[i])` declares `i`.
            K::FOREACH_STMT => {
                let own = self.declared_at(file, token.text_range(), |_, _| ());
                match own {
                    Some(()) => Some(Symbol::Decl(file, token.text_range())),
                    None => self.lookup(file, &name, &parent),
                }
            }
            // A name given to a macro.
            kind if scope::is_macro(kind) => self.lookup(file, &name, &parent),
            _ => None,
        }
    }

    /// The symbol of the type of `symbol`: the type of a signal, the
    /// module of an instance, the type of an enumeration name, what a
    /// function returns.
    fn type_of(&self, symbol: &Symbol) -> Option<Symbol> {
        let &Symbol::Decl(file, range) = symbol else {
            return None;
        };
        let token = self.declared_at(file, range, |_, decl| {
            let (scope, decl) = decl?;
            let own = |kind: K| decl.node.children().find(|n| n.kind() == kind);
            match decl.kind {
                Kind::Instance => {
                    let module = decl.node.parent()?.first_child()?;
                    scope::ref_name(&module).filter(|_| module.kind() == K::NAME_REF)
                }
                Kind::EnumMember => {
                    let mut around = decl.node.ancestors();
                    scope::name_token(&around.find(|n| n.kind() == K::TYPEDEF_DECL)?)
                }
                Kind::Function => type_name(&own(K::DATA_TYPE)?),
                _ => same(scope, decl).find_map(|d| type_name(d.data_type.as_ref()?)),
            }
        })??;
        self.resolve(file, &token)
    }

    /// The names that declare `symbol`, a declaration of a Verilog file.
    fn decl_ranges(&self, file: usize, range: TextRange) -> Vec<TextRange> {
        let found = self.declared_at(file, range, |_, decl| match decl {
            Some((scope, decl)) => same(scope, decl).map(|d| d.range).collect(),
            None => vec![range],
        });
        found.unwrap_or_else(|| vec![range])
    }

    /// The texts a file has when it may name `symbol`, a declaration of a
    /// Verilog file: `None` when only its own file can. A declaration of
    /// a module or an interface is named from elsewhere after a `.`
    /// (`.clk(clk)`, `bus.valid`); one of a package with the package.
    fn needles(&self, file: usize, range: TextRange) -> Option<Vec<String>> {
        let name = self.name(file, range);
        let found = self.declared_at(file, range, |unit, decl| {
            let Some((_, decl)) = decl else {
                return Some(vec![name.clone()]);
            };
            match unit {
                None if decl.region.kind() == K::SOURCE_FILE => Some(vec![name.clone()]),
                Some(unit) if decl.region == unit.node => Some(match unit.node.kind() {
                    K::PACKAGE_DECL => vec![unit.named(), name.clone()],
                    _ => vec![format!(".{name}")],
                }),
                _ => None,
            }
        });
        found.flatten()
    }

    /// The name declared at `range` of `file`.
    fn name(&self, file: usize, range: TextRange) -> String {
        let text = &self.world.project.verilog[file].text;
        ident_text(&text[std::ops::Range::<usize>::from(range)]).to_owned()
    }

    /// The files that may name `symbol`.
    fn candidates(&self, symbol: &Symbol) -> Vec<usize> {
        let verilog = &self.world.project.verilog;
        match symbol {
            &Symbol::Decl(file, range) => match self.needles(file, range) {
                None => vec![file],
                Some(needles) => (0..verilog.len())
                    .filter(|&i| {
                        i == file || needles.iter().all(|n| verilog[i].text.contains(n.as_str()))
                    })
                    .collect(),
            },
            Symbol::Vhdl(id) => {
                let analysis = &self.world.analysis;
                let entity = analysis.decl(*id).map(|d| match d.parent {
                    Some(parent) => analysis.decl(parent).map_or("", |p| p.name.as_str()),
                    None => d.name.as_str(),
                });
                let instantiates = |f: &vfl_project::VerilogFile| {
                    let instances = f.modules.iter().flat_map(|m| &m.instances);
                    let mut instances = instances.chain(f.binds.iter().map(|b| &b.instance));
                    instances.any(|i| Some(foreign_key(&i.module).as_str()) == entity)
                };
                (0..verilog.len())
                    .filter(|&i| instantiates(&verilog[i]))
                    .collect()
            }
            Symbol::File(_) => Vec::new(),
        }
    }

    /// Every place of the Verilog files (of `within` alone, when given)
    /// that names `symbol`, in order.
    pub(crate) fn occurrences(&self, symbol: &Symbol, within: Option<usize>) -> Vec<Occurrence> {
        let (name, declared) = match symbol {
            &Symbol::Decl(file, range) => (self.name(file, range), self.decl_ranges(file, range)),
            Symbol::Vhdl(id) => match self.world.analysis.decl(*id) {
                Some(decl) => (decl.name.clone(), Vec::new()),
                None => return Vec::new(),
            },
            Symbol::File(_) => return Vec::new(),
        };
        let vhdl = matches!(symbol, Symbol::Vhdl(_));
        let files = match within {
            Some(file) => vec![file],
            None => self.candidates(symbol),
        };
        let mut out = Vec::new();
        for file in files {
            let source = self.file(file);
            let mut found = Vec::new();
            for_each_token(&source.root, |kind, range, text| {
                let named = match vhdl {
                    true => foreign_key(text) == name,
                    false => ident_text(text) == name,
                };
                if scope::is_ident(kind) && named {
                    found.push(range);
                }
            });
            for range in found {
                let token = source.root.token_at_offset(range.start()).right_biased();
                let Some(token) = token.filter(|t| self.resolve(file, t).as_ref() == Some(symbol))
                else {
                    continue;
                };
                let declaration =
                    matches!(symbol, Symbol::Decl(f, _) if *f == file) && declared.contains(&range);
                out.push(Occurrence {
                    file,
                    range: name_range(&token),
                    declaration,
                    access: (!declaration).then(|| self.access(file, &token)).flatten(),
                });
            }
        }
        out
    }

    /// How the value named by `token` is used, when it is one.
    fn access(&self, file: usize, token: &SyntaxToken) -> Option<Access> {
        let name = token.parent().filter(|n| n.kind() == K::NAME_REF)?;
        let typed = matches!(name.parent()?.kind(), K::DATA_TYPE | K::INSTANTIATION);
        if typed || name.last_child_token(scope::is_ident).as_ref() != Some(token) {
            return None;
        }
        let port = |connection: &SyntaxNode| self.port_access(file, connection);
        Some(scope::access(&name, &port))
    }

    /// Whether the port `connection` names reads or drives what is
    /// connected to it.
    fn port_access(&self, file: usize, connection: &SyntaxNode) -> Option<Access> {
        let port = self.resolve(file, &scope::name_token(connection)?)?;
        match port {
            Symbol::Decl(f, range) => {
                let direction = self.declared_at(f, range, |_, decl| {
                    let (scope, decl) = decl?;
                    same(scope, decl).find_map(|d| match d.kind {
                        Kind::Port(direction) => direction,
                        _ => None,
                    })
                });
                Some(match direction?? {
                    Direction::Input => Access::Read,
                    Direction::Output => Access::Write,
                    Direction::Inout | Direction::Ref => Access::Both,
                })
            }
            Symbol::Vhdl(id) => match self.world.analysis.decl(id)?.kind {
                DeclKind::Port { mode: Mode::In, .. } => Some(Access::Read),
                DeclKind::Port {
                    mode: Mode::Out | Mode::Buffer,
                    ..
                } => Some(Access::Write),
                _ => None,
            },
            Symbol::File(_) => None,
        }
    }

    /// The name at `offset` of `file` and what it stands for.
    pub(crate) fn hit(&self, file: usize, offset: TextSize) -> Option<(TextRange, Symbol)> {
        let source = self.file(file);
        let tokens = source.root.token_at_offset(offset);
        let token = tokens.max_by_key(|t| scope::is_ident(t.kind()))?;
        if token.kind() == K::DIRECTIVE {
            return self.include(file, &token);
        }
        Some((name_range(&token), self.resolve(file, &token)?))
    }

    /// The file an `` `include `` directive names: in the directory of the
    /// file, in its include directories, or else the file of the project
    /// whose path ends with the name.
    fn include(&self, file: usize, directive: &SyntaxToken) -> Option<(TextRange, Symbol)> {
        let text = directive.text();
        let rest = text.strip_prefix("`include")?;
        let open = text.len() - rest.len() + rest.find(['"', '<'])? + 1;
        let len = text[open..].find(['"', '>'])?;
        let name = &text[open..open + len];
        let world = self.world;
        let source = &world.project.verilog[file];
        let config = world.config_of(&source.path);
        let (dirs, _) = vfl_project::verilog_settings(config, &world.root.dir, &source.path);
        let near = source.path.parent().map(Path::to_owned);
        let mut searched = near.into_iter().chain(dirs).map(|d| d.join(name));
        let wanted = Path::new(name.trim_start_matches(['.', '/']));
        let found = searched
            .find(|p| world.overlays.contains_key(p) || p.is_file())
            .or_else(|| {
                let mut paths = world.project.verilog.iter().map(|f| &f.path);
                paths.find(|p| p.ends_with(wanted)).cloned()
            })?;
        let start = directive.text_range().start() + TextSize::from(open as u32);
        let range = TextRange::at(start, TextSize::from(len as u32));
        Some((range, Symbol::File(found)))
    }

    /// The VHDL declarations of what is declared at `range` of `file`: a
    /// module that VHDL instantiates as an entity, its ports and its
    /// parameters.
    fn vhdl_ids(&self, file: usize, range: TextRange) -> Vec<DeclId> {
        let world = self.world;
        let path = &world.project.verilog[file].path;
        let Some(id) = world.any_file_id(path) else {
            return Vec::new();
        };
        let ranges = self.decl_ranges(file, range);
        let mut out = Vec::new();
        for unit in world.analysis.file_units(id) {
            let decls = world.analysis.unit_decls(unit).iter().enumerate();
            out.extend(
                decls
                    .filter(|(_, d)| d.file == id && ranges.contains(&d.range))
                    .map(|(index, _)| DeclId {
                        unit,
                        index: index as u32,
                    }),
            );
        }
        out
    }

    /// The Verilog symbol of a declaration the analysis has: a module, a
    /// port or a parameter of a Verilog file, or a VHDL entity, port or
    /// generic that Verilog modules may name.
    fn symbol_of(&self, id: DeclId) -> Option<Symbol> {
        let world = self.world;
        let decl = world.analysis.decl(id)?;
        let named = matches!(
            decl.kind,
            DeclKind::Entity | DeclKind::Port { .. } | DeclKind::Generic { .. }
        );
        if !named {
            return None;
        }
        if world.is_vhdl(decl.file) {
            let entity = |d: &vfl_sema::Decl| d.kind == DeclKind::Entity;
            let of_entity = match decl.parent {
                Some(parent) => world.analysis.decl(parent).is_some_and(entity),
                None => entity(decl),
            };
            return of_entity.then_some(Symbol::Vhdl(id));
        }
        let path = &world.analysis.files()[decl.file as usize].path;
        let file = world.project.verilog_index(path)?;
        let tokens = self.file(file).root.token_at_offset(decl.range.start());
        self.resolve(file, &tokens.right_biased()?)
    }

    /// Where `symbol` is declared.
    fn declarations(&self, symbol: &Symbol) -> Vec<Site> {
        let world = self.world;
        match symbol {
            &Symbol::Decl(file, range) => {
                let source = &world.project.verilog[file];
                let ranges = self.decl_ranges(file, range).into_iter();
                ranges
                    .map(|r| (source.path.clone(), self.trimmed(file, r)))
                    .collect()
            }
            Symbol::Vhdl(id) => {
                let decl = world.analysis.decl(*id);
                let site = decl
                    .and_then(|d| Some((crate::handlers::openable_path(world, d.file)?, d.range)));
                site.into_iter().collect()
            }
            Symbol::File(path) => vec![(path.clone(), TextRange::default())],
        }
    }

    /// `range`, the name of a declaration, without the white space that
    /// ends an escaped identifier.
    fn trimmed(&self, file: usize, range: TextRange) -> TextRange {
        let text = &self.world.project.verilog[file].text;
        let name = &text[std::ops::Range::<usize>::from(range)];
        TextRange::at(range.start(), TextSize::of(name.trim_end()))
    }

    /// Every place that names `symbol`, in the Verilog files and in the
    /// VHDL ones.
    fn references(&self, symbol: &Symbol, declarations: bool) -> Vec<Site> {
        let world = self.world;
        let verilog = &world.project.verilog;
        let mut out: Vec<Site> = self
            .occurrences(symbol, None)
            .into_iter()
            .filter(|o| declarations || !o.declaration)
            .map(|o| (verilog[o.file].path.clone(), o.range))
            .collect();
        let ids = match symbol {
            &Symbol::Decl(file, range) => self.vhdl_ids(file, range),
            Symbol::Vhdl(id) => vec![*id],
            Symbol::File(_) => Vec::new(),
        };
        if !ids.is_empty() {
            let linked = refactor::Symbol::Decls(refactor::linked(world, &ids, None));
            let found = refactor::occurrences(world, &linked, declarations, None);
            let files = world.analysis.files();
            out.extend(
                found
                    .into_iter()
                    .filter(|(file, _, _)| world.is_vhdl(*file) && !files[*file as usize].builtin)
                    .map(|(file, range, _)| (files[file as usize].path.clone(), range)),
            );
        }
        out.sort_by(|a, b| (&a.0, a.1.start(), a.1.end()).cmp(&(&b.0, b.1.start(), b.1.end())));
        out.dedup();
        out
    }

    /// What a hover on `symbol` says, in Markdown.
    fn describe(&self, symbol: &Symbol) -> Option<String> {
        let world = self.world;
        match symbol {
            Symbol::Vhdl(id) => {
                let sections = crate::handlers::decl_sections(world, &[*id]);
                (!sections.is_empty()).then(|| sections.join("\n\n---\n\n"))
            }
            Symbol::File(path) => {
                let shown = path.strip_prefix(&world.root.dir).unwrap_or(path);
                Some(format!("file `{}`", shown.display()))
            }
            &Symbol::Decl(file, range) => {
                let found = self.declared_at(file, range, |unit, decl| {
                    self.describe_decl(file, unit, decl)
                });
                let mut text = found??;
                // An instance, with the module it is of.
                let module = self
                    .type_of(symbol)
                    .filter(|_| text.starts_with("instance "));
                if let Some(module) = module.and_then(|m| self.describe(&m)) {
                    text.push_str("\n\n---\n\n");
                    text.push_str(&module);
                }
                Some(text)
            }
        }
    }

    fn describe_decl(
        &self,
        file: usize,
        unit: Option<&Unit>,
        decl: Option<(&Scope, &Decl)>,
    ) -> Option<String> {
        let source = &self.world.project.verilog[file];
        let text: &str = &source.text;
        let section = |what: &str, name: &str, place: &str, about: &str, code: &str| {
            let mut out = format!("{what} `{name}`{place}");
            for part in [about, code].into_iter().filter(|p| !p.is_empty()) {
                out.push_str("\n\n");
                out.push_str(part);
            }
            out
        };
        let code = |code: String| match code.is_empty() {
            true => code,
            false => format!("```systemverilog\n{code}\n```"),
        };
        let Some((scope, decl)) = decl else {
            let unit = unit?;
            let about = summary::leading_comment(&unit.node);
            let header = code(snippet(text, header(&unit.node)));
            return Some(section(unit.word(), &unit.named(), "", &about, &header));
        };
        let place = unit.map(|u| format!(" in {} `{}`", u.word(), u.named()));
        let place = place.unwrap_or_default();
        let group: Vec<&Decl> = same(scope, decl).collect();
        // The declaration that says the most: `output q` rather than `q`
        // in the list of a module.
        let shown = group.iter().find(|d| matches!(d.kind, Kind::Port(_)));
        let shown = *shown.unwrap_or(&decl);
        let statement = match shown.node.kind() {
            K::DECLARATOR => shown.node.parent()?,
            _ => shown.node.clone(),
        };
        let routine = matches!(shown.region.kind(), K::FUNCTION_DECL | K::TASK_DECL);
        let argument = routine && (is_port(shown.kind) || statement.kind() == K::PORT);
        // As the hover of a VHDL instance shows the ports and parameters
        // of a module.
        let module = unit.and_then(|u| {
            let range = u.name.text_range();
            source.modules.iter().find(|m| m.name_range == range)
        });
        let is = |range: TextRange| group.iter().any(|d| d.range == range);
        let whole = || snippet(text, statement.text_range());
        let (what, shown_code) = match shown.kind {
            _ if argument => ("argument", port_text(shown, &statement)),
            Kind::Port(_) | Kind::HeaderPort => {
                let port = module.and_then(|m| m.ports.iter().find(|p| is(p.name_range)));
                let declared = port.map(summary::Port::declaration);
                (
                    "port",
                    declared.unwrap_or_else(|| port_text(shown, &statement)),
                )
            }
            Kind::Param => {
                let parameter = module.and_then(|m| m.parameters.iter().find(|p| is(p.name_range)));
                let declared = parameter.map(summary::Parameter::declaration);
                (
                    "parameter",
                    declared.unwrap_or_else(|| one(&statement, &shown.node)),
                )
            }
            Kind::LocalParam => ("localparam", one(&statement, &shown.node)),
            Kind::Net => ("net", one(&statement, &shown.node)),
            // The variable of a loop has no declaration of its own.
            Kind::Var | Kind::Genvar if statement == shown.region => {
                let what = if shown.kind == Kind::Var {
                    "variable"
                } else {
                    "genvar"
                };
                (what, String::new())
            }
            Kind::Var => ("variable", one(&statement, &shown.node)),
            Kind::Genvar => ("genvar", one(&statement, &shown.node)),
            Kind::Type => ("type", whole()),
            Kind::Other if statement.kind() == K::TYPEDEF_DECL => ("type", whole()),
            Kind::EnumMember => {
                let inner = |n: &SyntaxNode| {
                    matches!(n.kind(), K::ENUM_MEMBER | K::ENUM_TYPE | K::DATA_TYPE)
                };
                let declaration = statement.ancestors().find(|n| !inner(n))?;
                ("enum member", snippet(text, declaration.text_range()))
            }
            Kind::Function => ("function", snippet(text, header(&statement))),
            Kind::Task => ("task", snippet(text, header(&statement))),
            Kind::Instance => {
                let module = statement.parent().and_then(|i| i.first_child());
                let module = module.map(|m| summary::collapsed(&m)).unwrap_or_default();
                let about = summary::describe(&statement, &statement.parent()?);
                let what = format!("instance `{}` of `{module}`{place}", shown.name);
                return Some(match about.is_empty() {
                    true => what,
                    false => format!("{what}\n\n{about}"),
                });
            }
            Kind::Label => ("block", String::new()),
            Kind::Modport => ("modport", summary::collapsed(&statement)),
            Kind::Import | Kind::Other => return None,
        };
        let about = summary::describe(&statement, &statement);
        Some(section(
            what,
            &shown.name,
            &place,
            &about,
            &code(shown_code),
        ))
    }

    /// Why `symbol`, a declaration of a Verilog file, cannot be renamed
    /// to `new_name`, if it cannot: with `found`, the places that name
    /// it.
    fn rename_refused(
        &self,
        symbol: &Symbol,
        new_name: &str,
        found: &[Occurrence],
    ) -> Result<(), String> {
        let &Symbol::Decl(file, range) = symbol else {
            return Err("nothing to rename here".into());
        };
        let world = self.world;
        let verilog = &world.project.verilog;
        let name = self.name(file, range);
        let shown = |file: usize| {
            let name = verilog[file].path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let mut files: Vec<usize> = found.iter().map(|o| o.file).collect();
        files.dedup();
        for &f in &files {
            let standard = world.verilog_standard(&verilog[f].path).unwrap_or_default();
            check_name(new_name, standard)?;
        }
        // What a macro makes is not in the text to change.
        let everywhere = self.needles(file, range).is_some();
        let made = (0..verilog.len())
            .filter(|&i| everywhere || i == file)
            .find(|&i| macro_makes(&verilog[i], &name));
        if let Some(made) = made {
            return Err(format!(
                "`{}` names `{name}` from a macro, which renaming does not change",
                shown(made)
            ));
        }
        let taken = || format!("cannot rename to `{new_name}`: `{new_name}` is already declared");
        // (whether a unit, a port, something an instance may connect; the
        // unit around it and the node that declares it)
        let facts = self.declared_at(file, range, |unit, decl| match decl {
            None => (true, false, None, unit.map(|u| u.node.clone())),
            Some((scope, decl)) => {
                let port = same(scope, decl).any(|d| is_port(d.kind));
                let home = unit.filter(|_| decl.is_signal()).map(|u| u.node.clone());
                (false, port, home, Some(decl.node.clone()))
            }
        });
        let (is_unit, port, home, node) = facts.ok_or("nothing to rename here")?;
        if is_unit {
            if self.unit(new_name).is_some() {
                return Err(taken());
            }
        } else if node.is_some_and(|node| self.lookup(file, new_name, &node).is_some()) {
            return Err(format!("{} there", taken()));
        }
        for occurrence in found.iter().filter(|o| !o.declaration) {
            let source = self.file(occurrence.file);
            let tokens = source.root.token_at_offset(occurrence.range.start());
            let Some(parent) = tokens.right_biased().and_then(|t| t.parent()) else {
                continue;
            };
            // `.clk`: the port and the signal are one name.
            let connection = parent.parent().filter(|c| c.kind() == K::CONNECTION);
            if connection.is_some_and(|c| is_implicit(&c)) {
                return Err(format!(
                    "`{}` connects `{name}` with `.{name}`, to the signal of that name",
                    shown(occurrence.file)
                ));
            }
            // A renamed use must not find another declaration.
            let plain = parent.kind() == K::NAME_REF && scope::is_simple_ref(&parent)
                || scope::is_macro(parent.kind());
            if plain && !is_unit && self.lookup(occurrence.file, new_name, &parent).is_some() {
                return Err(format!(
                    "{} where `{}` names `{name}`",
                    taken(),
                    shown(occurrence.file)
                ));
            }
        }
        if port {
            // `.*` connects the ports of the module by their names.
            let module = self.declared_at(file, range, |unit, _| unit.map(Unit::named));
            let module = module.flatten().unwrap_or_default();
            let star = |f: &vfl_project::VerilogFile| {
                let mut instances = f.modules.iter().flat_map(|m| &m.instances);
                instances.any(|i| i.module == module && i.connections.iter().any(|c| c.0 == "*"))
            };
            if let Some(i) = verilog.iter().position(star) {
                return Err(format!(
                    "`{}` connects the ports of `{module}` with `.*`, by their names",
                    shown(i)
                ));
            }
        }
        // A signal an instance of its module connects by its name alone.
        for instance in home.iter().flat_map(|unit| unit.descendants()) {
            if instance.kind() != K::INSTANCE {
                continue;
            }
            for connection in instance.children().filter(|n| n.kind() == K::CONNECTION) {
                let named = scope::name_token(&connection).filter(|_| is_implicit(&connection));
                let star = connection.has_child(|k| k == K::DOT_STAR) && {
                    // The module has a port of the name.
                    let module = instance.parent().and_then(|i| i.first_child());
                    let module = module.and_then(|m| scope::ref_name(&m));
                    let module = module.and_then(|m| self.resolve(file, &m));
                    let unit = module.and_then(|m| self.home(&m, 0));
                    unit.is_some_and(|unit| self.member(unit, &name, 0).is_some())
                };
                if star || named.is_some_and(|n| scope::ident(&n) == name) {
                    let how = if star {
                        ".*".to_owned()
                    } else {
                        format!(".{name}")
                    };
                    return Err(format!(
                        "`{}` connects `{name}` with `{how}`, to the port of that name",
                        shown(file)
                    ));
                }
            }
        }
        Ok(())
    }

    /// What renaming `symbol`, a declaration of a Verilog file, to
    /// `new_name` replaces in the Verilog files, or why it may not be
    /// renamed.
    fn rename_ranges(&self, symbol: &Symbol, new_name: &str) -> Result<Vec<Occurrence>, String> {
        let found = self.occurrences(symbol, None);
        self.rename_refused(symbol, new_name, &found)?;
        Ok(found)
    }
}

/// Whether `name` is an identifier of Verilog, simple or escaped, that
/// `standard` does not reserve.
fn check_name(name: &str, standard: Standard) -> Result<(), String> {
    let simple = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && (name.chars()).all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    let escaped =
        name.len() > 1 && name.starts_with('\\') && name[1..].chars().all(|c| c.is_ascii_graphic());
    if !simple && !escaped {
        Err(format!("`{name}` is not a Verilog identifier"))
    } else if simple && K::keyword(name, standard).is_some() {
        Err(format!("`{name}` is a reserved word"))
    } else {
        Ok(())
    }
}

/// Whether a macro of `file` expands to code that names `name`: a name
/// given to the macro is written in the file, and is not one.
fn macro_makes(file: &vfl_project::VerilogFile, name: &str) -> bool {
    let Some(expanded) = file.parse.expanded().filter(|e| e.text().contains(name)) else {
        return false;
    };
    let mut made = false;
    for_each_token(&expanded.syntax(), |kind, range, text| {
        if made || !scope::is_ident(kind) || ident_text(text) != name {
            return;
        }
        if let Some(used) = expanded.macro_use(range) {
            let written = &file.text[std::ops::Range::<usize>::from(used)];
            made = !scope::words(written).any(|word| word == name);
        }
    });
    made
}

/// From the start of a unit or of a routine to the `;` of its header.
fn header(node: &SyntaxNode) -> TextRange {
    let end = node.child_token(|k| k == K::SEMI);
    let end = end.map_or(node.text_range().end(), |t| t.text_range().end());
    TextRange::new(node.text_range().start(), end)
}

/// `range` of `text` as a hover shows it: 15 lines at most, indented from
/// where it starts.
fn snippet(text: &str, range: TextRange) -> String {
    let start = usize::from(range.start());
    let column = start - text[..start].rfind('\n').map_or(0, |i| i + 1);
    let code = &text[start..usize::from(range.end())];
    let mut lines: Vec<&str> = code.lines().take(15).collect();
    for line in lines.iter_mut().skip(1) {
        let indent = line.len() - line.trim_start().len();
        *line = &line[indent.min(column)..];
    }
    if code.lines().count() > lines.len() {
        lines.push("  ...");
    }
    lines.join("\n")
}

/// `statement` with `declarator` alone of those it declares:
/// `logic [7:0] b;` of `logic [7:0] a, b;`.
fn one(statement: &SyntaxNode, declarator: &SyntaxNode) -> String {
    let mut out = String::new();
    for element in statement.children_with_tokens() {
        let text = match &element {
            NodeOrToken::Node(n) if n.kind() == K::DECLARATOR && n != declarator => continue,
            NodeOrToken::Node(n) => summary::collapsed(n),
            NodeOrToken::Token(t) if t.kind().is_trivia() || t.kind() == K::COMMA => continue,
            NodeOrToken::Token(t) => t.text().to_owned(),
        };
        if !out.is_empty() && text != ";" {
            out.push(' ');
        }
        out.push_str(&text);
    }
    out
}

/// A port as it would be written alone: with the direction and the type
/// it takes from the port before it.
fn port_text(decl: &Decl, statement: &SyntaxNode) -> String {
    if statement.kind() != K::PORT {
        return one(statement, &decl.node);
    }
    let own = summary::collapsed(statement);
    let typed = scope::direction(statement).is_some()
        || statement.children().any(|n| n.kind() == K::DATA_TYPE);
    if typed {
        return own;
    }
    let direction = match decl.kind {
        Kind::Port(Some(direction)) => direction.as_str(),
        _ => "",
    };
    let data_type = decl.data_type.as_ref().map(summary::collapsed);
    let parts = [direction, data_type.as_deref().unwrap_or(""), &own];
    let parts: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    parts.join(" ")
}

/// The Verilog file at `path` that gets editor features, as a [`Nav`]
/// and its index in the project.
fn open<'w>(world: &'w World, path: &Path) -> Option<(Nav<'w>, usize)> {
    super::file(world, path)?;
    Some((Nav::new(world), world.project.verilog_index(path)?))
}

/// The hover text at `offset` of the Verilog file at `path`, in Markdown,
/// and the range it is about.
pub(crate) fn hover_at(
    world: &World,
    path: &Path,
    offset: TextSize,
) -> Option<(TextRange, String)> {
    let (nav, file) = open(world, path)?;
    let (range, symbol) = nav.hit(file, offset)?;
    Some((range, nav.describe(&symbol)?))
}

/// Where what is named at `offset` of the Verilog file at `path` is
/// declared, where its type is, or where it is implemented: the
/// declaration of a module, the architectures of a VHDL entity.
pub(crate) fn goto(world: &World, path: &Path, offset: TextSize, goto: Goto) -> Vec<Site> {
    let found = open(world, path).and_then(|(nav, file)| {
        let (_, symbol) = nav.hit(file, offset)?;
        Some(match (goto, &symbol) {
            (Goto::Definition, _) => nav.declarations(&symbol),
            // A type is its own, as a unit is.
            (Goto::Type, _) => match nav.type_of(&symbol) {
                Some(found) => nav.declarations(&found),
                None => {
                    let &Symbol::Decl(f, range) = &symbol else {
                        return None;
                    };
                    let is_type = |decl: Option<(&Scope, &Decl)>| {
                        decl.is_none_or(|(_, d)| d.kind == Kind::Type)
                    };
                    match nav.declared_at(f, range, |_, decl| is_type(decl)) {
                        Some(true) => nav.declarations(&symbol),
                        _ => Vec::new(),
                    }
                }
            },
            (Goto::Implementation, Symbol::Vhdl(id)) => {
                let found = crate::navigate::implementations_of(world, &[*id]);
                let path = |file: FileId| crate::handlers::openable_path(world, file);
                (found.into_iter())
                    .filter_map(|(file, range)| Some((path(file)?, range)))
                    .collect()
            }
            (Goto::Implementation, &Symbol::Decl(f, range)) => {
                let unit = nav.declared_at(f, range, |_, decl| decl.is_none());
                match unit {
                    Some(true) => nav.declarations(&symbol),
                    _ => Vec::new(),
                }
            }
            (Goto::Implementation, Symbol::File(_)) => Vec::new(),
        })
    });
    found.unwrap_or_default()
}

/// Every place of the project that names what is named at `offset` of
/// the Verilog file at `path`. `None` when no name is there.
pub(crate) fn references_at(
    world: &World,
    path: &Path,
    offset: TextSize,
    declarations: bool,
) -> Option<Vec<Site>> {
    let (nav, file) = open(world, path)?;
    let (_, symbol) = nav.hit(file, offset)?;
    Some(nav.references(&symbol, declarations))
}

/// The places of the Verilog file at `path` that name what is named at
/// `offset` in it, and how each uses it.
pub(crate) fn highlights_at(
    world: &World,
    path: &Path,
    offset: TextSize,
) -> Option<Vec<(TextRange, Option<Access>)>> {
    let (nav, file) = open(world, path)?;
    let (_, symbol) = nav.hit(file, offset)?;
    let found = nav.occurrences(&symbol, Some(file));
    Some(found.into_iter().map(|o| (o.range, o.access)).collect())
}

/// The name a rename at `offset` of the Verilog file at `path` would
/// change, if something that can be renamed is named there.
pub(crate) fn rename_range(
    world: &World,
    path: &Path,
    offset: TextSize,
) -> Result<TextRange, String> {
    let nothing = "nothing to rename here";
    let (nav, file) = open(world, path).ok_or(nothing)?;
    match nav.hit(file, offset).ok_or(nothing)? {
        (_, Symbol::File(_)) => Err(nothing.into()),
        (range, _) => Ok(range),
    }
}

/// The edits renaming what is named at `offset` of the Verilog file at
/// `path` to `new_name`, in the Verilog files and in the VHDL ones, or
/// why it may not be renamed.
pub(crate) fn rename_at(
    world: &World,
    path: &Path,
    offset: TextSize,
    new_name: &str,
) -> Result<Vec<(PathBuf, TextRange, String)>, String> {
    let nothing = "nothing to rename here";
    let (nav, file) = open(world, path).ok_or(nothing)?;
    let (_, symbol) = nav.hit(file, offset).ok_or(nothing)?;
    let ids = match &symbol {
        &Symbol::Decl(file, range) => nav.vhdl_ids(file, range),
        Symbol::Vhdl(id) => vec![*id],
        Symbol::File(_) => return Err(nothing.into()),
    };
    // What VHDL names too is renamed as from there, which comes back for
    // the Verilog files: the new name must be one of both languages.
    let linked = refactor::Symbol::Decls(refactor::linked(world, &ids, None));
    let vhdl = matches!(symbol, Symbol::Vhdl(_))
        || !ids.is_empty()
            && (crate::handlers::rename_ranges(world, &linked).iter())
                .any(|(file, _)| world.is_vhdl(*file));
    if vhdl {
        let edits = crate::handlers::rename_edits(world, &linked, new_name)?;
        let files = world.analysis.files();
        let edits = edits.into_iter();
        return Ok(edits
            .map(|(file, range, text)| (files[file as usize].path.clone(), range, text))
            .collect());
    }
    let verilog = &world.project.verilog;
    let found = nav.rename_ranges(&symbol, new_name)?.into_iter();
    Ok(found
        .map(|o| {
            // An escaped identifier ends at white space.
            let after = verilog[o.file].text[usize::from(o.range.end())..]
                .chars()
                .next();
            let space = new_name.starts_with('\\') && !after.is_some_and(char::is_whitespace);
            let text = format!("{new_name}{}", if space { " " } else { "" });
            (verilog[o.file].path.clone(), o.range, text)
        })
        .collect())
}

/// The places of the Verilog files that name the declarations `ids` of
/// the analysis: the instances of a VHDL entity and what they connect,
/// and what names a module, a port or a parameter of a Verilog file.
pub(crate) fn sites(world: &World, ids: &[DeclId], declarations: bool) -> Vec<Site> {
    let verilog = &world.project.verilog;
    if verilog.is_empty() {
        return Vec::new();
    }
    let nav = Nav::new(world);
    let mut out = Vec::new();
    for symbol in ids.iter().filter_map(|id| nav.symbol_of(*id)) {
        let found = nav.occurrences(&symbol, None).into_iter();
        out.extend(
            found
                .filter(|o| declarations || !o.declaration)
                .map(|o| (verilog[o.file].path.clone(), o.range)),
        );
    }
    out
}

/// What renaming the declarations `ids` of the analysis to `new_name`
/// replaces in the Verilog files for those a Verilog file declares (a
/// module, a port, a parameter), or why they may not be renamed.
pub(crate) fn foreign_ranges(
    world: &World,
    ids: &[DeclId],
    new_name: &str,
) -> Result<Vec<(FileId, TextRange)>, String> {
    let foreign = |id: &&DeclId| {
        let decl = world.analysis.decl(**id);
        decl.is_some_and(|d| !world.is_vhdl(d.file))
    };
    let mut out = Vec::new();
    let mut nav = None;
    for id in ids.iter().filter(foreign) {
        let nav = nav.get_or_insert_with(|| Nav::new(world));
        // A name a macro makes, or one nothing here resolves.
        let symbol = nav.symbol_of(*id).ok_or_else(|| {
            let name = world.analysis.decl(*id).map_or("", |d| d.spelling.as_str());
            format!("`{name}` is declared in a Verilog file where renaming cannot change it")
        })?;
        for occurrence in nav.rename_ranges(&symbol, new_name)? {
            let path = &world.project.verilog[occurrence.file].path;
            if let Some(file) = world.any_file_id(path) {
                out.push((file, occurrence.range));
            }
        }
    }
    Ok(out)
}
