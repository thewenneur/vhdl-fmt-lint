//! Names selected in something: an item of a package (`p::x`), a field of
//! a structure (`req.data`), a signal of an interface (`bus.valid`), a
//! declaration of a named block (`g_stage[0].q`), and the arguments of a
//! function or task.
//!
//! A selected name is reported only when what it is selected in is known
//! in full: a type a macro or a file that is not there may declare, a
//! type parameter or a class is taken to have any member.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use rustc_hash::FxHashMap;

use vfl_sema::codes;
use vfl_syntax::green_walk::ChildTokens;
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode};

use super::names::Visible;
use super::scope::{self, Decl, Kind, Scope, has_token, ident, is_ident, tokens};
use super::{Project, Unit};
use crate::Finding;

/// A data type, as far as its members go.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Ty {
    /// Its dimensions, packed and unpacked: each index takes one away.
    dims: u32,
    kind: TyKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TyKind {
    /// A structure or union: its fields, sorted by name. Shared, as the
    /// type is copied at each use of a value of it.
    Struct(Arc<[(String, Ty)]>),
    /// A type known by name, with its package when one is written; or an
    /// interface.
    Named(Option<String>, String),
    /// `bus_if.slave`: an interface seen through a modport.
    Modport(String, String),
    /// A type whose members are not modeled, or not known.
    Unknown,
}

impl Ty {
    const UNKNOWN: Ty = Ty {
        dims: 0,
        kind: TyKind::Unknown,
    };

    /// The type `data_type` writes, with `dims` dimensions after the name
    /// it declares.
    fn of(data_type: &SyntaxNode, dims: u32) -> Ty {
        let dims = dims + dimensions(data_type);
        let kind = match data_type.children().find(|n| n.kind() != K::DIMENSION) {
            Some(n) if n.kind() == K::STRUCT_TYPE => fields(&n),
            Some(n) if n.kind() == K::NAME_REF => {
                let parts: Vec<_> = tokens(&n).collect();
                let kinds: Vec<K> = parts.iter().map(|t| t.kind()).collect();
                let name = |i: usize| ident(&parts[i]);
                match kinds.as_slice() {
                    [a] if is_ident(*a) => TyKind::Named(None, name(0)),
                    [a, K::COLON2, b] if is_ident(*a) && is_ident(*b) => {
                        TyKind::Named(Some(name(0)), name(2))
                    }
                    [a, K::DOT, b] if is_ident(*a) && is_ident(*b) => {
                        TyKind::Modport(name(0), name(2))
                    }
                    _ => TyKind::Unknown,
                }
            }
            _ => TyKind::Unknown,
        };
        Ty { dims, kind }
    }

    /// The type of a declared signal, parameter or type.
    fn of_decl(decl: &Decl) -> Option<Ty> {
        let dims = dimensions(&decl.node);
        if decl.kind == Kind::Instance {
            // An instance of an interface is used like a signal of its type.
            let module = decl.node.parent()?.first_child()?;
            let name = scope::ref_name(&module).filter(|_| scope::is_simple_ref(&module))?;
            let kind = TyKind::Named(None, ident(&name));
            return Some(Ty { dims, kind });
        }
        let typed = matches!(
            decl.kind,
            Kind::Port(_) | Kind::Net | Kind::Var | Kind::Param | Kind::LocalParam | Kind::Type
        );
        if !typed {
            return None;
        }
        Some(Ty::of(decl.data_type.as_ref()?, dims))
    }

    /// The packages its names are looked up in.
    fn packages(&self, out: &mut Vec<String>) {
        match &self.kind {
            TyKind::Struct(fields) => fields.iter().for_each(|(_, t)| t.packages(out)),
            TyKind::Named(Some(package), _) => out.push(package.clone()),
            TyKind::Named(None, name) | TyKind::Modport(name, _) => out.push(name.clone()),
            TyKind::Unknown => {}
        }
    }
}

fn dimensions(node: &SyntaxNode) -> u32 {
    node.children().filter(|n| n.kind() == K::DIMENSION).count() as u32
}

