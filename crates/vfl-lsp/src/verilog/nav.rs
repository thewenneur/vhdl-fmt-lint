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

pub(crate) mod assist;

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
    /// A macro, by its name: macros have one name space, whatever file
    /// defines them. `from` is the file it was named in, whose headers
    /// outside the project may define it.
    Macro { name: String, from: usize },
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
    /// Whether the name is not written there: `range` is a macro whose
    /// expansion names the symbol, or gives one name two meanings.
    pub made: bool,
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
    /// The code its `` `ifdef ``s leave out, parsed when first asked for.
    fragments: OnceCell<Vec<Fragment>>,
    /// The identifiers each macro use expands to, in the tree of the
    /// expanded file, by where the use starts.
    expansions: OnceCell<FxHashMap<TextSize, (TextRange, Vec<SyntaxToken>)>>,
}

/// Code that an `` `ifdef `` leaves out, parsed on its own: its names are
/// looked up from `anchor`, the node of the file it is in.
struct Fragment {
    start: TextSize,
    root: SyntaxNode,
    anchor: SyntaxNode,
    /// What it declares itself: outside its units, then in each of them.
    scopes: OnceCell<Vec<(SyntaxNode, Scope)>>,
}

impl Fragment {
    fn scopes(&self) -> &[(SyntaxNode, Scope)] {
        self.scopes.get_or_init(|| {
            let units = descendants_where(&self.root, scope::is_unit);
            let regions = std::iter::once(self.root.clone()).chain(units);
            regions.map(|n| (n.clone(), Scope::collect(&n))).collect()
        })
    }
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

/// The region a block is named in by the label after its `begin`: where
/// the label is a name, as in `gen_a[0].t`.
fn label_scope(block: &SyntaxNode) -> Option<SyntaxNode> {
    let owner = block.parent().filter(|p| p.kind() == K::GENERATE_FOR);
    scope::region_of(owner.as_ref().unwrap_or(block))
}

/// Whether `decl` is a name of `region` itself: declared at its level, or
/// the label of a block of it.
fn declared_in(decl: &Decl, region: &SyntaxNode) -> bool {
    decl.region == *region
        || decl.node.kind() == K::END_LABEL && label_scope(&decl.region).as_ref() == Some(region)
}

/// The names of the members of a `struct` or a `union`.
fn field_names(fields: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    let members = fields.children().filter(|n| n.kind() == K::STRUCT_MEMBER);
    let declarators = members.flat_map(|m| m.children().filter(|n| n.kind() == K::DECLARATOR));
    declarators.filter_map(|d| scope::name_token(&d))
}

/// The token that starts at or holds `offset`, found by a binary search
/// among the children at each level: `token_at_offset` builds every child
/// it passes over, which a search of each name of a long file cannot pay.
fn token_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let mut node = root.clone();
    loop {
        match node.child_or_token_at_range(TextRange::at(offset, 1.into()))? {
            rowan::NodeOrToken::Node(child) => node = child,
            rowan::NodeOrToken::Token(token) => return Some(token),
        }
    }
}

/// The member of a `struct` or a `union` whose name is at `range`: its
/// declaration and its declarator.
fn field_at(root: &SyntaxNode, range: TextRange) -> Option<(SyntaxNode, SyntaxNode)> {
    let token = token_at(root, range.start())?;
    let declarator = token.parent()?.parent()?;
    let member = declarator.parent()?;
    let field = token.text_range() == range
        && declarator.kind() == K::DECLARATOR
        && member.kind() == K::STRUCT_MEMBER;
    field.then_some((member, declarator))
}

/// Whether the `NAME_REF` `name` is the key of an item of an assignment
/// pattern (`'{name: 1}`).
fn is_key(name: &SyntaxNode) -> bool {
    let item = name.parent().filter(|p| p.kind() == K::PATTERN_ITEM);
    item.is_some_and(|i| i.first_child().as_ref() == Some(name) && i.has_child(|k| k == K::COLON))
}

/// Whether `token` follows a `.` or a `::`: a name selected in another.
fn is_selected(token: &SyntaxToken) -> bool {
    let mut before = std::iter::successors(token.prev_token(), SyntaxToken::prev_token);
    let before = before.find(|t| !t.kind().is_trivia());
    before.is_some_and(|t| matches!(t.kind(), K::DOT | K::COLON2))
}

/// Where the macro use `node` starts: at its backtick.
fn macro_start(node: &SyntaxNode) -> Option<TextSize> {
    let name = node.child_token(|k| matches!(k, K::MACRO_CALL | K::MACRO_REF))?;
    Some(name.text_range().start())
}

/// The compiler directives, which no macro can be named as.
const DIRECTIVES: [&str; 12] = [
    "define",
    "undef",
    "undefineall",
    "ifdef",
    "ifndef",
    "elsif",
    "else",
    "endif",
    "include",
    "timescale",
    "resetall",
    "line",
];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

/// The places of `text` that name the macro `name`, in code or in a
/// directive, compiled or not: the range of each name, and whether a
/// `` `define `` defines the macro there.
fn macro_names(text: &str, name: &str) -> Vec<(TextRange, bool)> {
    const TESTS: [&str; 3] = ["`ifdef", "`ifndef", "`elsif"];
    let mut out = Vec::new();
    for (at, _) in text.match_indices(name) {
        let (before, after) = (&text[..at], &text[at + name.len()..]);
        if before.ends_with(is_word) || after.starts_with(is_word) {
            continue;
        }
        let range = TextRange::at(TextSize::from(at as u32), TextSize::of(name));
        if before.ends_with('`') {
            // `` a``NAME `` pastes the word, and names no macro.
            if !before.ends_with("``") {
                out.push((range, false));
            }
            continue;
        }
        let head = before.trim_end_matches([' ', '\t']);
        // `` `ifdef (A && NAME) ``: anywhere in the condition.
        let line = before.rsplit('\n').next().unwrap_or_default().trim_start();
        let tested = TESTS
            .iter()
            .any(|t| line.starts_with(t) && !line.contains("//"));
        if head.len() < before.len() && head.ends_with("`define") {
            out.push((range, true));
        } else if tested
            || head.len() < before.len()
                && TESTS.iter().chain(&["`undef"]).any(|t| head.ends_with(t))
        {
            out.push((range, false));
        }
    }
    out
}

