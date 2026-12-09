//! Verilog and SystemVerilog in the documentation. A module or an
//! interface is documented like an entity: its parameters as generics, its
//! ports, and its body as its one architecture, with its nets and
//! variables, `always` blocks, continuous assignments, instances and
//! state machines. A package is documented like a VHDL one.
//!
//! Everything is read off the tree of the file with its macros expanded,
//! when the documentation is built: nothing here runs while a file is
//! edited.

pub(crate) mod body;
mod fsm;
pub(crate) mod spec;

use std::collections::{HashMap, HashSet};

use vfl_config::{DocComments, DocConfig};
use vfl_project::VerilogFile;
use vfl_syntax::green_walk::descendants_where;
use vfl_syntax::{LineIndex, identifier_key};
use vfl_verilog_syntax::summary::{self, Bind, Direction, Module};
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, SyntaxToken};

use crate::model::{Entity, Instance, InstanceKind, Interface, Modport, Package, Use};
use crate::spec::{Reader, Role, Tags};

/// One Verilog file of the project, ready to be documented.
pub struct File<'a> {
    /// The tree of the file with its macros expanded.
    pub root: SyntaxNode,
    /// A line of the expanded text is the same line of the file.
    lines: LineIndex,
    /// Relative to the project root, with `/` separators.
    pub path: String,
    pub library: &'a str,
    modules: &'a [Module],
    pub binds: &'a [Bind],
    /// Spec comments are left to the specification.
    tags: Tags,
    /// `[doc] comments = "none"`.
    off: bool,
}

impl<'a> File<'a> {
    pub fn new(file: &'a VerilogFile, path: String, library: &'a str, config: &DocConfig) -> Self {
        let text = file.parse.expanded().map_or(&*file.text, |e| e.text());
        File {
            root: file.parse.expanded_syntax(),
            lines: LineIndex::new(text),
            path,
            library,
            modules: &file.modules,
            binds: &file.binds,
            tags: Tags::new(&config.spec),
            off: config.comments == DocComments::None,
        }
    }

    /// The 1-based line `node` starts on.
    pub(crate) fn line(&self, node: &SyntaxNode) -> u32 {
        self.line_at(node.text_range().start())
    }

    pub(crate) fn line_at(&self, offset: vfl_syntax::TextSize) -> u32 {
        self.lines.line(offset) + 1
    }

    /// A description without its spec comments.
    fn clean(&self, description: &str) -> String {
        if self.off {
            return String::new();
        }
        let mut reader = Reader::default();
        let kept: Vec<&str> = description
            .lines()
            .filter(|line| reader.next(line, false, true, &self.tags) == Role::Other)
            .collect();
        kept.join("\n").trim().to_owned()
    }

    /// The comment lines right before `node`, else the comment after
    /// `node` on its line.
    fn describe(&self, node: &SyntaxNode, before: &SyntaxNode) -> String {
        self.clean(&summary::describe(node, before))
    }
}

/// What the files of the project declare that the others use: found
/// before any of them is documented.
#[derive(Default)]
pub struct Known {
    /// Package name -> the libraries that have one.
    packages: HashMap<String, Vec<String>>,
    interfaces: HashSet<String>,
    /// The members of the enumerations that packages and files declare
    /// with a `typedef`, by type name.
    enums: HashMap<String, Vec<String>>,
}

impl Known {
    pub fn new(files: &[File]) -> Known {
        let mut known = Known::default();
        for file in files {
            for node in file.root.children() {
                match node.kind() {
                    K::PACKAGE_DECL => {
                        if let Some(name) = name_of(&node) {
                            let libraries = known.packages.entry(name).or_default();
                            libraries.push(file.library.to_owned());
                        }
                        for decl in node.children() {
                            known.typedef(&decl);
                        }
                    }
                    K::INTERFACE_DECL => known.interfaces.extend(name_of(&node)),
                    _ => known.typedef(&node),
                }
            }
        }
        known
    }

    fn typedef(&mut self, node: &SyntaxNode) {
        if node.kind() == K::TYPEDEF_DECL
            && let Some(members) = child(node, K::DATA_TYPE).and_then(|t| enum_members(&t))
            && let Some(name) = name_of(node)
        {
            self.enums.entry(name).or_insert(members);
        }
    }
}

/// The members of a type that is an enumeration: `enum {A, B}`.
fn enum_members(data_type: &SyntaxNode) -> Option<Vec<String>> {
    let enumeration = child(data_type, K::ENUM_TYPE)?;
    Some(
        enumeration
            .children()
            .filter(|n| n.kind() == K::ENUM_MEMBER)
            .filter_map(|m| name_of(&m))
            .collect(),
    )
}