/// The fields of a `STRUCT_TYPE`; unknown when a macro or an `` `ifdef ``
/// may add some.
fn fields(structure: &SyntaxNode) -> TyKind {
    let plain = structure.children_with_tokens().all(|e| match e {
        rowan::NodeOrToken::Node(n) => n.kind() == K::STRUCT_MEMBER,
        rowan::NodeOrToken::Token(t) => !matches!(t.kind(), K::DIRECTIVE | K::INACTIVE),
    });
    if !plain {
        return TyKind::Unknown;
    }
    let mut out = Vec::new();
    for member in structure.children() {
        let ty = member.children().find(|n| n.kind() == K::DATA_TYPE);
        for declarator in member.children().filter(|n| n.kind() == K::DECLARATOR) {
            let Some(name) = scope::name_token(&declarator) else {
                return TyKind::Unknown;
            };
            let dims = dimensions(&declarator);
            let ty = ty.as_ref().map_or(Ty::UNKNOWN, |t| Ty::of(t, dims));
            out.push((ident(&name), ty));
        }
    }
    // A field declared twice keeps its first type.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|b, a| a.0 == b.0);
    TyKind::Struct(out.into())
}

/// The type of `name` in `types`, which are sorted by name.
fn find<'t>(types: &'t [(String, Ty)], name: &str) -> Option<&'t Ty> {
    let index = types.binary_search_by(|(n, _)| n.as_str().cmp(name));
    index.ok().map(|i| &types[i].1)
}

/// How many arguments a function or task takes: the fewest and the most.
/// `None` when a macro may declare some.
fn arity(routine: &SyntaxNode) -> Option<(u32, u32)> {
    let open = |n: &SyntaxNode| {
        n.children_with_tokens().any(|e| {
            matches!(
                e.kind(),
                K::MACRO_ITEM | K::MACRO_EXPR | K::DIRECTIVE | K::INACTIVE
            )
        })
    };
    if open(routine) {
        return None;
    }
    let (mut least, mut most) = (0, 0);
    let mut count = |default: bool| {
        most += 1;
        least += u32::from(!default);
    };
    match routine.children().find(|n| n.kind() == K::PORT_LIST) {
        Some(list) => {
            if open(&list) {
                return None;
            }
            for port in list.children().filter(|n| n.kind() == K::PORT) {
                count(has_token(&port, K::EQ));
            }
        }
        // `function f; input a; input b;`.
        None => {
            for declaration in routine.children().filter(|n| n.kind() == K::PORT_DECL) {
                for declarator in declaration.children().filter(|n| n.kind() == K::DECLARATOR) {
                    count(has_token(&declarator, K::EQ));
                }
            }
        }
    }
    Some((least, most))
}

/// What a package or an interface declares, for the names selected in it
/// from other units.
#[derive(Debug, Default, Hash)]
pub struct Members {
    pub name: String,
    pub interface: bool,
    /// Every name it declares, and every word of what it keeps as tokens
    /// (a class, an imported C function), sorted.
    names: Vec<String>,
    /// The types of its types, signals and parameters, sorted by name.
    types: Vec<(String, Ty)>,
    /// An interface's ports, nets and variables: what a modport lists.
    signals: Vec<String>,
    modports: Vec<(String, Vec<String>)>,
    /// Its functions and tasks, with the arguments each takes.
    routines: Vec<(String, u32, u32)>,
    imports: Vec<String>,
    /// Whether it has an `export` declaration.
    reexports: bool,
    /// Whether a macro may declare more.
    open: bool,
    /// The units its types name, and those it imports.
    pub mentions: Vec<String>,
    /// A hash of all the above.
    pub hash: u64,
}