/// The `` `define `` that defines the macro named at `name` of `text`,
/// with the lines it goes on to.
fn define_range(text: &str, name: TextRange) -> TextRange {
    let start = text[..usize::from(name.start())].rfind('`').unwrap_or(0);
    let mut end = usize::from(name.end());
    loop {
        let line = text[end..].find('\n').map_or(text.len(), |i| end + i);
        end = line;
        if !text[..line].trim_end_matches('\r').ends_with('\\') || line == text.len() {
            break;
        }
        end += 1;
    }
    TextRange::new(TextSize::from(start as u32), TextSize::from(end as u32))
}

/// The names of a Verilog project, looked up for one request.
pub(crate) struct Nav<'w> {
    world: &'w World,
    files: RefCell<FxHashMap<usize, Rc<File>>>,
    /// The units looked up by name so far.
    units: RefCell<FxHashMap<String, Option<(usize, TextRange)>>>,
    /// What the files declare outside their units, looked up by name so
    /// far.
    globals: RefCell<FxHashMap<String, Option<Symbol>>>,
    /// Whether each file is one that another includes.
    headers: OnceCell<Vec<bool>>,
}

impl<'w> Nav<'w> {
    pub(crate) fn new(world: &'w World) -> Nav<'w> {
        Nav {
            world,
            files: RefCell::default(),
            units: RefCell::default(),
            globals: RefCell::default(),
            headers: OnceCell::new(),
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
            fragments: OnceCell::new(),
            expansions: OnceCell::new(),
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
        let node = self.file(unit.0).unit(unit.1)?.node.clone();
        self.member_in(unit.0, &node, name, depth)
    }

    /// What `region` of `file`, a unit, a routine or a block, declares
    /// as `name` at its own level; or, for a package, what it exports.
    fn member_in(&self, file: usize, region: &SyntaxNode, name: &str, depth: u8) -> Option<Symbol> {
        // Packages that import from each other.
        if depth > 8 {
            return None;
        }
        let source = self.file(file);
        let scope = (source.unit_at(region.text_range())).map_or(&source.scope, Unit::scope);
        let own: Vec<&Decl> = (scope.named(name))
            .filter(|d| declared_in(d, region))
            .collect();
        let found = self.declared(file, scope, &own, depth);
        if found.is_some() || region.kind() != K::PACKAGE_DECL {
            return found;
        }
        // `export q::*;`, `export *::*;`
        let exports = region.children().filter(|n| n.kind() == K::PACKAGE_EXPORT);
        for item in exports.flat_map(|e| e.children().filter(|n| n.kind() == K::IMPORT_ITEM)) {
            let mut idents = scope::tokens(&item).filter(|t| scope::is_ident(t.kind()));
            let packages = match idents.next() {
                Some(package) => vec![scope::ident(&package)],
                None => scope.imports.clone(),
            };
            if idents.next().is_some_and(|n| scope::ident(&n) != name) {
                continue;
            }
            let mut packages = packages.iter().filter_map(|p| self.unit(p));
            let found = packages.find_map(|p| self.member(p, name, depth + 1));
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// What `name` stands for at `at`: a declaration of its unit, of its
    /// file, of a package it imports or of a file it includes, a unit, or
    /// what another file declares outside its units.
    fn lookup(&self, file: usize, name: &str, at: &SyntaxNode) -> Option<Symbol> {
        let source = self.file(file);
        let unit = source.unit_at(at.text_range());
        if let Some(unit) = unit {
            let scope = unit.scope();
            let found = self.declared(file, scope, &scope.visible(name, at), 0);
            if found.is_some() {
                return found;
            }
            // The label of a block, named from outside the block.
            let named = |d: &&Decl| {
                let around = label_scope(&d.region).filter(|_| d.node.kind() == K::END_LABEL);
                around.is_some_and(|a| a.text_range().contains_range(at.text_range()))
            };
            let labels = scope.named(name).filter(named);
            if let Some(label) = labels.max_by_key(|d| d.region.text_range().start()) {
                return self.declared(file, scope, &[label], 0);
            }
        }
        let found = source.scope.visible(name, at);
        if let Some(found) = self.declared(file, &source.scope, &found, 0) {
            return Some(found);
        }
        let member = |package: &String| self.unit(package).and_then(|p| self.member(p, name, 0));
        let imports = unit
            .map(|u| u.scope().imports.as_slice())
            .unwrap_or_default();
        let found = imports.iter().chain(&source.scope.imports).find_map(member);
        if found.is_some() {
            return found;
        }
        for &other in &source.included {
            let included = self.file(other);
            let found: Vec<&Decl> = (included.scope.named(name))
                .filter(|d| d.region == included.root)
                .collect();
            let found = (self.declared(other, &included.scope, &found, 0))
                // `import pkg::*;` in a header.
                .or_else(|| included.scope.imports.iter().find_map(member));
            if found.is_some() {
                return found;
            }
        }
        (self
            .unit(name)
            .map(|(file, range)| Symbol::Decl(file, range)))
        .or_else(|| self.global(name))
    }

    /// Whether the code left out that `token` of `file` is in declares
    /// `name` itself, for where the token is; then, whether at its own
    /// level, which is the level of the code around it.
    fn left_out_decl(&self, file: usize, token: &SyntaxToken, name: &str) -> Option<bool> {
        let source = self.file(file);
        let parent = token.parent()?;
        let root = parent.ancestors().last()?;
        let fragment = source.fragments.get()?.iter().find(|f| f.root == root)?;
        let around = |(region, _): &&(SyntaxNode, Scope)| {
            region.text_range().contains_range(parent.text_range())
        };
        let mut scopes = fragment.scopes().iter().rev().filter(around);
        let found = scopes.find_map(|(_, scope)| scope.visible(name, &parent).pop())?;
        Some(found.region == fragment.root)
    }

    /// What `name`, written as `token`, stands for at `at`. In code left
    /// out (with `anchor`), a name that code declares is another thing
    /// than what the file declares, unless both are declared at one
    /// level: one declaration, written for each configuration.
    fn lookup_at(
        &self,
        file: usize,
        token: &SyntaxToken,
        name: &str,
        at: &SyntaxNode,
        anchor: Option<&SyntaxNode>,
    ) -> Option<Symbol> {
        let own = anchor.and_then(|_| self.left_out_decl(file, token, name));
        if own == Some(false) {
            return None;
        }
        let found = self.lookup(file, name, at)?;
        let level = || match found {
            Symbol::Decl(f, range) if f == file => {
                let region = self.declared_at(f, range, |_, decl| decl.map(|d| d.1.region.clone()));
                region.flatten() == at.ancestors().find(|n| scope::is_region(n.kind()))
            }
            _ => false,
        };
        (own.is_none() || level()).then_some(found)
    }

    /// What a file of the project declares as `name` outside its units:
    /// for a name that nothing the file sees declares, as the files of
    /// one compilation unit see each other. Not what a header declares,
    /// which is for the files that include it.
    fn global(&self, name: &str) -> Option<Symbol> {
        if let Some(found) = self.globals.borrow().get(name) {
            return found.clone();
        }
        let verilog = &self.world.project.verilog;
        let headers = self.headers.get_or_init(|| {
            let includes = |f: &'w vfl_project::VerilogFile| (&*f.path, f.parse.includes());
            let includes: Vec<(&Path, &[String])> = verilog.iter().map(includes).collect();
            vfl_project::included_files(&includes)
        });
        let mut files =
            (0..verilog.len()).filter(|&i| !headers[i] && verilog[i].text.contains(name));
        let found = files.find_map(|i| {
            let source = self.file(i);
            let found: Vec<&Decl> = (source.scope.named(name))
                .filter(|d| d.region == source.root)
                .collect();
            self.declared(i, &source.scope, &found, 0)
        });
        self.globals
            .borrow_mut()
            .insert(name.to_owned(), found.clone());
        found
    }

    /// The module an instantiation names: a Verilog unit, or else a VHDL
    /// entity that has the ports and parameters it names.
    fn module(&self, name: &str, instantiation: &SyntaxNode) -> Option<Symbol> {
        self.module_taking(name, &named_connections(instantiation))
    }

    /// The module named `name`: a Verilog unit, or else a VHDL entity
    /// that has the ports and parameters `named`, as
    /// [`named_connections`] gives them.
    fn module_taking(&self, name: &str, named: &[(bool, String)]) -> Option<Symbol> {
        if let Some((file, range)) = self.unit(name) {
            return Some(Symbol::Decl(file, range));
        }
        let analysis = &self.world.analysis;
        if analysis.user_files().is_empty() {
            return None;
        }
        let key = foreign_key(name);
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
            _ => None,
        }
    }

    /// The argument that a call names (`f(.name(1))`): one of the routine
    /// it calls.
    fn argument(
        &self,
        file: usize,
        argument: &SyntaxNode,
        name: &str,
        anchor: Option<&SyntaxNode>,
    ) -> Option<Symbol> {
        let call = argument.parent()?.parent()?;
        let callee = call.first_child().filter(|_| call.kind() == K::CALL_EXPR)?;
        let Symbol::Decl(f, range) = self.selected_in(file, &callee, anchor)? else {
            return None;
        };
        let routine = self.declared_at(f, range, |_, decl| decl.map(|(_, d)| d.node.clone()))??;
        let routine = Some(routine).filter(|r| matches!(r.kind(), K::FUNCTION_DECL | K::TASK_DECL));
        self.member_in(f, &routine?, name, 0)
    }

    /// The region whose declarations are selected in `symbol`
    /// (`bus.valid`, `u_sub.q`, `gen_a[0].t`): the unit itself, the
    /// interface or module it is a port, an instance or a modport of, or
    /// the block it is the label of.
    fn home(&self, symbol: &Symbol, depth: u8) -> Option<(usize, SyntaxNode)> {
        let &Symbol::Decl(file, range) = symbol else {
            return None;
        };
        let own = self.declared_at(file, range, |unit, decl| match decl {
            None => unit.map(|u| u.node.clone()),
            Some((_, d)) if d.kind == Kind::Modport => unit.map(|u| u.node.clone()),
            Some((_, d)) if d.kind == Kind::Label && d.node.kind() == K::END_LABEL => {
                Some(d.region.clone())
            }
            Some(_) => None,
        })?;
        match own {
            Some(home) => Some((file, home)),
            // A type declared from another.
            None if depth < 4 => self.home(&self.type_of(symbol)?, depth + 1),
            None => None,
        }
    }

    /// The `struct` or `union` whose members are selected in `symbol`, a
    /// signal, a type or a member of that type: its file and its node.
    fn fields(&self, symbol: &Symbol, depth: u8) -> Option<(usize, SyntaxNode)> {
        let &Symbol::Decl(file, range) = symbol else {
            return None;
        };
        let declared = self.declared_at(file, range, |_, decl| {
            let (scope, decl) = decl?;
            same(scope, decl).find_map(|d| d.data_type.clone())
        });
        let data_type = match declared {
            Some(data_type) => data_type?,
            None => {
                let (member, _) = field_at(&self.file(file).root, range)?;
                member.children().find(|n| n.kind() == K::DATA_TYPE)?
            }
        };
        let own = data_type.children().find(|n| n.kind() == K::STRUCT_TYPE);
        if let Some(own) = own {
            return Some((file, own));
        }
        // A type declared from another.
        let named = self.resolve(file, &type_name(&data_type).filter(|_| depth < 4)?)?;
        self.fields(&named, depth + 1)
    }

    /// What `name` selected in `owner` is (`owner.name`): a declaration
    /// of its unit or of its block, or a member of its `struct`.
    fn selected(&self, owner: &Symbol, name: &str) -> Option<Symbol> {
        if let Some((file, region)) = self.home(owner, 0) {
            return self.member_in(file, &region, name, 0);
        }
        let (file, fields) = self.fields(owner, 0)?;
        let field = field_names(&fields).find(|t| scope::ident(t) == name)?;
        Some(Symbol::Decl(file, field.text_range()))
    }

    /// The symbol whose declarations the expression `expr` selects in.
    fn selected_in(
        &self,
        file: usize,
        expr: &SyntaxNode,
        anchor: Option<&SyntaxNode>,
    ) -> Option<Symbol> {
        match expr.kind() {
            K::NAME_REF | K::FIELD_EXPR => {
                self.resolve_at(file, &expr.last_child_token(scope::is_ident)?, anchor)
            }
            K::INDEX_EXPR | K::PAREN_EXPR => self.selected_in(file, &expr.first_child()?, anchor),
            _ => None,
        }
    }

    /// The symbol whose type the assignment pattern `pattern` has: what
    /// it is assigned to or declared with, the type written before it,
    /// or the member it is the value of in another pattern.
    fn pattern_owner(
        &self,
        file: usize,
        pattern: &SyntaxNode,
        anchor: Option<&SyntaxNode>,
    ) -> Option<Symbol> {
        let parent = pattern.parent()?;
        let first = parent.first_child().filter(|f| f != pattern);
        match parent.kind() {
            K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN | K::ASSIGN_EXPR => {
                self.selected_in(file, &first?, anchor)
            }
            // `st_t'{a: 1}`
            K::ASSIGNMENT_PATTERN => match first.filter(|f| f.kind() == K::NAME_REF) {
                Some(named) => self.selected_in(file, &named, anchor),
                None => self.pattern_owner(file, &parent, anchor),
            },
            K::DECLARATOR => self.resolve_at(file, &scope::name_token(&parent)?, anchor),
            K::PATTERN_ITEM => self.selected_in(file, &first.filter(is_key)?, anchor),
            _ => None,
        }
    }

    /// What the identifier `token` of `file` stands for.
    pub(crate) fn resolve(&self, file: usize, token: &SyntaxToken) -> Option<Symbol> {
        self.resolve_at(file, token, None)
    }

    /// What the identifier `token` stands for in `file`. With `anchor`,
    /// the token is of code that is not the text of the file as it is
    /// compiled (what an `` `ifdef `` leaves out, what a macro expands
    /// to): it is read in its own tree, and what it names alone is
    /// looked up from `anchor`, the node of the file where that code is.
    fn resolve_at(
        &self,
        file: usize,
        token: &SyntaxToken,
        anchor: Option<&SyntaxNode>,
    ) -> Option<Symbol> {
        if !scope::is_ident(token.kind()) {
            return None;
        }
        let parent = token.parent()?;
        let name = scope::ident(token);
        let at = anchor.unwrap_or(&parent);
        match parent.kind() {
            K::NAME => {
                let owner = parent.parent()?;
                let modport = |n: &SyntaxNode| n.kind() == K::MODPORT_ITEM;
                let member = |n: SyntaxNode| n.kind() == K::STRUCT_MEMBER;
                match owner.kind() {
                    K::CONNECTION => self.connection(&owner, &name),
                    K::NAMED_ARG => self.argument(file, &owner, &name, anchor),
                    // `modport master (output valid)`: a signal of the
                    // interface.
                    K::PORT if owner.parent().is_some_and(|p| modport(&p)) => {
                        self.lookup_at(file, token, &name, anchor.unwrap_or(&owner), anchor)
                    }
                    K::DECLARATOR if owner.parent().is_some_and(member) => anchor
                        .is_none()
                        .then(|| Symbol::Decl(file, token.text_range())),
                    // Declared again where the file declares it.
                    _ if anchor.is_some() => self.lookup_at(file, token, &name, at, anchor),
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
                // `'{name: 1}`: a member, when the type is known.
                if is_key(&parent)
                    && let Some(owner) =
                        self.pattern_owner(file, &parent.parent()?.parent()?, anchor)
                    && let Some(field) = self.selected(&owner, &name)
                {
                    return Some(field);
                }
                let instantiation = parent.parent().filter(|p| {
                    p.kind() == K::INSTANTIATION && p.first_child().as_ref() == Some(&parent)
                });
                match (instantiation, parts.get(1).map(|t| t.kind())) {
                    (_, Some(K::COLON2)) => self.unit(&name).map(|(f, r)| Symbol::Decl(f, r)),
                    (Some(instantiation), _) => self.module(&name, &instantiation),
                    _ => self.lookup_at(file, token, &name, at, anchor),
                }
            }
            K::LABEL | K::END_LABEL => {
                let owner = parent.parent()?;
                // The name of a unit or of a routine, repeated at its end.
                let declared = scope::name_token(&owner).filter(|_| parent.kind() == K::END_LABEL);
                if let Some(declared) = declared.filter(|d| scope::ident(d) == name) {
                    return self.resolve_at(file, &declared, anchor);
                }
                if anchor.is_some() {
                    return self.lookup_at(file, token, &name, at, anchor);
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
            // `bus.valid`, `u_sub.q`, `gen_a[0].t`, `s.field`: a
            // declaration of the interface, of the module or of the
            // block, or a member of the `struct`.
            K::FIELD_EXPR => {
                let owner = self.selected_in(file, &parent.first_child()?, anchor)?;
                self.selected(&owner, &name)
            }
            // `foreach (a[i])` declares `i`.
            K::FOREACH_STMT => {
                let own = (anchor.is_none())
                    .then(|| self.declared_at(file, token.text_range(), |_, _| ()));
                match own.flatten() {
                    Some(()) => Some(Symbol::Decl(file, token.text_range())),
                    None => self.lookup_at(file, token, &name, at, anchor),
                }
            }
            // A name given to a macro: what it is where the macro puts
            // it, or else what it is where the macro is used.
            kind if scope::is_macro(kind) => {
                let outer = parent.ancestors().take_while(|n| scope::is_macro(n.kind()));
                let made = outer.last().filter(|_| anchor.is_none()).and_then(|outer| {
                    let source = self.file(file);
                    let (_, made) = self.expansions(file, &source).get(&macro_start(&outer)?)?;
                    let mut made = made.iter().filter(|t| scope::ident(t) == name).peekable();
                    made.peek()?;
                    Some(made.find_map(|t| self.resolve_at(file, t, Some(&outer))))
                });
                made.unwrap_or_else(|| self.lookup_at(file, token, &name, at, anchor))
            }
            // Code that does not parse alone.
            _ if anchor.is_some() && !is_selected(token) => {
                self.lookup_at(file, token, &name, at, anchor)
            }
            _ => None,
        }
    }

    /// The code the `` `ifdef ``s of `file` leave out, each piece parsed
    /// on its own.
    fn fragments<'f>(&self, file: usize, source: &'f File) -> &'f [Fragment] {
        source.fragments.get_or_init(|| {
            let verilog = &self.world.project.verilog[file];
            let mut out = Vec::new();
            if !verilog.text.contains("`if") {
                return out;
            }
            let standard = self.world.verilog_standard(&verilog.path);
            let standard = standard.unwrap_or_default();
            let mut inactive = Vec::new();
            for_each_token(&source.root, |kind, range, _| {
                if kind == K::INACTIVE {
                    inactive.push(range);
                }
            });
            for range in inactive {
                let token = token_at(&source.root, range.start());
                let Some(anchor) = token.and_then(|t| t.parent()) else {
                    continue;
                };
                // What a piece leaves out itself is a piece too.
                let mut todo = vec![(range.start(), &verilog.text[range])];
                while let Some((start, text)) = todo.pop() {
                    let root = vfl_verilog_syntax::parse(text, standard).syntax();
                    for_each_token(&root, |kind, range, _| {
                        if kind == K::INACTIVE {
                            todo.push((start + range.start(), &text[range]));
                        }
                    });
                    let anchor = anchor.clone();
                    out.push(Fragment {
                        start,
                        root,
                        anchor,
                        scopes: OnceCell::new(),
                    });
                }
            }
            out
        })
    }

    /// The identifiers each macro use of `file` expands to, by where the
    /// use starts: the range of the use, and the tokens in the tree of
    /// the expanded file.
    fn expansions<'f>(
        &self,
        file: usize,
        source: &'f File,
    ) -> &'f FxHashMap<TextSize, (TextRange, Vec<SyntaxToken>)> {
        source.expansions.get_or_init(|| {
            let mut out: FxHashMap<TextSize, (TextRange, Vec<SyntaxToken>)> = FxHashMap::default();
            let Some(expanded) = self.world.project.verilog[file].parse.expanded() else {
                return out;
            };
            let root = expanded.syntax();
            let mut made = Vec::new();
            for_each_token(&root, |kind, range, _| {
                if scope::is_ident(kind)
                    && let Some(used) = expanded.macro_use(range)
                {
                    made.push((range, used));
                }
            });
            for (range, used) in made {
                if let Some(token) = token_at(&root, range.start()) {
                    let entry = out.entry(used.start()).or_insert((used, Vec::new()));
                    entry.1.push(token);
                }
            }
            out
        })
    }

    /// The symbol of the type of `symbol`: the type of a signal, the
    /// module of an instance, the type of an enumeration name, what a
    /// function returns.
    fn type_of(&self, symbol: &Symbol) -> Option<Symbol> {
        let &Symbol::Decl(file, range) = symbol else {
            return None;
        };
        let declared = self.declared_at(file, range, |_, decl| {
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
        });
        let token = match declared {
            Some(token) => token?,
            // A member of a `struct`.
            None => {
                let (member, _) = field_at(&self.file(file).root, range)?;
                type_name(&member.children().find(|n| n.kind() == K::DATA_TYPE)?)?
            }
        };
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

    /// The text a file has when it may name what is declared at `range`
    /// of `file`. What a module, an interface, a routine or a block
    /// declares is named from elsewhere after a `.` (`.clk(clk)`,
    /// `bus.valid`, `gen_a[0].t`, `f(.n(1))`); anything else by its name.
    fn needle(&self, file: usize, range: TextRange) -> String {
        let name = self.name(file, range);
        let local = self.declared_at(file, range, |unit, decl| match (unit, decl) {
            (_, None) => false,
            (None, Some((_, d))) => d.region.kind() != K::SOURCE_FILE,
            (Some(unit), Some((_, d))) => {
                unit.node.kind() != K::PACKAGE_DECL || d.region != unit.node
            }
        });
        let text = &self.world.project.verilog[file].text;
        let escaped = text[usize::from(range.start())..].starts_with('\\');
        match local {
            Some(true) if !escaped => format!(".{name}"),
            _ => name,
        }
    }

    /// The name declared at `range` of `file`.
    fn name(&self, file: usize, range: TextRange) -> String {
        let text = &self.world.project.verilog[file].text;
        ident_text(&text[std::ops::Range::<usize>::from(range)]).to_owned()
    }

    /// The files that may name `symbol`: those that have its name, or
    /// macros that expand to it.
    fn candidates(&self, symbol: &Symbol) -> Vec<usize> {
        let verilog = &self.world.project.verilog;
        match symbol {
            &Symbol::Decl(file, range) => {
                let needle = self.needle(file, range);
                let has = |f: &vfl_project::VerilogFile| {
                    let expanded = f.parse.expanded();
                    f.text.contains(&needle) || expanded.is_some_and(|e| e.text().contains(&needle))
                };
                (0..verilog.len())
                    .filter(|&i| i == file || has(&verilog[i]))
                    .collect()
            }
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
                // Or names it in code that an `` `ifdef `` leaves out.
                let left_out = |f: &vfl_project::VerilogFile| {
                    let name = entity.filter(|_| f.text.contains("`if"));
                    name.is_some_and(|name| f.text.to_ascii_lowercase().contains(name))
                };
                (0..verilog.len())
                    .filter(|&i| instantiates(&verilog[i]) || left_out(&verilog[i]))
                    .collect()
            }
            Symbol::Macro { name, .. } => (0..verilog.len())
                .filter(|&i| verilog[i].text.contains(name.as_str()))
                .collect(),
            Symbol::File(_) => Vec::new(),
        }
    }

    /// Every place of the Verilog files (of `within` alone, when given)
    /// that names `symbol`, in order: in the code as it is compiled, in
    /// the code an `` `ifdef `` leaves out, and where a macro expands to
    /// its name.
    pub(crate) fn occurrences(&self, symbol: &Symbol, within: Option<usize>) -> Vec<Occurrence> {
        let (name, declared) = match symbol {
            &Symbol::Decl(file, range) => (self.name(file, range), self.decl_ranges(file, range)),
            Symbol::Vhdl(id) => match self.world.analysis.decl(*id) {
                Some(decl) => (decl.name.clone(), Vec::new()),
                None => return Vec::new(),
            },
            Symbol::Macro { name, .. } => return self.macro_occurrences(name, within),
            Symbol::File(_) => return Vec::new(),
        };
        let vhdl = matches!(symbol, Symbol::Vhdl(_));
        let named = |text: &str| match vhdl {
            true => foreign_key(text) == name,
            false => ident_text(text) == name,
        };
        // The tokens of a tree that have the name.
        let spelled = |root: &SyntaxNode| {
            let mut found = Vec::new();
            for_each_token(root, |kind, range, text| {
                if scope::is_ident(kind) && named(text) {
                    found.push(range);
                }
            });
            let token = |range: TextRange| token_at(root, range.start());
            found.into_iter().filter_map(token).collect::<Vec<_>>()
        };
        let files = match within {
            Some(file) => vec![file],
            None => self.candidates(symbol),
        };
        let mut out = Vec::new();
        for file in files {
            let source = self.file(file);
            let verilog = &self.world.project.verilog[file];
            let start = out.len();
            for token in spelled(&source.root) {
                if self.resolve(file, &token).as_ref() != Some(symbol) {
                    continue;
                }
                let range = token.text_range();
                let declaration =
                    matches!(symbol, Symbol::Decl(f, _) if *f == file) && declared.contains(&range);
                out.push(Occurrence {
                    file,
                    range: name_range(&token),
                    declaration,
                    access: (!declaration).then(|| self.access(file, &token)).flatten(),
                    made: false,
                });
            }
            let other = |range: TextRange, made: bool| Occurrence {
                file,
                range,
                declaration: false,
                access: None,
                made,
            };
            for fragment in self.fragments(file, &source) {
                for token in spelled(&fragment.root) {
                    let found = self.resolve_at(file, &token, Some(&fragment.anchor));
                    if found.as_ref() == Some(symbol) {
                        out.push(other(name_range(&token) + fragment.start, false));
                    }
                }
            }
            // What macros make: the name where no text of the use has
            // it, or with another meaning than the text has.
            let expanded = verilog.parse.expanded();
            if expanded.is_some_and(|e| e.text().split(|c| !is_word(c)).any(named)) {
                for (start, (used, made)) in self.expansions(file, &source) {
                    let tokens = source.root.token_at_offset(*start);
                    let Some(anchor) = tokens.right_biased().and_then(|t| t.parent()) else {
                        continue;
                    };
                    let found: Vec<Option<Symbol>> = (made.iter())
                        .filter(|t| named(t.text()))
                        .map(|t| self.resolve_at(file, t, Some(&anchor)))
                        .collect();
                    if !found.iter().any(|f| f.as_ref() == Some(symbol)) {
                        continue;
                    }
                    let written = scope::words(&verilog.text[*used]).any(named);
                    if !written || found.iter().flatten().any(|f| f != symbol) {
                        let name =
                            TextSize::of(scope::words(&verilog.text[*used]).next().unwrap_or(""));
                        out.push(other(TextRange::at(*start, name + TextSize::from(1)), true));
                    }
                }
            }
            out[start..].sort_by_key(|o| (o.range.start(), o.made));
        }
        out
    }

    /// Every place of the Verilog files (of `within` alone, when given)
    /// that names the macro `name`.
    fn macro_occurrences(&self, name: &str, within: Option<usize>) -> Vec<Occurrence> {
        let verilog = &self.world.project.verilog;
        let files = match within {
            Some(file) => file..file + 1,
            None => 0..verilog.len(),
        };
        let mut out = Vec::new();
        for file in files {
            let found = macro_names(&verilog[file].text, name).into_iter();
            out.extend(found.map(|(range, declaration)| Occurrence {
                file,
                range,
                declaration,
                access: None,
                made: false,
            }));
        }
        out
    }

    /// The `` `define ``s of the macro `name` in the headers that `file`
    /// includes and that are not files of the project: the path of each,
    /// the range of the name and the directive.
    fn outside_defines(&self, file: usize, name: &str) -> Vec<(PathBuf, TextRange, String)> {
        let world = self.world;
        let mut out = Vec::new();
        let mut seen = Vec::new();
        for include in world.project.verilog[file].parse.includes() {
            let Some(path) = self.include_path(file, include) else {
                continue;
            };
            if world.project.verilog_index(&path).is_some() || seen.contains(&path) {
                continue;
            }
            let open = world.overlays.get(&path).cloned();
            let read = || Some(vfl_project::decode(std::fs::read(&path).ok()?).0);
            let Some(text) = open.or_else(read) else {
                continue;
            };
            let defines = macro_names(&text, name).into_iter().filter(|d| d.1);
            out.extend(defines.map(|(range, _)| {
                let define = snippet(&text, define_range(&text, range));
                (path.clone(), range, define)
            }));
            seen.push(path);
        }
        out
    }

    /// The `` `define ``s of the macro `name` named in `from`: those of
    /// `from` first, then those of the other files of the project and of
    /// the headers outside it that `from` includes.
    fn defines(&self, name: &str, from: usize) -> Vec<(PathBuf, TextRange, String)> {
        let verilog = &self.world.project.verilog;
        let mut found = self.macro_occurrences(name, None);
        found.retain(|o| o.declaration);
        found.sort_by_key(|o| o.file != from);
        let found = found.into_iter().map(|o| {
            let source = &verilog[o.file];
            let define = snippet(&source.text, define_range(&source.text, o.range));
            (source.path.clone(), o.range, define)
        });
        found.chain(self.outside_defines(from, name)).collect()
    }

    /// The edits renaming the macro `name`, named in `from`, to
    /// `new_name`, or why it may not be renamed: every file that names
    /// it must be one of the project.
    fn rename_macro(
        &self,
        name: &str,
        from: usize,
        new_name: &str,
    ) -> Result<Vec<Occurrence>, String> {
        let simple = new_name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && new_name.chars().all(is_word);
        if !simple {
            return Err(format!("`{new_name}` is not a name a macro can have"));
        } else if DIRECTIVES.contains(&new_name) {
            return Err(format!("`{new_name}` is a compiler directive"));
        }
        let shown = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        if let Some((path, ..)) = self.outside_defines(from, name).first() {
            return Err(format!(
                "`{}` defines `{name}` and is not a file of the project",
                shown(path)
            ));
        }
        let found = self.macro_occurrences(name, None);
        if !found.iter().any(|o| o.declaration) {
            return Err(format!("no file of the project defines `{name}`"));
        }
        let taken = !self.macro_occurrences(new_name, None).is_empty()
            || !self.outside_defines(from, new_name).is_empty();
        if taken {
            return Err(format!(
                "cannot rename to `{new_name}`: a macro of that name is already there"
            ));
        }
        Ok(found)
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
            _ => None,
        }
    }

    /// The name at `offset` of `file` and what it stands for.
    pub(crate) fn hit(&self, file: usize, offset: TextSize) -> Option<(TextRange, Symbol)> {
        let source = self.file(file);
        let found = self.hit_in(file, &source.root, offset, None);
        found.or_else(|| {
            // In code an `` `ifdef `` leaves out.
            let fragments = self.fragments(file, &source).iter();
            let mut within = fragments.filter(|f| {
                let end = f.start + f.root.text_range().len();
                f.start <= offset && offset <= end
            });
            within.find_map(|f| {
                let (range, symbol) =
                    self.hit_in(file, &f.root, offset - f.start, Some(&f.anchor))?;
                Some((range + f.start, symbol))
            })
        })
    }

    /// The name at `offset` of the tree `root` of `file`, the file's own
    /// or one of code it leaves out, and what it stands for.
    fn hit_in(
        &self,
        file: usize,
        root: &SyntaxNode,
        offset: TextSize,
        anchor: Option<&SyntaxNode>,
    ) -> Option<(TextRange, Symbol)> {
        let tokens = root.token_at_offset(offset);
        let named = |t: &SyntaxToken| {
            scope::is_ident(t.kind()) || matches!(t.kind(), K::MACRO_CALL | K::MACRO_REF)
        };
        let token = tokens.max_by_key(named)?;
        let start = token.text_range().start();
        let name = |name: &str| Symbol::Macro {
            name: name.to_owned(),
            from: file,
        };
        match token.kind() {
            K::DIRECTIVE => self.include(file, &token).or_else(|| {
                // The macro a directive defines, tests or uses.
                let text = token.text();
                let at = usize::from(offset - start);
                let before = text[..at].char_indices().rev().find(|(_, c)| !is_word(*c));
                let from = before.map_or(0, |(i, c)| i + c.len_utf8());
                let len = text[from..]
                    .find(|c| !is_word(c))
                    .unwrap_or(text.len() - from);
                let word = &text[from..from + len];
                let range = TextRange::at(TextSize::from(from as u32), TextSize::of(word));
                let named =
                    !word.is_empty() && macro_names(text, word).iter().any(|n| n.0 == range);
                named.then(|| (range + start, name(word)))
            }),
            K::MACRO_CALL | K::MACRO_REF => {
                let range = TextRange::new(start + TextSize::from(1), token.text_range().end());
                Some((range, name(&token.text()[1..])))
            }
            _ => Some((name_range(&token), self.resolve_at(file, &token, anchor)?)),
        }
    }

    /// The file that `name`, written after an `` `include `` of `file`,
    /// names: in the directory of the file, in its include directories,
    /// or else the file of the project whose path ends with the name.
    fn include_path(&self, file: usize, name: &str) -> Option<PathBuf> {
        let world = self.world;
        let source = &world.project.verilog[file];
        let config = world.config_of(&source.path);
        let (dirs, _) = vfl_project::verilog_settings(config, &world.root.dir, &source.path);
        let near = source.path.parent().map(Path::to_owned);
        let mut searched = near.into_iter().chain(dirs).map(|d| d.join(name));
        let wanted = Path::new(name.trim_start_matches(['.', '/']));
        searched
            .find(|p| world.overlays.contains_key(p) || p.is_file())
            .or_else(|| {
                let mut paths = world.project.verilog.iter().map(|f| &f.path);
                paths.find(|p| p.ends_with(wanted)).cloned()
            })
    }

    /// The file an `` `include `` directive names.
    fn include(&self, file: usize, directive: &SyntaxToken) -> Option<(TextRange, Symbol)> {
        let text = directive.text();
        let rest = text.strip_prefix("`include")?;
        let open = text.len() - rest.len() + rest.find(['"', '<'])? + 1;
        let len = text[open..].find(['"', '>'])?;
        let found = self.include_path(file, &text[open..open + len])?;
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
            Symbol::Macro { name, from } => {
                let defines = self.defines(name, *from).into_iter();
                defines.map(|(path, range, _)| (path, range)).collect()
            }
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
            _ => Vec::new(),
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
            Symbol::Macro { name, from } => {
                let (_, _, define) = self.defines(name, *from).into_iter().next()?;
                Some(format!("macro `{name}`\n\n```systemverilog\n{define}\n```"))
            }
            &Symbol::Decl(file, range) => {
                let found = self.declared_at(file, range, |unit, decl| {
                    self.describe_decl(file, unit, decl)
                });
                let Some(found) = found else {
                    // A member of a `struct`.
                    let (member, declarator) = field_at(&self.file(file).root, range)?;
                    let name = self.name(file, range);
                    let about = summary::describe(&member, &member);
                    let about = if about.is_empty() {
                        about
                    } else {
                        format!("\n\n{about}")
                    };
                    let code = one(&member, &declarator);
                    return Some(format!(
                        "member `{name}`{about}\n\n```systemverilog\n{code}\n```"
                    ));
                };
                let mut text = found?;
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
        if let Some(made) = found.iter().find(|o| o.made) {
            return Err(format!(
                "`{}` names `{name}` from a macro, which renaming does not change",
                shown(made.file)
            ));
        }
        let taken = || format!("cannot rename to `{new_name}`: `{new_name}` is already declared");
        let source = self.file(file);
        if let Some((member, _)) = field_at(&source.root, range) {
            let fields = member.parent().ok_or("nothing to rename here")?;
            if field_names(&fields).any(|t| scope::ident(&t) == new_name) {
                return Err(format!("{} there", taken()));
            }
            // A member selected from what has no type that is known
            // here may be this one.
            let unknown = self.candidates(symbol).into_iter().find(|&f| {
                let mut unknown = false;
                let root = self.file(f).root.clone();
                for_each_token(&root, |kind, at, text| {
                    if unknown || !scope::is_ident(kind) || ident_text(text) != name {
                        return;
                    }
                    let token = token_at(&root, at.start());
                    let parent = token.as_ref().and_then(|t| t.parent());
                    let selects = parent.is_some_and(|p| p.kind() == K::FIELD_EXPR || is_key(&p));
                    unknown = selects && token.is_some_and(|t| self.resolve(f, &t).is_none());
                });
                unknown
            });
            return match unknown {
                Some(f) => Err(format!(
                    "`{}` selects `{name}` from something whose type is not known here",
                    shown(f)
                )),
                None => Ok(()),
            };
        }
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
        // Or declared at its level by code an `` `ifdef `` leaves out.
        let region = self.declared_at(file, range, |_, decl| decl.map(|d| d.1.region.clone()));
        let region = region.flatten();
        let declares = |f: &Fragment| {
            let level = f.anchor.ancestors().find(|n| scope::is_region(n.kind()));
            let own = f.scopes().first().map(|(_, scope)| scope.named(new_name));
            level == region && own.is_some_and(|mut own| own.any(|d| d.region == f.root))
        };
        if region.is_some() && self.fragments(file, &source).iter().any(declares) {
            return Err(format!("{} there", taken()));
        }
        for occurrence in found.iter().filter(|o| !o.declaration) {
            let source = self.file(occurrence.file);
            let Some((token, anchor)) =
                self.token_at(occurrence.file, &source, occurrence.range.start())
            else {
                continue;
            };
            let Some(parent) = token.parent() else {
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
            let at = anchor.as_ref().unwrap_or(&parent);
            let found = || {
                let own = self.left_out_decl(occurrence.file, &token, new_name);
                own.is_some() || self.lookup(occurrence.file, new_name, at).is_some()
            };
            if plain && !is_unit && found() {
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
        // A signal an instance of its module connects by its name alone,
        // in the code compiled or in what an `` `ifdef `` leaves out.
        let inside = |f: &&Fragment| {
            let unit = home.as_ref().map(|unit| unit.text_range());
            unit.is_some_and(|unit| unit.contains_range(f.anchor.text_range()))
        };
        let left_out = self.fragments(file, &source).iter().filter(inside);
        let trees = home.iter().chain(left_out.map(|f| &f.root));
        for instance in trees.flat_map(|tree| tree.descendants()) {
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
                    unit.is_some_and(|(f, unit)| self.member_in(f, &unit, &name, 0).is_some())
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

    /// The identifier at `offset` of `file`: in its tree, or in the tree
    /// of code it leaves out, then with the node its names are looked up
    /// from.
    fn token_at(
        &self,
        file: usize,
        source: &File,
        offset: TextSize,
    ) -> Option<(SyntaxToken, Option<SyntaxNode>)> {
        let token = source.root.token_at_offset(offset).right_biased()?;
        if token.kind() != K::INACTIVE {
            return Some((token, None));
        }
        self.fragments(file, source).iter().find_map(|f| {
            let end = f.start + f.root.text_range().len();
            let at = offset.checked_sub(f.start).filter(|_| offset < end)?;
            let token = f.root.token_at_offset(at).right_biased()?;
            scope::is_ident(token.kind()).then(|| (token, Some(f.anchor.clone())))
        })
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
            (Goto::Implementation, _) => Vec::new(),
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
        Symbol::Macro { name, from } => {
            let verilog = &world.project.verilog;
            let found = nav.rename_macro(name, *from, new_name)?.into_iter();
            return Ok(found
                .map(|o| (verilog[o.file].path.clone(), o.range, new_name.to_owned()))
                .collect());
        }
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
    // What a Verilog file declares is looked for in the Verilog files with
    // `mode = "full"` only.
    let read = |symbol: &Symbol| match symbol {
        Symbol::Decl(file, _) => world.verilog_features(&verilog[*file].path),
        _ => true,
    };
    for symbol in ids.iter().filter_map(|id| nav.symbol_of(*id).filter(read)) {
        let found = nav.occurrences(&symbol, None).into_iter();
        out.extend(
            found
                .filter(|o| declarations || !o.declaration)
                .map(|o| (verilog[o.file].path.clone(), o.range)),
        );
    }
    out
}

/// The places that name the VHDL entities, ports and generics among
/// `ids` in the code that the `` `ifdef ``s of the Verilog files leave
/// out: the instances there and what they connect.
pub(crate) fn left_out(world: &World, ids: &[DeclId]) -> Vec<(FileId, TextRange)> {
    let verilog = &world.project.verilog;
    if !verilog.iter().any(|f| f.text.contains("`if")) {
        return Vec::new();
    }
    let nav = Nav::new(world);
    let vhdl = |symbol: &Symbol| matches!(symbol, Symbol::Vhdl(_));
    let mut out = Vec::new();
    for symbol in ids.iter().filter_map(|id| nav.symbol_of(*id).filter(vhdl)) {
        for found in nav.occurrences(&symbol, None) {
            let root = &nav.file(found.file).root;
            let token = token_at(root, found.range.start());
            let file = world.analysis.file_id(&verilog[found.file].path);
            if let (Some(file), Some(K::INACTIVE)) = (file, token.map(|t| t.kind())) {
                out.push((file, found.range));
            }
        }
    }
    out
}

/// Why the declaration `id` of the analysis is not renamed, when a
/// Verilog file declares it and the Verilog files are read for their
/// modules only (without `[verilog]` `mode = "full"`): nothing changes
/// them then.
pub(crate) fn unread(world: &World, id: DeclId) -> Option<String> {
    let decl = world.analysis.decl(id)?;
    let path = &world.analysis.files()[decl.file as usize].path;
    if world.is_vhdl(decl.file) || world.verilog_features(path) {
        return None;
    }
    let name = &decl.spelling;
    Some(format!(
        "`{name}` is declared in a Verilog file, which renaming does not change"
    ))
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
        if let Some(refused) = unread(world, *id) {
            return Err(refused);
        }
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