pub(crate) fn child(node: &SyntaxNode, kind: K) -> Option<SyntaxNode> {
    node.children().find(|n| n.kind() == kind)
}

fn is_ident(kind: K) -> bool {
    matches!(kind, K::IDENT | K::ESC_IDENT)
}

/// The tokens of a node itself, without white space and comments.
pub(crate) fn tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
}

/// The name a declaration gives: that of its `NAME` child.
pub(crate) fn name_of(node: &SyntaxNode) -> Option<String> {
    tokens(&child(node, K::NAME)?)
        .find(|t| is_ident(t.kind()))
        .map(|t| t.text().to_owned())
}

/// The label of a block: `begin : name`.
pub(crate) fn block_label(block: &SyntaxNode) -> Option<String> {
    let label = block
        .children()
        .find(|n| matches!(n.kind(), K::END_LABEL | K::LABEL))?;
    tokens(&label)
        .find(|t| is_ident(t.kind()))
        .map(|t| t.text().to_owned())
}

/// The name of a `NAME_REF` that is one plain name: not `p::x`, `a.b`, a
/// system name or a macro.
pub(crate) fn simple_ref(node: &SyntaxNode) -> Option<String> {
    if node.kind() != K::NAME_REF {
        return None;
    }
    let mut tokens = tokens(node);
    let first = tokens.next().filter(|t| is_ident(t.kind()))?;
    tokens.next().is_none().then(|| first.text().to_owned())
}

/// The first name of a `NAME_REF`: `bus` of `bus.valid`.
pub(crate) fn first_name(node: &SyntaxNode) -> Option<String> {
    tokens(node)
        .next()
        .filter(|t| is_ident(t.kind()))
        .map(|t| t.text().to_owned())
}

/// Calls `f` with each item of a module body, those of its generate
/// constructs included.
pub(crate) fn items(node: &SyntaxNode, f: &mut dyn FnMut(&SyntaxNode)) {
    for item in node.children() {
        match item.kind() {
            K::GENERATE_REGION
            | K::GENERATE_FOR
            | K::GENERATE_IF
            | K::GENERATE_CASE
            | K::GENERATE_BLOCK
            | K::ELSE_CLAUSE
            | K::CASE_ITEM => items(&item, f),
            _ => f(&item),
        }
    }
}

fn instance(i: &summary::Instance) -> Instance {
    Instance {
        label: i.name.clone(),
        scope: i.scope.clone(),
        kind: InstanceKind::Module,
        library: None,
        unit: i.module.clone(),
        architecture: None,
        generic_map: i.parameters.clone(),
        // `.*` names no port.
        port_map: i
            .connections
            .iter()
            .filter(|(port, _)| port != "*")
            .cloned()
            .collect(),
        description: String::new(),
    }
}

/// Adds the instances that files bind to modules of other files to the
/// entities of those modules: `bind target checker u (...);`.
pub fn bind(entities: &mut [Entity], files: &[File]) {
    for bind in files.iter().flat_map(|f| f.binds) {
        let Some(entity) = (entities.iter_mut()).find(|e| e.verilog && e.name == bind.target)
        else {
            continue;
        };
        if let Some(body) = entity.architectures.first_mut() {
            body.instances.push(instance(&bind.instance));
        }
    }
}

/// The modules and interfaces of a file as entities, and its packages.
pub fn read(
    file: &File,
    known: &Known,
    config: &DocConfig,
    entities: &mut Vec<Entity>,
    packages: &mut Vec<Package>,
) {
    // What the file imports outside its units is imported in each.
    let mut imports = Vec::new();
    for node in file.root.children() {
        if node.kind() == K::PACKAGE_IMPORT {
            imported(&node, &mut imports);
        }
    }
    let mut modules = file.modules.iter();
    for node in file.root.children() {
        match node.kind() {
            // The modules of the summary are those with a name, in order.
            K::MODULE_DECL if name_of(&node).is_some() => {
                if let Some(module) = modules.next() {
                    entities.push(unit(file, &node, module, false, &imports, known, config));
                }
            }
            K::INTERFACE_DECL => {
                if let Some(module) = summary::interface(&node) {
                    entities.push(unit(file, &node, &module, true, &imports, known, config));
                }
            }
            K::PACKAGE_DECL => packages.extend(package(file, &node, &imports, known)),
            _ => {}
        }
    }
}