impl Members {
    pub fn new(name: &str, unit: &SyntaxNode, scope: &Scope) -> Members {
        let mut out = Members {
            name: name.to_owned(),
            interface: unit.kind() == K::INTERFACE_DECL,
            names: scope.decls.iter().map(|d| d.name.clone()).collect(),
            imports: scope.imports.clone(),
            reexports: unit.children().any(|n| n.kind() == K::PACKAGE_EXPORT),
            open: scope.open,
            ..Members::default()
        };
        out.names.extend(scope.hidden.iter().cloned());
        out.mentions.extend(scope.imports.iter().cloned());
        for decl in scope.decls.iter().filter(|d| d.region == *unit) {
            if let Some(ty) = Ty::of_decl(decl) {
                ty.packages(&mut out.mentions);
                out.types.push((decl.name.clone(), ty));
            }
            if decl.is_signal() {
                out.signals.push(decl.name.clone());
            }
            if matches!(decl.kind, Kind::Function | Kind::Task)
                && let Some((least, most)) = arity(&decl.node)
            {
                out.routines.push((decl.name.clone(), least, most));
            }
            if decl.kind == Kind::Modport {
                let listed: Vec<String> = (decl.node.children())
                    .filter(|n| n.kind() == K::PORT)
                    .filter_map(|p| scope::name_token(&p))
                    .map(|t| ident(&t))
                    .collect();
                // `.name(expression)` names something new.
                out.names.extend(listed.iter().cloned());
                out.modports.push((decl.name.clone(), listed));
            }
        }
        // A name declared twice (`output q; reg q;`) keeps its first type.
        out.types.sort_by(|a, b| a.0.cmp(&b.0));
        out.types.dedup_by(|b, a| a.0 == b.0);
        for list in [&mut out.names, &mut out.signals, &mut out.mentions] {
            list.sort();
            list.dedup();
        }
        let mut hasher = DefaultHasher::new();
        out.hash(&mut hasher);
        out.hash = hasher.finish();
        out
    }

    pub fn declares(&self, name: &str) -> bool {
        self.names
            .binary_search_by(|n| n.as_str().cmp(name))
            .is_ok()
    }

    /// Whether it may give names it does not declare: those of a package
    /// it imports, or of a macro.
    pub fn exports(&self) -> bool {
        self.open || !self.imports.is_empty()
    }

    /// The packages whose names it gives as its own: those it imports,
    /// when it has an `export` declaration.
    pub fn reexported(&self) -> &[String] {
        if self.reexports { &self.imports } else { &[] }
    }

    fn ty(&self, name: &str) -> Option<&Ty> {
        find(&self.types, name)
    }

    /// The names of its functions and tasks.
    pub fn routines(&self) -> impl Iterator<Item = &str> {
        self.routines.iter().map(|(name, ..)| name.as_str())
    }

    fn routine(&self, name: &str) -> Option<(u32, u32)> {
        let found = self.routines.iter().find(|(n, ..)| n == name)?;
        Some((found.1, found.2))
    }
}

/// Where the names of a type are looked up: in the unit being checked, or
/// in the package or interface that declares the type.
#[derive(Clone, Copy)]
enum Home<'a> {
    Local,
    Unit(&'a Members),
}

/// What a name can be selected in.
enum Shape<'a> {
    Struct(Arc<[(String, Ty)]>, Home<'a>),
    Interface(&'a Members, Option<String>),
}

/// What an expression is, when names can be selected in it.
enum Base<'a> {
    Value(Ty, Home<'a>),
    /// Named blocks: the alternatives of a generate, or a `begin : name`.
    Blocks(Vec<SyntaxNode>),
}

struct Resolver<'a> {
    unit: &'a Unit<'a>,
    visible: &'a Visible,
    project: &'a Project<'a>,
    /// The types of the declarations asked for, by where each name is: a
    /// structure is read from the tree once, not at each use.
    types: RefCell<FxHashMap<rowan::TextSize, Option<Ty>>>,
}