/// The packages the `import`s under `node` name.
fn imported(node: &SyntaxNode, out: &mut Vec<String>) {
    for item in descendants_where(node, |k| k == K::IMPORT_ITEM) {
        out.extend(first_name(&item));
    }
}

/// The packages a unit uses: those it imports, and those of the project
/// it names (`pkg::name`).
fn uses(node: &SyntaxNode, file: &File, imports: &[String], known: &Known) -> Vec<Use> {
    let mut names = imports.to_vec();
    imported(node, &mut names);
    for name in descendants_where(node, |k| k == K::NAME_REF) {
        // A class before `::` is not a package.
        if tokens(&name).any(|t| t.kind() == K::COLON2)
            && let Some(first) = first_name(&name)
            && known.packages.contains_key(&first)
        {
            names.push(first);
        }
    }
    let own = name_of(node);
    let mut uses: Vec<Use> = Vec::new();
    for name in names {
        if own.as_deref() == Some(name.as_str()) {
            continue;
        }
        // The package of the unit's library, else of another.
        let library = known
            .packages
            .get(&name)
            .and_then(|l| l.iter().find(|l| *l == file.library).or(l.first()))
            .map_or(file.library, String::as_str);
        let used = Use {
            library: identifier_key(library),
            unit: identifier_key(&name),
        };
        if !uses.contains(&used) {
            uses.push(used);
        }
    }
    uses
}

fn package(file: &File, node: &SyntaxNode, imports: &[String], known: &Known) -> Option<Package> {
    let mut declarations = body::Declarations::default();
    body::declarations(file, node, &|_| false, &mut declarations);
    Some(Package {
        page: String::new(),
        name: name_of(node)?,
        library: file.library.to_owned(),
        file: file.path.clone(),
        line: file.line(node),
        description: file.clean(&summary::leading_comment(node)),
        constants: declarations.constants,
        signals: declarations.signals,
        types: declarations.types,
        subprograms: declarations.subprograms,
        components: Vec::new(),
        aliases: Vec::new(),
        uses: uses(node, file, imports, known),
        verilog: true,
    })
}

/// A module or an interface.
fn unit(
    file: &File,
    node: &SyntaxNode,
    m: &Module,
    interface: bool,
    imports: &[String],
    known: &Known,
    config: &DocConfig,
) -> Entity {
    let line = file.line(node);
    let mut body = body::architecture(file, node, m, known, config);
    body.name = m.name.clone();
    body.file = file.path.clone();
    body.line = line;
    if config.instances {
        body.instances = m.instances.iter().map(instance).collect();
    }
    let modports = descendants_where(node, |k| k == K::MODPORT_ITEM)
        .into_iter()
        .filter_map(|item| {
            let ports: Vec<String> = item
                .children()
                .filter(|n| n.kind() == K::PORT)
                .map(|p| summary::collapsed(&p))
                .collect();
            Some(Modport {
                name: name_of(&item)?,
                ports: ports.join(", "),
                description: file.describe(&item, &item.parent()?),
            })
        })
        .collect();
    Entity {
        page: String::new(),
        name: m.name.clone(),
        library: file.library.to_owned(),
        file: file.path.clone(),
        line,
        description: file.clean(&m.description),
        generics: m
            .parameters
            .iter()
            .map(|p| Interface {
                name: p.name.clone(),
                mode: String::new(),
                ty: p.ty.clone(),
                default: p.default.clone(),
                description: file.clean(&p.description),
            })
            .collect(),
        ports: m
            .ports
            .iter()
            .map(|p| Interface {
                name: p.name.clone(),
                mode: match p.direction {
                    Some(Direction::Input) => "in",
                    Some(Direction::Output) => "out",
                    Some(Direction::Inout | Direction::Ref) => "inout",
                    // `bus_if.slave bus`, or `bus_if bus` when the project
                    // has the interface.
                    None if p.interface || known.interfaces.contains(type_name(&p.ty)) => {
                        "interface"
                    }
                    None => "inout",
                }
                .to_owned(),
                ty: p.ty.clone(),
                default: p.default.clone(),
                description: file.clean(&p.description),
            })
            .collect(),
        architectures: vec![body],
        uses: uses(node, file, imports, known),
        verilog: true,
        interface,
        modports,
    }
}

/// The name a type as written starts with: `bus_if` of `bus_if.slave`.
fn type_name(ty: &str) -> &str {
    let end = ty
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .unwrap_or(ty.len());
    &ty[..end]
}