impl<'a> Resolver<'a> {
    /// Whether a name the unit does not declare may come from where the
    /// rules cannot see: text kept as tokens, or an included file.
    fn hidden(&self, name: &str) -> bool {
        let included = |file: &String| {
            (self.project.include(file))
                .is_none_or(|e| e.names.binary_search_by(|n| n.as_str().cmp(name)).is_ok())
        };
        self.unit.scope.hidden.contains(name)
            || self.visible.scope.hidden.contains(name)
            || self.project.globals.contains(name)
            || self.unit.ctx.includes.iter().any(included)
    }

    /// The packages the unit imports.
    fn imports(&self) -> impl Iterator<Item = &'a String> {
        (self.visible.scope.imports.iter()).chain(&self.unit.scope.imports)
    }

    /// The type of a declaration of the unit or of its file.
    fn ty(&self, decl: &Decl) -> Option<Ty> {
        let mut types = self.types.borrow_mut();
        let ty = types.entry(decl.range.start());
        ty.or_insert_with(|| Ty::of_decl(decl)).clone()
    }

    /// The type the declarations `decls` of one name give it.
    fn declared(&self, decls: &[&Decl]) -> Option<(Ty, Home<'a>)> {
        if let Some(ty) = decls.iter().find_map(|d| self.ty(d)) {
            return Some((ty, Home::Local));
        }
        // `import p::name;`
        let import = decls.iter().find(|d| d.kind == Kind::Import)?;
        let package = tokens(&import.node).find(|t| is_ident(t.kind()))?;
        let package = self.project.members(&ident(&package))?;
        self.named(&import.name, Home::Unit(package), &import.node)
    }

    /// The type a name used at `at` has: a type's definition, a signal's
    /// type.
    fn local(&self, name: &str, at: &SyntaxNode) -> Option<(Ty, Home<'a>)> {
        let own = self.unit.scope.visible(name, at);
        let decls = if own.is_empty() {
            self.visible.scope.named(name).collect()
        } else {
            own
        };
        if !decls.is_empty() {
            return self.declared(&decls);
        }
        if self.unit.scope.hidden.contains(name) || self.visible.scope.hidden.contains(name) {
            return None;
        }
        // A file the unit includes declares it outside units.
        for file in self.unit.ctx.includes {
            if let Some(exports) = self.project.include(file)
                && exports.file.declares(name)
            {
                return self.named(name, Home::Unit(&exports.file), at);
            }
        }
        if self.hidden(name) {
            return None;
        }
        self.imported(name, self.imports())
    }

    /// The type of `name` in the first of `packages` that declares it.
    fn imported(
        &self,
        name: &str,
        packages: impl Iterator<Item = &'a String>,
    ) -> Option<(Ty, Home<'a>)> {
        for package in packages {
            // A package the project lacks may declare it.
            let members = self.project.members(package)?;
            if members.declares(name) || members.open {
                return Some((members.ty(name)?.clone(), Home::Unit(members)));
            }
        }
        // An interface is used as the type of its instances.
        let interface = self.project.members(name).filter(|m| m.interface)?;
        Some((Ty::of_unit(interface), Home::Unit(interface)))
    }

    fn named(&self, name: &str, home: Home<'a>, at: &SyntaxNode) -> Option<(Ty, Home<'a>)> {
        match home {
            Home::Local => self.local(name, at),
            Home::Unit(members) if members.declares(name) || members.open => {
                Some((members.ty(name)?.clone(), home))
            }
            Home::Unit(members) => self.imported(name, members.imports.iter()),
        }
    }

    /// What names are selected in for a value of type `ty`.
    fn shape(&self, mut ty: Ty, mut home: Home<'a>, at: &SyntaxNode) -> Option<Shape<'a>> {
        for _ in 0..8 {
            let (inner, at_home) = match ty.kind {
                TyKind::Struct(fields) => {
                    return (ty.dims == 0).then_some(Shape::Struct(fields, home));
                }
                TyKind::Modport(interface, modport) => {
                    let members = self.project.members(&interface).filter(|m| m.interface)?;
                    return (ty.dims == 0).then_some(Shape::Interface(members, Some(modport)));
                }
                TyKind::Named(Some(package), name) => {
                    let members = self.project.members(&package).filter(|m| !m.interface)?;
                    (members.ty(&name)?.clone(), Home::Unit(members))
                }
                TyKind::Named(None, name) => {
                    if let Home::Unit(members) = home
                        && members.interface
                        && members.name == name
                        && !members.declares(&name)
                    {
                        return (ty.dims == 0).then_some(Shape::Interface(members, None));
                    }
                    self.named(&name, home, at)?
                }
                TyKind::Unknown => return None,
            };
            ty = Ty {
                dims: ty.dims + inner.dims,
                kind: inner.kind,
            };
            home = at_home;
        }
        None
    }

    /// What the declarations `decls` of one name make of a use of it.
    fn of_decls(&self, decls: &[&Decl]) -> Option<Base<'a>> {
        let blocks: Vec<SyntaxNode> = decls
            .iter()
            .filter(|d| d.kind == Kind::Label)
            .filter_map(|d| d.node.parent())
            .collect();
        if !blocks.is_empty() {
            return Some(Base::Blocks(blocks));
        }
        let (ty, home) = self.declared(decls)?;
        Some(Base::Value(ty, home))
    }

    fn base(&self, expr: &SyntaxNode) -> Option<Base<'a>> {
        match expr.kind() {
            K::PAREN_EXPR => self.base(&expr.first_child()?),
            K::NAME_REF => {
                let parts: Vec<_> = tokens(expr).collect();
                match parts.as_slice() {
                    [name] if is_ident(name.kind()) => {
                        let name = ident(name);
                        let own = self.unit.scope.visible(&name, expr);
                        if !own.is_empty() {
                            return self.of_decls(&own);
                        }
                        // A block is named from outside it.
                        let labels: Vec<&Decl> = (self.unit.scope.named(&name))
                            .filter(|d| d.kind == Kind::Label)
                            .collect();
                        if !labels.is_empty() {
                            return self.of_decls(&labels);
                        }
                        let (ty, home) = self.local(&name, expr)?;
                        Some(Base::Value(ty, home))
                    }
                    [package, colons, name]
                        if is_ident(package.kind())
                            && colons.kind() == K::COLON2
                            && is_ident(name.kind()) =>
                    {
                        let package = ident(package);
                        if self.unit.scope.by_name.contains_key(&package) {
                            return None;
                        }
                        let members = self.project.members(&package).filter(|m| !m.interface)?;
                        Some(Base::Value(
                            members.ty(&ident(name))?.clone(),
                            Home::Unit(members),
                        ))
                    }
                    _ => None,
                }
            }
            K::INDEX_EXPR => {
                // One element: a slice `[3:0]` or `[i +: 4]` keeps the dimension.
                let one = tokens(expr).all(|t| matches!(t.kind(), K::LBRACKET | K::RBRACKET));
                match self.base(&expr.first_child()?)? {
                    Base::Value(ty, home) if one && ty.dims > 0 => {
                        let dims = ty.dims - 1;
                        Some(Base::Value(Ty { dims, ..ty }, home))
                    }
                    Base::Blocks(blocks) => Some(Base::Blocks(blocks)),
                    Base::Value(..) => None,
                }
            }
            K::FIELD_EXPR => {
                let name = ident(&expr.last_child_token(is_ident)?);
                match self.base(&expr.first_child()?)? {
                    Base::Value(ty, home) => match self.shape(ty, home, expr)? {
                        Shape::Struct(fields, home) => {
                            Some(Base::Value(find(&fields, &name)?.clone(), home))
                        }
                        Shape::Interface(members, _) => {
                            Some(Base::Value(members.ty(&name)?.clone(), Home::Unit(members)))
                        }
                    },
                    Base::Blocks(blocks) => self.of_decls(&self.in_blocks(&blocks, &name)),
                }
            }
            _ => None,
        }
    }

    /// The declarations of `name` directly in one of `blocks`.
    fn in_blocks(&self, blocks: &[SyntaxNode], name: &str) -> Vec<&'a Decl> {
        (self.unit.scope.named(name))
            .filter(|d| {
                // A label is declared in its own block.
                let container = match d.kind {
                    Kind::Label => d.node.parent().as_ref().and_then(scope::region_of),
                    _ => Some(d.region.clone()),
                };
                container.is_some_and(|c| blocks.contains(&c))
            })
            .collect()
    }

    /// What is wrong with the name a `FIELD_EXPR` selects, if anything.
    fn field(&self, expr: &SyntaxNode) -> Option<String> {
        let selected = expr.last_child_token(is_ident)?;
        let name = ident(&selected);
        let base = expr.first_child()?;
        let written = || base.text().to_string().trim().to_owned();
        match self.base(&base)? {
            Base::Value(ty, home) => match self.shape(ty, home, expr)? {
                Shape::Struct(fields, _) => (find(&fields, &name).is_none())
                    .then(|| format!("`{}` has no field `{name}`", written())),
                Shape::Interface(members, modport) => {
                    if members.open {
                        return None;
                    }
                    let interface = &members.name;
                    if !members.declares(&name) {
                        return Some(format!("interface `{interface}` declares no `{name}`"));
                    }
                    let modport = modport?;
                    let (_, listed) = members.modports.iter().find(|(n, _)| *n == modport)?;
                    let signal = members.signals.binary_search(&name).is_ok();
                    (signal && !listed.contains(&name)).then(|| {
                        format!("modport `{modport}` of `{interface}` does not list `{name}`")
                    })
                }
            },
            Base::Blocks(blocks) => {
                let declared = self.unit.scope.hidden.contains(&name) || self.unit.scope.open || {
                    !self.in_blocks(&blocks, &name).is_empty()
                };
                (!declared).then(|| format!("block `{}` declares no `{name}`", written()))
            }
        }
    }

    /// The arguments the function or task `callee` names takes.
    fn routine(&self, callee: &SyntaxNode) -> Option<(u32, u32)> {
        let parts: Vec<_> = tokens(callee).collect();
        let routines = |scope: &'a Scope, name: &str| -> Option<Option<(u32, u32)>> {
            let mut decls = scope.named(name);
            let first = decls.next()?;
            // `import p::f;`
            if first.kind == Kind::Import && decls.next().is_none() {
                let package = tokens(&first.node).find(|t| is_ident(t.kind()))?;
                let members = self.project.members(&ident(&package))?;
                return Some(members.routine(name));
            }
            let routine = matches!(first.kind, Kind::Function | Kind::Task);
            Some(
                (routine && decls.next().is_none())
                    .then(|| arity(&first.node))
                    .flatten(),
            )
        };
        match parts.as_slice() {
            [name] if is_ident(name.kind()) => {
                let name = ident(name);
                if let Some(found) = routines(&self.unit.scope, &name) {
                    return found;
                }
                if let Some(found) = routines(&self.visible.scope, &name) {
                    return found;
                }
                if self.hidden(&name) {
                    return None;
                }
                for package in self.imports() {
                    let members = self.project.members(package)?;
                    if members.declares(&name) || members.open {
                        return members.routine(&name);
                    }
                }
                None
            }
            [package, colons, name]
                if is_ident(package.kind())
                    && colons.kind() == K::COLON2
                    && is_ident(name.kind()) =>
            {
                let package = ident(package);
                if self.unit.scope.by_name.contains_key(&package) {
                    return None;
                }
                self.project.members(&package)?.routine(&ident(name))
            }
            _ => None,
        }
    }
}

impl Ty {
    /// An interface, as the type of its instances.
    fn of_unit(interface: &Members) -> Ty {
        Ty {
            dims: 0,
            kind: TyKind::Named(None, interface.name.clone()),
        }
    }
}

/// Whether `package::item` may name something: the package declares it,
/// or a package it imports does, which it may export, and so on
/// (`export *::*;`). A package the project lacks may declare anything.
fn gives<'p>(project: &'p Project, package: &'p str, item: &str, seen: &mut Vec<&'p str>) -> bool {
    if seen.contains(&package) {
        return false;
    }
    seen.push(package);
    let Some(members) = project.members(package) else {
        return true;
    };
    let imports = &members.imports;
    members.open || members.declares(item) || imports.iter().any(|p| gives(project, p, item, seen))
}

/// The name selected in a package: `p::x`, when that is all of the name.
fn package_item(node: &SyntaxNode) -> Option<(String, vfl_verilog_syntax::SyntaxToken)> {
    let parts: Vec<_> = tokens(node).collect();
    match parts.as_slice() {
        [package, colons, name]
            if is_ident(package.kind()) && colons.kind() == K::COLON2 && is_ident(name.kind()) =>
        {
            Some((ident(package), name.clone()))
        }
        _ => None,
    }
}

pub fn check(
    unit: &Unit,
    visible: &Visible,
    enabled: &impl Fn(&str) -> bool,
    out: &mut Vec<Finding>,
) {
    // A macro or a file that is not there may declare anything.
    if visible.open {
        return;
    }
    let names = enabled(codes::UNRESOLVED_NAME);
    let calls = enabled(codes::NO_MATCHING_OVERLOAD);
    if !names && !calls {
        return;
    }
    let resolver = Resolver {
        unit,
        visible,
        project: unit.ctx.project,
        types: RefCell::default(),
    };
    let project = unit.ctx.project;
    if names {
        let scoped = (unit.uses.iter())
            .filter(|u| u.node.kind() == K::NAME_REF)
            .filter_map(|u| package_item(&u.node));
        // `import p::x;`
        let imported = (unit.scope.decls.iter())
            .filter(|d| d.kind == Kind::Import)
            .filter_map(|d| {
                let mut idents = tokens(&d.node).filter(|t| is_ident(t.kind()));
                Some((ident(&idents.next()?), idents.next()?))
            });
        for (package, name) in scoped.chain(imported) {
            // A class, or a type parameter, of the unit.
            if unit.scope.by_name.contains_key(&package) || resolver.hidden(&package) {
                continue;
            }
            if project.members(&package).is_none_or(|m| m.interface) {
                continue;
            }
            let item = ident(&name);
            if !gives(project, &package, &item, &mut Vec::new()) {
                out.push(Finding::new(
                    codes::UNRESOLVED_NAME,
                    name.text_range(),
                    format!("package `{package}` declares no `{item}`"),
                ));
            }
        }
    }
    for node in &unit.sites {
        match node.kind() {
            K::FIELD_EXPR if names => {
                if let Some(message) = resolver.field(node)
                    && let Some(name) = node.last_child_token(is_ident)
                {
                    out.push(Finding::new(
                        codes::UNRESOLVED_NAME,
                        name.text_range(),
                        message,
                    ));
                }
            }
            K::CALL_EXPR if calls => {
                let (Some(callee), Some(list)) = (
                    node.first_child().filter(|n| n.kind() == K::NAME_REF),
                    node.children().find(|n| n.kind() == K::ARG_LIST),
                ) else {
                    continue;
                };
                if list.children().any(|n| scope::is_macro(n.kind())) {
                    continue;
                }
                let Some((least, most)) = resolver.routine(&callee) else {
                    continue;
                };
                let commas = tokens(&list).filter(|t| t.kind() == K::COMMA).count() as u32;
                let given = if commas == 0 && list.children().next().is_none() {
                    0
                } else {
                    commas + 1
                };
                if given < least || given > most {
                    let takes = if least == most {
                        format!("{most}")
                    } else {
                        format!("{least} to {most}")
                    };
                    out.push(Finding::new(
                        codes::NO_MATCHING_OVERLOAD,
                        super::trimmed_range(&callee),
                        format!(
                            "`{}` takes {takes} argument{}, but is given {given}",
                            callee.text().to_string().trim(),
                            if most == 1 { "" } else { "s" }
                        ),
                    ));
                }
            }
            _ => {}
        }
    }
}
