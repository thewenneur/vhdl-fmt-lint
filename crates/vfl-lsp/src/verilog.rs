//! Editor features of Verilog and SystemVerilog files, read from their
//! syntax trees: syntax errors, the outline, folding, colored names and,
//! in [`nav`], what each name stands for. The analysis knows these files
//! only for the modules VHDL instantiates, so none of this goes through
//! it.

pub(crate) mod modules;
pub(crate) mod nav;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lsp_types::{
    GotoDefinitionResponse, LinkedEditingRanges, Location, SymbolInformation, SymbolKind,
    TextDocumentPositionParams, Url,
};
use rustc_hash::FxHashMap;
use vfl_lint::verilog_scope as scope;
use vfl_project::VerilogFile;
use vfl_syntax::green_walk::ChildTokens;
use vfl_syntax::{LineIndex, TextRange, TextSize};
use vfl_verilog_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};

use crate::semantic::{Kind, Token, modifier};
use crate::world::{Doc, World};

use SyntaxKind::*;

/// The Verilog file at `path`, when the project has one there and
/// `[verilog]` `mode = "full"` gives it editor features.
pub(crate) fn file<'a>(world: &'a World, path: &Path) -> Option<&'a VerilogFile> {
    let file = world
        .project
        .verilog
        .get(world.project.verilog_index(path)?)?;
    world.verilog_features(path).then_some(file)
}

/// The text of a Verilog file with its line index, for converting the
/// positions of a request.
pub(crate) struct Lines<'a> {
    text: &'a str,
    index: LineIndex,
}

impl Lines<'_> {
    pub(crate) fn doc(&self) -> Doc<'_> {
        Doc {
            text: self.text,
            index: &self.index,
        }
    }
}

/// The Verilog document at `uri`, when it gets editor features: its path
/// and its text.
pub(crate) fn document<'a>(world: &'a World, uri: &Url) -> Option<(PathBuf, Lines<'a>)> {
    let path = uri.to_file_path().ok()?;
    let text = &file(world, &path)?.text;
    let index = LineIndex::new(text);
    Some((path, Lines { text, index }))
}

/// The positions of ranges of the files of a project: of its Verilog
/// files, whose lines are indexed once each, of its analyzed VHDL files,
/// or the start of another file.
struct Positions<'w> {
    world: &'w World,
    lines: FxHashMap<usize, LineIndex>,
}

impl<'w> Positions<'w> {
    fn new(world: &'w World) -> Positions<'w> {
        let lines = FxHashMap::default();
        Positions { world, lines }
    }

    fn range(&mut self, path: &Path, range: TextRange) -> Option<lsp_types::Range> {
        let world = self.world;
        if let Some(i) = world.project.verilog_index(path) {
            let text = &world.project.verilog[i].text;
            let index = self.lines.entry(i).or_insert_with(|| LineIndex::new(text));
            return Some(Doc { text, index }.range(range));
        }
        match world.file_id(path) {
            Some(file) => Some(world.doc(file).range(range)),
            None => range.is_empty().then(lsp_types::Range::default),
        }
    }
}

/// `sites` as locations.
pub(crate) fn locations(world: &World, sites: Vec<nav::Site>) -> Vec<Location> {
    let mut positions = Positions::new(world);
    sites
        .iter()
        .filter_map(|(path, range)| {
            Some(Location {
                range: positions.range(path, *range)?,
                uri: crate::handlers::uri(path)?,
            })
        })
        .collect()
}

/// A workspace edit making `edits`, by file.
pub(crate) fn workspace_edit(
    world: &World,
    edits: Vec<(PathBuf, TextRange, String)>,
) -> lsp_types::WorkspaceEdit {
    let mut positions = Positions::new(world);
    let mut changes: std::collections::HashMap<Url, Vec<lsp_types::TextEdit>> = Default::default();
    for (path, range, new_text) in edits {
        let range = positions.range(&path, range);
        if let (Some(range), Some(uri)) = (range, crate::handlers::uri(&path)) {
            let edit = lsp_types::TextEdit { range, new_text };
            changes.entry(uri).or_default().push(edit);
        }
    }
    lsp_types::WorkspaceEdit {
        changes: Some(changes),
        ..Default::default()
    }
}

/// A go-to request at a position of a Verilog document.
pub(crate) fn goto(
    world: &World,
    position: &TextDocumentPositionParams,
    goto: nav::Goto,
) -> Option<GotoDefinitionResponse> {
    let (path, lines) = document(world, &position.text_document.uri)?;
    let offset = lines.doc().offset(position.position);
    let found = locations(world, nav::goto(world, &path, offset, goto));
    (!found.is_empty()).then_some(GotoDefinitionResponse::Array(found))
}

/// A function, a task, a procedure or a unit of a Verilog file as an
/// item of the call hierarchy.
fn call_item(
    world: &World,
    positions: &mut Positions,
    caller: &nav::assist::Caller,
) -> Option<lsp_types::CallHierarchyItem> {
    let path = &world.project.verilog[caller.file].path;
    let uri = crate::handlers::uri(path)?;
    Some(lsp_types::CallHierarchyItem {
        name: caller.name.clone(),
        kind: caller.kind,
        tags: None,
        detail: Some(caller.detail.clone()),
        range: positions.range(path, caller.range)?,
        selection_range: positions.range(path, caller.name_range)?,
        data: crate::hierarchy::routine_anchor(&uri, caller.name_range.start()),
        uri,
    })
}

/// `textDocument/prepareCallHierarchy` in a Verilog document: the module
/// or the VHDL entity named there, for the instance tree, or else the
/// function or the task.
pub(crate) fn prepare_calls(
    world: &World,
    position: &TextDocumentPositionParams,
) -> Option<Vec<lsp_types::CallHierarchyItem>> {
    let (path, lines) = document(world, &position.text_document.uri)?;
    let offset = lines.doc().offset(position.position);
    let units = nav::assist::units_at(world, &path, offset);
    let mut items = crate::hierarchy::unit_items(world, units);
    if items.is_empty() {
        let routine = nav::assist::routine_at(world, &path, offset)?;
        items.extend(call_item(world, &mut Positions::new(world), &routine));
    }
    (!items.is_empty()).then_some(items)
}

/// The calls of the function, the task, the procedure or the unit that
/// starts at `offset` of the Verilog document `uri`: who calls it
/// (`incoming`) or what it calls, each with where.
pub(crate) fn calls(
    world: &World,
    uri: &Url,
    offset: TextSize,
    incoming: bool,
) -> Option<Vec<(lsp_types::CallHierarchyItem, Vec<lsp_types::Range>)>> {
    let (path, _) = document(world, uri)?;
    let found = match incoming {
        true => nav::assist::incoming_calls(world, &path, offset),
        false => nav::assist::outgoing_calls(world, &path, offset),
    };
    let mut positions = Positions::new(world);
    let calls = found.into_iter().filter_map(|calls| {
        let site = &world.project.verilog[calls.file].path;
        let ranges = calls.ranges.iter();
        let ranges = ranges.filter_map(|r| positions.range(site, *r)).collect();
        Some((call_item(world, &mut positions, &calls.other)?, ranges))
    });
    Some(calls.collect())
}

/// A name and the name after `end` that repeats it (`endmodule : m`,
/// `end : blk`), when the name at `offset` is one of the two.
fn linked_names(root: &SyntaxNode, offset: TextSize) -> Option<[TextRange; 2]> {
    let is_name = |k: SyntaxKind| matches!(k, IDENT | ESC_IDENT);
    let token = root.token_at_offset(offset).find(|t| is_name(t.kind()))?;
    let holder = token.parent()?;
    let construct = (matches!(holder.kind(), NAME | LABEL | END_LABEL))
        .then(|| holder.parent())
        .flatten()?;
    let names: Vec<SyntaxToken> = construct
        .children()
        .filter(|n| matches!(n.kind(), NAME | LABEL | END_LABEL))
        .filter_map(|n| name_token(&n))
        .collect();
    let [start, end] = names.as_slice() else {
        return None;
    };
    let linked = start.text() == end.text() && names.contains(&token);
    linked.then(|| [start.text_range(), end.text_range()])
}

/// The ranges around `offset` of a Verilog tree, innermost first.
pub(crate) fn selection_ranges(root: &SyntaxNode, offset: TextSize) -> Vec<TextRange> {
    let is_name = |k: SyntaxKind| matches!(k, IDENT | ESC_IDENT);
    crate::navigate::selection_ranges_in(root, offset, SyntaxKind::is_trivia, is_name)
}

/// `textDocument/linkedEditingRange` in a Verilog document.
pub(crate) fn linked_editing(
    world: &World,
    position: &TextDocumentPositionParams,
) -> Option<LinkedEditingRanges> {
    let (path, lines) = document(world, &position.text_document.uri)?;
    let doc = lines.doc();
    let root = file(world, &path)?.parse.syntax();
    let [start, end] = linked_names(&root, doc.offset(position.position))?;
    Some(LinkedEditingRanges {
        ranges: vec![doc.range(start), doc.range(end)],
        word_pattern: Some(r"[a-zA-Z_][a-zA-Z0-9_$]*".into()),
    })
}

/// A declaration of a Verilog file found by name in the project.
pub(crate) struct Found {
    /// The file, by its index among the Verilog files of the project.
    pub file: usize,
    pub name: String,
    /// What it is: `module`, `function`.
    pub what: &'static str,
    pub kind: SymbolKind,
    /// Where its name is.
    pub range: TextRange,
    /// The unit it is in, unless it is one.
    pub container: Option<String>,
}

/// [`project_symbols`], as the language server gives them.
#[allow(deprecated)]
pub(crate) fn workspace_symbols(
    world: &World,
    query: &str,
    limit: usize,
) -> Vec<SymbolInformation> {
    let mut positions = Positions::new(world);
    let found = project_symbols(world, query, limit).into_iter();
    found
        .filter_map(|symbol| {
            let path = &world.project.verilog[symbol.file].path;
            Some(SymbolInformation {
                name: symbol.name,
                kind: symbol.kind,
                tags: None,
                deprecated: None,
                location: Location {
                    range: positions.range(path, symbol.range)?,
                    uri: crate::handlers::uri(path)?,
                },
                container_name: symbol.container,
            })
        })
        .collect()
}

/// The units of the project's Verilog files, and their subprograms, types
/// and (in a package) parameters, whose name contains `query`, ignoring
/// case; `limit` at most.
pub(crate) fn project_symbols(world: &World, query: &str, limit: usize) -> Vec<Found> {
    let query = query.to_ascii_lowercase();
    let has = |text: &str| {
        let mut windows = text.as_bytes().windows(query.len().max(1));
        query.is_empty() || windows.any(|w| w.eq_ignore_ascii_case(query.as_bytes()))
    };
    let mut out = Vec::new();
    for (index, file) in world.project.verilog.iter().enumerate() {
        if out.len() >= limit {
            break;
        }
        if !world.verilog_features(&file.path) || !has(&file.text) {
            continue;
        }
        let mut units = Vec::new();
        outline(&file.parse.syntax(), false, &mut units);
        for unit in &units {
            let listed = |s: &&Symbol| {
                matches!(s.what, "function" | "task" | "type")
                    || unit.what == "package" && matches!(s.what, "parameter" | "localparam")
            };
            let inner = unit.children.iter().filter(listed).map(|s| (s, true));
            for (symbol, inside) in std::iter::once((unit, false)).chain(inner) {
                if out.len() < limit && has(&symbol.name) {
                    out.push(Found {
                        file: index,
                        name: symbol.name.clone(),
                        what: symbol.what,
                        kind: symbol.kind,
                        range: symbol.selection,
                        container: inside.then(|| unit.name.clone()),
                    });
                }
            }
        }
    }
    out
}

/// The name token of a `NAME` node, or the first name token of `node`.
fn name_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.child_token(|k| matches!(k, IDENT | ESC_IDENT))
}

/// The name of a node that declares one: its `NAME` child's token.
fn declared_name(node: &SyntaxNode) -> Option<SyntaxToken> {
    name_token(&node.children().find(|c| c.kind() == NAME)?)
}

/// The label of a block (`begin : name` or `name : begin`).
fn block_label(node: &SyntaxNode) -> Option<SyntaxToken> {
    let label = node
        .children()
        .find(|c| matches!(c.kind(), LABEL | END_LABEL))?;
    name_token(&label)
}

/// The text of a name, without the `\` and the white space that end an
/// escaped identifier.
fn name_text(token: &SyntaxToken) -> &str {
    token.text().trim_end()
}

/// The keyword starting a node, if it starts with one.
fn first_keyword(node: &SyntaxNode) -> Option<SyntaxKind> {
    node.child_token(|k| !k.is_trivia())
        .map(|t| t.kind())
        .filter(|k| k.is_keyword())
}

fn is_design_unit(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        MODULE_DECL
            | INTERFACE_DECL
            | PROGRAM_DECL
            | PACKAGE_DECL
            | PRIMITIVE_DECL
            | CLASS_DECL
            | CHECKER_DECL
    )
}

/// How the name of a design unit is colored.
fn unit_kind(kind: SyntaxKind) -> Kind {
    match kind {
        PACKAGE_DECL => Kind::Namespace,
        CLASS_DECL => Kind::Type,
        _ => Kind::Entity,
    }
}

/// An entry of the outline.
pub(crate) struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// What it is: `module`, `port`, `instance`.
    pub what: &'static str,
    /// What it is, in more words: `instance of fifo`.
    pub detail: String,
    pub range: TextRange,
    pub selection: TextRange,
    pub children: Vec<Symbol>,
}

impl Symbol {
    fn new(name: &SyntaxToken, kind: SymbolKind, what: &'static str, node: &SyntaxNode) -> Symbol {
        let selection = name.text_range();
        let mut range = node.text_range();
        if !range.contains_range(selection) {
            range = selection;
        }
        Symbol {
            name: name_text(name).to_owned(),
            kind,
            what,
            detail: what.to_owned(),
            range,
            selection,
            children: Vec::new(),
        }
    }
}

/// The outline of a file: its design units, and in them their parameters,
/// ports, imports, declarations (with the names of an enumeration and the
/// fields of a structure), modports, subprograms, instances, `always` and
/// `initial` blocks and named blocks.
pub(crate) fn symbols(root: &SyntaxNode) -> Vec<Symbol> {
    let mut out = Vec::new();
    outline(root, true, &mut out);
    out
}

/// The names of the enumerations and the fields of the structures that
/// the declaration `node` writes.
fn members(node: &SyntaxNode, out: &mut Vec<Symbol>) {
    let Some(data_type) = node.children().find(|c| c.kind() == DATA_TYPE) else {
        return;
    };
    for member in data_type.descendants() {
        match member.kind() {
            ENUM_MEMBER => {
                if let Some(name) = declared_name(&member) {
                    let kind = SymbolKind::ENUM_MEMBER;
                    out.push(Symbol::new(&name, kind, "enum member", &member));
                }
            }
            STRUCT_MEMBER => {
                for declarator in member.children().filter(|c| c.kind() == DECLARATOR) {
                    if let Some(name) = declared_name(&declarator) {
                        out.push(Symbol::new(&name, SymbolKind::FIELD, "field", &member));
                    }
                }
            }
            _ => {}
        }
    }
}

/// The labelled blocks in `node`, each with those in it.
fn blocks(node: &SyntaxNode, out: &mut Vec<Symbol>) {
    for child in node.children() {
        let label = (matches!(child.kind(), BLOCK_STMT | FORK_STMT))
            .then(|| block_label(&child))
            .flatten();
        match label {
            Some(name) => {
                let mut symbol = Symbol::new(&name, SymbolKind::NAMESPACE, "block", &child);
                blocks(&child, &mut symbol.children);
                out.push(symbol);
            }
            None => blocks(&child, out),
        }
    }
}

/// An `always` or `initial` block, named by the label of its block or
/// else by its keyword.
fn procedure(node: &SyntaxNode) -> Option<Symbol> {
    let keyword = node.child_token(|k| !k.is_trivia())?;
    // `always @(posedge clk) begin : name`.
    let mut body = node.first_child();
    while let Some(inner) = body.as_ref().filter(|b| b.kind() == TIMED_STMT) {
        body = inner.children().find(|c| c.kind() != EVENT_CONTROL);
    }
    let block = body.filter(|b| matches!(b.kind(), BLOCK_STMT | FORK_STMT));
    let label = block.as_ref().and_then(block_label);
    let what = match keyword.kind() {
        INITIAL_KW => "initial block",
        FINAL_KW => "final block",
        _ => "always block",
    };
    let name = label.as_ref().unwrap_or(&keyword);
    let mut symbol = Symbol::new(name, SymbolKind::EVENT, what, node);
    symbol.detail = keyword.text().to_owned();
    blocks(block.as_ref().unwrap_or(node), &mut symbol.children);
    Some(symbol)
}

/// With `deep`, what is in a declaration or in a block too: the names of
/// an enumeration, the blocks of an `always`.
fn outline(node: &SyntaxNode, deep: bool, out: &mut Vec<Symbol>) {
    for child in node.children() {
        let kind = child.kind();
        if is_design_unit(kind) {
            let Some(name) = declared_name(&child) else {
                continue;
            };
            let (symbol_kind, detail) = match kind {
                MODULE_DECL => (SymbolKind::MODULE, "module"),
                INTERFACE_DECL => (SymbolKind::INTERFACE, "interface"),
                PROGRAM_DECL => (SymbolKind::MODULE, "program"),
                PACKAGE_DECL => (SymbolKind::PACKAGE, "package"),
                PRIMITIVE_DECL => (SymbolKind::MODULE, "primitive"),
                CLASS_DECL => (SymbolKind::CLASS, "class"),
                _ => (SymbolKind::MODULE, "checker"),
            };
            let mut symbol = Symbol::new(&name, symbol_kind, detail, &child);
            outline(&child, deep, &mut symbol.children);
            out.push(symbol);
            continue;
        }
        match kind {
            FUNCTION_DECL | TASK_DECL => {
                if let Some(name) = declared_name(&child) {
                    let (symbol_kind, detail) = if kind == FUNCTION_DECL {
                        (SymbolKind::FUNCTION, "function")
                    } else {
                        (SymbolKind::METHOD, "task")
                    };
                    out.push(Symbol::new(&name, symbol_kind, detail, &child));
                }
            }
            TYPEDEF_DECL => {
                if let Some(name) = declared_name(&child) {
                    let ty = child
                        .children()
                        .find(|c| c.kind() == DATA_TYPE)
                        .and_then(|t| t.first_child())
                        .map(|t| t.kind());
                    let symbol_kind = match ty {
                        Some(STRUCT_TYPE) => SymbolKind::STRUCT,
                        Some(ENUM_TYPE) => SymbolKind::ENUM,
                        _ => SymbolKind::TYPE_PARAMETER,
                    };
                    let mut symbol = Symbol::new(&name, symbol_kind, "type", &child);
                    if deep {
                        members(&child, &mut symbol.children);
                    }
                    out.push(symbol);
                }
            }
            PROCEDURE if deep => out.extend(procedure(&child)),
            PACKAGE_IMPORT if deep => {
                for item in child.children().filter(|c| c.kind() == IMPORT_ITEM) {
                    if let Some(package) = name_token(&item) {
                        let mut symbol =
                            Symbol::new(&package, SymbolKind::PACKAGE, "import", &item);
                        symbol.name = item.text().to_string();
                        out.push(symbol);
                    }
                }
            }
            MODPORT_DECL => {
                for item in child.children().filter(|c| c.kind() == MODPORT_ITEM) {
                    if let Some(name) = declared_name(&item) {
                        out.push(Symbol::new(&name, SymbolKind::INTERFACE, "modport", &item));
                    }
                }
            }
            GENVAR_DECL => {
                let declarators = child.children().filter(|c| c.kind() == DECLARATOR);
                let names = declarators.chain(std::iter::once(child.clone()));
                for name in names.filter_map(|n| declared_name(&n)) {
                    out.push(Symbol::new(&name, SymbolKind::VARIABLE, "genvar", &child));
                }
            }
            PORT => {
                if let Some(name) = declared_name(&child) {
                    out.push(Symbol::new(&name, SymbolKind::FIELD, "port", &child));
                }
            }
            PARAM_DECL | PORT_DECL | NET_DECL | DATA_DECL => {
                let (symbol_kind, detail) = match kind {
                    PARAM_DECL if first_keyword(&child) == Some(LOCALPARAM_KW) => {
                        (SymbolKind::CONSTANT, "localparam")
                    }
                    PARAM_DECL => (SymbolKind::CONSTANT, "parameter"),
                    PORT_DECL => (SymbolKind::FIELD, "port"),
                    NET_DECL => (SymbolKind::VARIABLE, "net"),
                    _ => (SymbolKind::VARIABLE, "variable"),
                };
                let first = out.len();
                for declarator in child.children().filter(|c| c.kind() == DECLARATOR) {
                    if let Some(name) = declared_name(&declarator) {
                        out.push(Symbol::new(&name, symbol_kind, detail, &child));
                    }
                }
                // `enum {IDLE, RUN} state;` declares its names too.
                if let Some(symbol) = out.get_mut(first).filter(|_| deep) {
                    members(&child, &mut symbol.children);
                }
            }
            INSTANTIATION => {
                let module = child
                    .children()
                    .find(|c| c.kind() == NAME_REF)
                    .map(|m| m.text().to_string())
                    .unwrap_or_default();
                for instance in child.children().filter(|c| c.kind() == INSTANCE) {
                    if let Some(name) = declared_name(&instance) {
                        let mut symbol =
                            Symbol::new(&name, SymbolKind::OBJECT, "instance", &instance);
                        symbol.detail = format!("instance of {module}");
                        out.push(symbol);
                    }
                }
            }
            GENERATE_BLOCK => match block_label(&child) {
                Some(name) => {
                    let mut symbol =
                        Symbol::new(&name, SymbolKind::NAMESPACE, "generate block", &child);
                    outline(&child, deep, &mut symbol.children);
                    out.push(symbol);
                }
                None => outline(&child, deep, out),
            },
            PORT_LIST | PARAM_PORT_LIST | GENERATE_REGION | GENERATE_FOR | GENERATE_IF
            | GENERATE_CASE | ELSE_CLAUSE | CASE_ITEM => outline(&child, deep, out),
            _ => {}
        }
    }
}

/// What can be folded: blocks, lists that span lines, runs of line
/// comments, and code that is not compiled. Each range runs from the start
/// of the region to the start of its last token.
pub(crate) fn folds(root: &SyntaxNode) -> Vec<(TextRange, Fold)> {
    let mut out = Vec::new();
    let mut comments: Option<TextRange> = None;
    let end_comments = |comments: &mut Option<TextRange>, out: &mut Vec<_>| {
        if let Some(range) = comments.take() {
            out.push((range, Fold::Comment));
        }
    };
    let up_to_last = |range: TextRange, last: TextSize| TextRange::new(range.start(), last);
    for event in root.preorder_with_tokens() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(node) => {
                if (is_design_unit(node.kind())
                    || matches!(
                        node.kind(),
                        FUNCTION_DECL
                            | TASK_DECL
                            | BLOCK_STMT
                            | FORK_STMT
                            | CASE_STMT
                            | GENERATE_REGION
                            | GENERATE_BLOCK
                            | GENERATE_CASE
                            | PORT_LIST
                            | PARAM_PORT_LIST
                            | INSTANCE
                            | STRUCT_TYPE
                            | ENUM_TYPE
                            | SPECIFY_BLOCK
                            | MODPORT_DECL
                            | CASE_ITEM
                    ))
                    && let Some(last) = node.last_token()
                {
                    out.push((
                        up_to_last(node.text_range(), last.text_range().start()),
                        Fold::Code,
                    ));
                }
            }
            rowan::NodeOrToken::Token(token) => match token.kind() {
                LINE_COMMENT => {
                    let start = token.text_range().start();
                    comments = Some(match comments {
                        Some(run) => TextRange::new(run.start(), start),
                        None => TextRange::empty(start),
                    });
                }
                WHITESPACE if token.text().matches('\n').count() < 2 => {}
                WHITESPACE => end_comments(&mut comments, &mut out),
                BLOCK_COMMENT => {
                    end_comments(&mut comments, &mut out);
                    out.push((
                        up_to_last(token.text_range(), token.text_range().end()),
                        Fold::Comment,
                    ));
                }
                INACTIVE => {
                    end_comments(&mut comments, &mut out);
                    out.push((
                        up_to_last(token.text_range(), token.text_range().end()),
                        Fold::Region,
                    ));
                }
                _ => end_comments(&mut comments, &mut out),
            },
        }
    }
    end_comments(&mut comments, &mut out);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fold {
    Code,
    Comment,
    /// Code that is not compiled.
    Region,
}

/// How names are colored, by name: those of a design unit, of a package
/// or of the file.
pub(crate) type Names = FxHashMap<String, (Kind, u32)>;

/// How the declarations of a unit are colored, by the range of the name
/// of each.
type Colors = FxHashMap<TextRange, (Kind, u32)>;

/// How a name is colored: its kind and its modifiers.
type Color = (Kind, u32);

/// What a design unit declares and imports, for coloring the names used
/// in it by their scopes without collecting them as the lint rules do,
/// which costs more than an edit should.
#[derive(Default)]
struct UnitNames {
    /// Every declaration: its name, the node that declares it and how it
    /// is colored.
    all: Vec<(SyntaxToken, SyntaxNode, Color)>,
    /// The names declared more than once: for each declaration, the
    /// range of the scope it is declared in and how it is colored.
    repeated: FxHashMap<String, Vec<(TextRange, Color)>>,
    /// The packages imported.
    imports: Vec<String>,
}

impl UnitNames {
    /// Finds the names declared more than once, once all are declared:
    /// only those need their scopes.
    fn finish(&mut self) {
        let mut first: FxHashMap<&str, usize> = FxHashMap::default();
        let scoped = |(_, node, color): &(SyntaxToken, SyntaxNode, Color)| {
            let region = scope::region_of(node);
            (
                region.map_or(TextRange::default(), |r| r.text_range()),
                *color,
            )
        };
        for (i, declared) in self.all.iter().enumerate() {
            let name = name_text(&declared.0);
            let Some(&before) = first.get(name) else {
                first.insert(name, i);
                continue;
            };
            let found = self.repeated.entry(name.to_owned());
            found
                .or_insert_with(|| vec![scoped(&self.all[before])])
                .push(scoped(declared));
        }
    }
}

/// How the names of the packages of each file are colored, as of the text
/// they were last read from: an edit of another file reads no package
/// again.
#[derive(Default)]
pub(crate) struct Packages {
    #[allow(clippy::type_complexity)]
    files: Mutex<FxHashMap<PathBuf, (Arc<str>, Arc<FxHashMap<String, Arc<Names>>>)>>,
    /// The colored names of the file last asked for, as of its text: a
    /// range of it, or the whole of it again, costs nothing more.
    #[allow(clippy::type_complexity)]
    last: Mutex<Option<(PathBuf, Arc<str>, Vec<Token>)>>,
}

impl Packages {
    /// A Verilog file changed: the names of the file last colored may
    /// be those of a package it declares.
    pub(crate) fn changed(&self) {
        if let Ok(mut last) = self.last.lock() {
            *last = None;
        }
    }
}

/// How the names that the package `name` of the project declares are
/// colored.
fn package_names(world: &World, name: &str) -> Option<Arc<Names>> {
    let key = vfl_project::module_key(name);
    let declares = |f: &&VerilogFile| {
        let mut units = f.summary.units.iter();
        units.any(|u| u.kind == vfl_project::UnitKind::Package && u.name == key)
    };
    let file = world.project.verilog.iter().find(declares)?;
    let mut files = world.semantic.packages.files.lock().ok()?;
    let packages = match files.get(&file.path) {
        Some((text, packages)) if Arc::ptr_eq(text, &file.text) => packages.clone(),
        _ => {
            let packages = Arc::new(file_packages(&file.parse.syntax()));
            files.insert(file.path.clone(), (file.text.clone(), packages.clone()));
            packages
        }
    };
    packages.get(name).cloned()
}

/// The declarations of `unit` as the lint rules see them, and how the
/// name of each is colored: those among `declared`, its tokens.
fn unit_colors(unit: &SyntaxNode, declared: &[Token]) -> (scope::Scope, Colors) {
    let color = |t: &Token| (t.range, (t.kind, t.modifiers & !modifier::DECLARATION));
    (
        scope::Scope::collect(unit),
        declared.iter().map(color).collect(),
    )
}

/// The packages of a file, each with how the names it declares at its
/// own level are colored.
fn file_packages(root: &SyntaxNode) -> FxHashMap<String, Arc<Names>> {
    let packages = root.children().filter(|n| n.kind() == PACKAGE_DECL);
    packages
        .filter_map(|unit| {
            let name = declared_name(&unit)?;
            let mut declared = Vec::new();
            declarations(&unit, None, None, &mut declared);
            let (scope, colors) = unit_colors(&unit, &declared);
            let own = scope.decls.iter().filter(|d| d.region == unit);
            let names = own
                .filter_map(|d| Some((d.name.clone(), *colors.get(&d.range)?)))
                .collect();
            Some((name_text(&name).to_owned(), Arc::new(names)))
        })
        .collect()
}

/// The names of the Verilog file `file` colored by what they are declared
/// as, in order, within `within` when given.
pub(crate) fn file_tokens(
    world: &World,
    file: &VerilogFile,
    within: Option<TextRange>,
) -> Vec<Token> {
    let within = within.unwrap_or(TextRange::up_to(TextSize::of(&*file.text)));
    let inside = |t: &&Token| t.range.start() < within.end() && within.start() < t.range.end();
    let mut last = world.semantic.packages.last.lock().ok();
    if let Some(Some((path, text, all))) = last.as_deref()
        && *path == file.path
        && Arc::ptr_eq(text, &file.text)
    {
        return all.iter().filter(inside).copied().collect();
    }
    let packages = |name: &str| package_names(world, name);
    let all = tokens(&file.parse.syntax(), None, &packages);
    let found = all.iter().filter(inside).copied().collect();
    if let Some(last) = last.as_deref_mut() {
        *last = Some((file.path.clone(), file.text.clone(), all));
    }
    found
}

/// What a name used in a file is colored as.
struct Resolver<'a> {
    /// The names declared outside the units, and the units.
    file: &'a Names,
    /// What the unit around the name declares and imports.
    unit: Option<&'a UnitNames>,
    /// Every name the unit declares, whatever its scope: for a name the
    /// scopes do not explain.
    spelled: Option<&'a Names>,
    /// The packages the file imports outside its units.
    imports: &'a [String],
    /// How the names of a package of the project are colored.
    packages: &'a dyn Fn(&str) -> Option<Arc<Names>>,
    /// The packages asked for so far.
    found: &'a std::cell::RefCell<FxHashMap<String, Option<Arc<Names>>>>,
}

impl Resolver<'_> {
    /// The color of `name` of the package `package`.
    fn member(&self, package: &str, name: &str) -> Option<(Kind, u32)> {
        let mut found = self.found.borrow_mut();
        let names = match found.get(package) {
            Some(names) => names,
            None => found
                .entry(package.to_owned())
                .or_insert((self.packages)(package)),
        };
        names.as_ref()?.get(name).copied()
    }

    /// The color of `name` used at `at`: as the declaration its scope
    /// has, as one of the file, as one of a package imported, or else as
    /// any declaration of the unit of that spelling.
    fn simple(&self, name: &str, at: &SyntaxNode) -> Option<(Kind, u32)> {
        // A name the unit declares once is that declaration, whatever its
        // scope; one declared more than once is the declaration of the
        // innermost scope around it, a port over the net or variable
        // that gives it a type.
        let spelled = || self.spelled?.get(name).copied();
        match self.unit.map(|unit| unit.repeated.get(name)) {
            Some(Some(found)) => {
                let at = at.text_range();
                let around = found.iter().filter(|(region, _)| region.contains_range(at));
                let innermost =
                    around.min_by_key(|(region, color)| (region.len(), color.0 != Kind::Port));
                if let Some((_, color)) = innermost {
                    return Some(*color);
                }
            }
            Some(None) => {
                if let Some(found) = spelled() {
                    return Some(found);
                }
            }
            None => {}
        }
        if let Some(found) = self.file.get(name) {
            return Some(*found);
        }
        let unit = self.unit.map(|unit| unit.imports.as_slice());
        let mut imports = unit.unwrap_or_default().iter().chain(self.imports);
        imports
            .find_map(|package| self.member(package, name))
            .or_else(spelled)
    }
}

/// The names of a file colored by what they are declared as, in order,
/// within `within` when given. A name used in a design unit is colored as
/// the declaration its scope has, as the lint rules resolve it; or else
/// as a declaration of the file, or of a package it imports or names
/// (`pkg::name`), which `packages` gives.
pub(crate) fn tokens(
    root: &SyntaxNode,
    within: Option<TextRange>,
    packages: &dyn Fn(&str) -> Option<Arc<Names>>,
) -> Vec<Token> {
    let mut out = Vec::new();
    let mut file_scope: Names = FxHashMap::default();
    // Declarations outside design units, and the units' own names.
    let mut units = Vec::new();
    let mut imports = Vec::new();
    for child in root.children() {
        if is_design_unit(child.kind()) {
            if let Some(name) = declared_name(&child) {
                file_scope.insert(name_text(&name).to_owned(), (unit_kind(child.kind()), 0));
            }
            units.push(child);
        } else {
            if child.kind() == PACKAGE_IMPORT {
                let items = child.children().filter_map(|item| name_token(&item));
                imports.extend(items.map(|package| scope::ident(&package)));
            }
            declarations(&child, Some(&mut file_scope), None, &mut out);
        }
    }
    let found = std::cell::RefCell::default();
    let resolver = Resolver {
        file: &file_scope,
        unit: None,
        spelled: None,
        imports: &imports,
        packages,
        found: &found,
    };
    for unit in &units {
        let mut names = Names::default();
        // A class or a primitive is kept as written: its names have no
        // scopes.
        let mut scoped = scope::is_unit(unit.kind()).then(UnitNames::default);
        declarations(unit, Some(&mut names), scoped.as_mut(), &mut out);
        if let Some(scoped) = &mut scoped {
            scoped.finish();
        }
        let resolver = Resolver {
            unit: scoped.as_ref(),
            spelled: Some(&names),
            ..resolver
        };
        references(unit, &resolver, &mut out);
    }
    for child in root.children().filter(|c| !is_design_unit(c.kind())) {
        references(&child, &resolver, &mut out);
    }
    let text_len = root.text_range().end();
    let within = within.unwrap_or(TextRange::up_to(text_len));
    out.retain(|t| t.range.start() < within.end() && within.start() < t.range.end());
    out.sort_unstable_by_key(|t| t.range.start());
    let mut end = TextSize::from(0);
    out.retain(|t| {
        let keep = t.range.start() >= end;
        if keep {
            end = t.range.end();
        }
        keep
    });
    out
}

/// Whether `node` is inside a subprogram or a procedural block, where
/// declarations are local variables.
fn is_local(node: &SyntaxNode) -> bool {
    node.ancestors()
        .take_while(|a| !is_design_unit(a.kind()))
        .any(|a| matches!(a.kind(), FUNCTION_DECL | TASK_DECL | PROCEDURE | LOCAL_DECL))
}

/// The direction modifiers of a port declared with keyword `kind`.
fn direction(kind: Option<SyntaxKind>) -> Option<u32> {
    use modifier::*;
    Some(match kind? {
        INPUT_KW => IN | READONLY,
        OUTPUT_KW => OUT,
        INOUT_KW => INOUT,
        REF_KW => INOUT,
        _ => return None,
    })
}

/// Adds the declarations in `node` to `scope`, when given, and their
/// names to `out`.
fn declarations(
    node: &SyntaxNode,
    mut scope: Option<&mut Names>,
    mut unit: Option<&mut UnitNames>,
    out: &mut Vec<Token>,
) {
    // The direction of the ports of a list so far: `input a, b` declares
    // two inputs.
    let mut port_direction = None;
    for descendant in node.descendants() {
        if descendant.kind() == PORT_LIST {
            port_direction = None;
        }
        if descendant.kind() == IMPORT_ITEM
            && let Some(unit) = unit.as_deref_mut()
            && let Some(package) = name_token(&descendant)
        {
            unit.imports.push(scope::ident(&package));
        }
        if descendant.kind() != NAME {
            continue;
        }
        let Some(name) = name_token(&descendant) else {
            continue;
        };
        let Some(parent) = descendant.parent() else {
            continue;
        };
        let (kind, modifiers) = match parent.kind() {
            PORT => {
                let in_subprogram = parent
                    .parent()
                    .and_then(|list| list.parent())
                    .is_some_and(|p| matches!(p.kind(), FUNCTION_DECL | TASK_DECL));
                let dir = direction(first_keyword(&parent));
                if dir.is_some() {
                    port_direction = dir;
                }
                let modifiers = port_direction.unwrap_or(0);
                if in_subprogram {
                    (Kind::Parameter, modifiers)
                } else {
                    (Kind::Port, modifiers)
                }
            }
            DECLARATOR => {
                let Some(declaration) = parent.parent() else {
                    continue;
                };
                match declaration.kind() {
                    PARAM_DECL if first_keyword(&declaration) == Some(LOCALPARAM_KW) => {
                        (Kind::Constant, modifier::READONLY)
                    }
                    PARAM_DECL => (Kind::Generic, modifier::READONLY),
                    PORT_DECL => {
                        let mut tokens = declaration
                            .children_with_tokens()
                            .filter_map(|e| e.into_token())
                            .filter(|t| !t.kind().is_trivia());
                        let keyword = tokens.next().map(|t| t.kind());
                        let keyword = match keyword {
                            Some(CONST_KW) => tokens.next().map(|t| t.kind()),
                            k => k,
                        };
                        let kind = if is_local(&declaration) {
                            Kind::Parameter
                        } else {
                            Kind::Port
                        };
                        (kind, direction(keyword).unwrap_or(0))
                    }
                    NET_DECL => (Kind::Signal, 0),
                    DATA_DECL if !is_local(&declaration) => (Kind::Signal, 0),
                    DATA_DECL | LOCAL_DECL => (Kind::Variable, 0),
                    GENVAR_DECL => (Kind::Variable, modifier::READONLY),
                    _ => continue,
                }
            }
            GENVAR_DECL => (Kind::Variable, modifier::READONLY),
            TYPEDEF_DECL => (Kind::Type, 0),
            ENUM_MEMBER => (Kind::EnumMember, modifier::READONLY),
            FUNCTION_DECL => (Kind::Function, 0),
            TASK_DECL => (Kind::Procedure, 0),
            INSTANCE => (Kind::Label, 0),
            kind if is_design_unit(kind) => (unit_kind(kind), 0),
            _ => continue,
        };
        if let Some(scope) = scope.as_deref_mut() {
            declare(scope, name_text(&name), kind, modifiers, is_local(&parent));
        }
        if let Some(unit) = unit.as_deref_mut() {
            unit.all
                .push((name.clone(), parent.clone(), (kind, modifiers)));
        }
        out.push(Token {
            range: name.text_range(),
            kind,
            modifiers: modifiers | modifier::DECLARATION,
        });
    }
}

/// Records that `name` is declared as `kind`. A unit-level declaration
/// wins over a local one, and a port over the net or variable that gives
/// it a type (`output b; reg b;`).
fn declare(scope: &mut Names, name: &str, kind: Kind, modifiers: u32, local: bool) {
    match scope.get(name) {
        Some(_) if local => {}
        Some((Kind::Port, _)) if kind != Kind::Port => {}
        _ => {
            scope.insert(name.to_owned(), (kind, modifiers));
        }
    }
}

/// Adds the names `node` refers to, colored as `scope` resolves them.
fn references(node: &SyntaxNode, scope: &Resolver, out: &mut Vec<Token>) {
    for descendant in node.descendants() {
        match descendant.kind() {
            NAME_REF => {
                let names: Vec<SyntaxToken> = descendant
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| matches!(t.kind(), IDENT | ESC_IDENT))
                    .collect();
                let Some((last, packages)) = names.split_last() else {
                    continue;
                };
                for package in packages {
                    out.push(Token {
                        range: package.text_range(),
                        kind: Kind::Namespace,
                        modifiers: 0,
                    });
                }
                let instantiated = descendant
                    .parent()
                    .is_some_and(|p| p.kind() == INSTANTIATION)
                    && descendant.prev_sibling().is_none();
                let class = if instantiated {
                    Some((Kind::Entity, 0))
                } else if let Some(package) = packages.first() {
                    scope.member(name_text(package), name_text(last))
                } else {
                    scope.simple(name_text(last), &descendant)
                };
                let Some((kind, mut modifiers)) = class else {
                    continue;
                };
                if is_written(&descendant) {
                    modifiers |= modifier::MODIFICATION;
                }
                out.push(Token {
                    range: last.text_range(),
                    kind,
                    modifiers: modifiers & !modifier::DECLARATION,
                });
            }
            // `import pkg::name;`, `export pkg::name;`
            IMPORT_ITEM => {
                let mut names = scope::tokens(&descendant).filter(|t| scope::is_ident(t.kind()));
                let Some(package) = names.next() else {
                    continue;
                };
                out.push(Token {
                    range: package.text_range(),
                    kind: Kind::Namespace,
                    modifiers: 0,
                });
                let colored = names.next().and_then(|name| {
                    let color = scope.member(name_text(&package), name_text(&name))?;
                    Some((name, color))
                });
                if let Some((name, (kind, modifiers))) = colored {
                    out.push(Token {
                        range: name.text_range(),
                        kind,
                        modifiers: modifiers & !modifier::DECLARATION,
                    });
                }
            }
            // `.port(...)` and `.parameter(...)` in an instance.
            CONNECTION => {
                let kind = match descendant.parent().map(|p| p.kind()) {
                    Some(INSTANCE) => Kind::Port,
                    Some(PARAM_VALUES) => Kind::Generic,
                    _ => continue,
                };
                if let Some(name) = declared_name(&descendant) {
                    out.push(Token {
                        range: name.text_range(),
                        kind,
                        modifiers: 0,
                    });
                }
            }
            LABEL | END_LABEL => {
                let Some(name) = name_token(&descendant) else {
                    continue;
                };
                let (kind, modifiers) = match scope.simple(name_text(&name), &descendant) {
                    Some((kind, _)) if kind != Kind::Label => (kind, 0),
                    _ => (Kind::Label, 0),
                };
                // The label of a block declares it; one after `end` names it.
                let previous = std::iter::successors(descendant.prev_sibling_or_token(), |e| {
                    e.prev_sibling_or_token()
                })
                .find(|e| !e.kind().is_trivia());
                let declares = descendant.kind() == LABEL
                    || previous.is_some_and(|e| matches!(e.kind(), BEGIN_KW | FORK_KW));
                out.push(Token {
                    range: name.text_range(),
                    kind,
                    modifiers: if declares && kind == Kind::Label {
                        modifiers | modifier::DECLARATION
                    } else {
                        modifiers
                    },
                });
            }
            _ => {}
        }
    }
}

/// Whether the name `node` is the target of an assignment, alone or
/// indexed (`q[0] <= d`).
fn is_written(node: &SyntaxNode) -> bool {
    let mut node = node.clone();
    loop {
        let Some(parent) = node.parent() else {
            return false;
        };
        let first = parent.first_child().is_some_and(|c| c == node);
        if !first {
            return false;
        }
        match parent.kind() {
            INDEX_EXPR | FIELD_EXPR => node = parent,
            BLOCKING_ASSIGN | NONBLOCKING_ASSIGN | COMPOUND_ASSIGN | ASSIGN_EXPR => return true,
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const TEXT: &str = "\
// A counter.
// Counts.
module counter #(parameter int W = 8) (
  input  logic         clk,
  output logic [W-1:0] q
);
  localparam int ONE = 1;
  logic [W-1:0] n;
  typedef enum {IDLE, RUN} state_t;
  always_ff @(posedge clk) begin : count
    n <= n + ONE;
  end
  assign q = n;
  sub #(.W(W)) u_sub (.clk(clk), .q());
endmodule
";

    fn world(text: &str) -> (tempfile::TempDir, std::path::PathBuf, World) {
        world_in(text, "full")
    }

    /// A project of one file, `text`, with `[verilog]` `mode`.
    fn world_in(text: &str, mode: &str) -> (tempfile::TempDir, std::path::PathBuf, World) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("vfl.toml"),
            format!("[verilog]\nmode = \"{mode}\"\n"),
        )
        .unwrap();
        let path = dir.path().join("counter.sv");
        std::fs::write(&path, text).unwrap();
        let mut world = World::new(dir.path());
        world.refresh();
        (dir, path, world)
    }

    fn request(world: &mut World, method: &str, params: Value) -> Value {
        match crate::handlers::request(world, method, params) {
            Ok(value) => value,
            Err(_) => panic!("{method} failed"),
        }
    }

    /// `text` with each colored name's kind and modifiers after it.
    fn annotated(text: &str) -> String {
        let root = vfl_verilog_syntax::parse(text, Default::default()).syntax();
        let mut out = String::new();
        let packages = file_packages(&root);
        for token in tokens(&root, None, &|name| packages.get(name).cloned()) {
            let modifiers: String = modifier::NAMES
                .iter()
                .enumerate()
                .filter(|(i, _)| token.modifiers & (1 << i) != 0)
                .map(|(_, m)| format!(" {m}"))
                .collect();
            out.push_str(&format!(
                "{} {}{modifiers}\n",
                &text[token.range],
                token.kind.name()
            ));
        }
        out
    }

    #[test]
    fn names_are_colored_by_declaration() {
        assert_eq!(
            annotated(TEXT),
            "\
counter class declaration
W generic declaration readonly
clk port declaration readonly in
W generic readonly
q port declaration out
ONE constant declaration readonly
W generic readonly
n signal declaration
IDLE enumMember declaration readonly
RUN enumMember declaration readonly
state_t type declaration
clk port readonly in
count label declaration
n signal modification
n signal
ONE constant readonly
q port modification out
n signal
sub class
W generic
W generic readonly
u_sub label declaration
clk port
clk port readonly in
q port
"
        );
    }

    #[test]
    fn requests_on_verilog_documents() {
        let (_dir, path, mut world) = world(TEXT);
        let uri = lsp_types::Url::from_file_path(&path).unwrap();
        let document = json!({ "textDocument": { "uri": uri } });

        let symbols = request(&mut world, "textDocument/documentSymbol", document.clone());
        let module = &symbols[0];
        assert_eq!(module["name"], "counter");
        let children: Vec<&str> = module["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            children,
            ["W", "clk", "q", "ONE", "n", "state_t", "count", "u_sub"]
        );

        let folds = request(&mut world, "textDocument/foldingRange", document.clone());
        let lines: Vec<(u64, u64)> = folds
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["startLine"].as_u64().unwrap(),
                    f["endLine"].as_u64().unwrap(),
                )
            })
            .collect();
        // The comments, the module, its ports and the `always` block.
        assert_eq!(lines, [(2, 13), (0, 1), (2, 4), (9, 10)]);

        let tokens = request(&mut world, "textDocument/semanticTokens/full", document);
        assert!(!tokens["data"].as_array().unwrap().is_empty());

        // Formatting reads the open document.
        let messy = TEXT.replace("assign q = n;", "assign   q=n;");
        world.set_text(path.clone(), messy);
        let edits = request(
            &mut world,
            "textDocument/formatting",
            json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 2, "insertSpaces": true } }),
        );
        // Only the changed lines: the header is left alone.
        let edits = edits.as_array().unwrap();
        assert!(!edits.is_empty());
        assert!(
            edits
                .iter()
                .all(|e| e["range"]["start"]["line"].as_u64() >= Some(2)),
            "{edits:?}"
        );

        // A name is answered from the file's own declarations.
        let at =
            json!({ "textDocument": { "uri": uri }, "position": { "line": 10, "character": 4 } });
        world.set_text(path.clone(), TEXT.to_owned());
        world.refresh();
        let hover = request(&mut world, "textDocument/hover", at.clone());
        assert_eq!(
            hover["contents"]["value"],
            "variable `n` in module `counter`\n\n```systemverilog\nlogic [W-1:0] n;\n```"
        );
        let definition = request(&mut world, "textDocument/definition", at.clone());
        assert_eq!(definition[0]["range"]["start"]["line"], 7);
        // A name that nothing in the project declares has no answer.
        let sub =
            json!({ "textDocument": { "uri": uri }, "position": { "line": 13, "character": 3 } });
        for method in ["textDocument/hover", "textDocument/definition"] {
            assert_eq!(request(&mut world, method, sub.clone()), Value::Null);
        }
    }

    /// The outline of `text`, one line a symbol, indented by depth.
    fn outlined(text: &str) -> String {
        fn write(symbols: &[Symbol], depth: usize, out: &mut String) {
            for symbol in symbols {
                out.push_str(&format!("{}{}\n", "  ".repeat(depth), symbol.name));
                write(&symbol.children, depth + 1, out);
            }
        }
        let root = vfl_verilog_syntax::parse(text, Default::default()).syntax();
        let mut out = String::new();
        write(&symbols(&root), 0, &mut out);
        out
    }

    #[test]
    fn the_outline_lists_what_a_unit_declares() {
        let text = "\
package p;
  typedef enum {IDLE, RUN} state_t;
  typedef struct packed { logic a; logic [3:0] b; } pair_t;
endpackage
interface bus_if;
  logic valid;
  modport master (output valid);
endinterface
module m (input logic clk);
  import p::*;
  import p::state_t, p::pair_t;
  genvar i;
  always_ff @(posedge clk) begin : step
    begin : inner
    end
  end
  always_comb begin
  end
  initial begin : setup
  end
  for (genvar g = 0; g < 2; g++) begin : gen
    logic w;
  end
endmodule
";
        assert_eq!(
            outlined(text),
            "\
p
  state_t
    IDLE
    RUN
  pair_t
    a
    b
bus_if
  valid
  master
m
  clk
  p::*
  p::state_t
  p::pair_t
  i
  step
    inner
  always_comb
  setup
  gen
    w
"
        );
    }

    #[test]
    fn names_of_packages_are_colored() {
        let text = "\
package p;
  typedef enum {IDLE, RUN} state_t;
  localparam int DEPTH = 4;
  function automatic int twice(input int a);
    return a;
  endfunction
endpackage
package q;
  localparam int OTHER = 1;
endpackage
module m;
  import p::*;
  import q::OTHER;
  state_t s;
  logic RUN;
  assign s = IDLE;
  assign RUN = twice(DEPTH) + OTHER + q::OTHER + p::DEPTH + p::missing;
endmodule
";
        let colored = annotated(text);
        let module = &colored[colored.find("m class").unwrap()..];
        assert_eq!(
            module,
            "\
m class declaration
p namespace
q namespace
OTHER constant readonly
state_t type
s signal declaration
RUN signal declaration
s signal modification
IDLE enumMember readonly
RUN signal modification
twice function
DEPTH constant readonly
OTHER constant readonly
q namespace
OTHER constant readonly
p namespace
DEPTH constant readonly
p namespace
"
        );
    }

    /// A name declared more than once is colored as the declaration of
    /// the scope it is used in.
    #[test]
    fn names_are_colored_by_their_scope() {
        let text = "\
module m (input logic d, output logic q);
  function automatic logic inv(input logic d);
    logic q;
    q = ~d;
    return q;
  endfunction
  assign q = inv(d);
endmodule
";
        assert_eq!(
            annotated(text),
            "\
m class declaration
d port declaration readonly in
q port declaration out
inv function declaration
d parameter declaration readonly in
q variable declaration
q variable modification
d parameter readonly in
q variable
q port modification out
inv function
d port readonly in
"
        );
    }

    /// A range of a file, and the file again, are answered from the names
    /// colored for its text; an edit of any Verilog file colors anew.
    #[test]
    fn colored_names_are_kept_for_the_text() {
        let (_dir, path, mut world) = world(TEXT);
        let file = file(&world, &path).unwrap();
        let all = file_tokens(&world, file, None);
        let kept = |world: &World| world.semantic.packages.last.lock().unwrap().is_some();
        assert!(kept(&world));
        let within = TextRange::new(all[2].range.start(), all[4].range.end());
        assert_eq!(file_tokens(&world, file, Some(within)), all[2..5]);
        world.set_text(path.clone(), TEXT.replace("count", "total"));
        assert!(!kept(&world));
    }

    /// The packages of other files color what a file imports from them.
    #[test]
    fn names_of_packages_of_other_files_are_colored() {
        let (dir, path, _) = world("module m;\n  import p::*;\n  assign a = DEPTH;\nendmodule\n");
        let package = dir.path().join("p.sv");
        std::fs::write(
            &package,
            "package p;\n  localparam int DEPTH = 4;\nendpackage\n",
        )
        .unwrap();
        let mut world = World::new(dir.path());
        world.refresh();
        let found = |world: &World| {
            let file = file(world, &path).unwrap();
            let text = file.text.clone();
            let tokens = file_tokens(world, file, None);
            let token = tokens.iter().find(|t| &text[t.range] == "DEPTH");
            token.map(|t| t.kind.name())
        };
        assert_eq!(found(&world), Some("constant"));
        // The package as it is edited.
        world.set_text(
            package,
            "package p;\n  logic DEPTH;\nendpackage\n".to_owned(),
        );
        world.refresh();
        assert_eq!(found(&world), Some("signal"));
    }

    #[test]
    fn verilog_features_follow_the_mode() {
        let bad = "module m;\n  assign a = ;\nendmodule\n";
        // In full: everything, and a notice that it is in progress.
        let (_dir, _, world) = world_in(bad, "full");
        assert!(!crate::handlers::diagnostics(&world).is_empty());
        assert_eq!(world.notices, [vfl_config::VerilogConfig::IN_PROGRESS]);
        // Names only, or off: nothing in the Verilog file itself.
        for mode in ["names", "off"] {
            let (_dir, path, mut world) = world_in(TEXT, mode);
            assert_eq!(
                world.project.verilog.len(),
                usize::from(mode == "names"),
                "{mode}"
            );
            let uri = lsp_types::Url::from_file_path(&path).unwrap();
            let document = json!({ "textDocument": { "uri": uri } });
            for method in [
                "textDocument/documentSymbol",
                "textDocument/foldingRange",
                "textDocument/semanticTokens/full",
            ] {
                assert_eq!(
                    request(&mut world, method, document.clone()),
                    Value::Null,
                    "{mode} {method}"
                );
            }
            // Nor what is asked for while it is written and read.
            let position = json!({ "textDocument": { "uri": uri }, "position": { "line": 13, "character": 12 } });
            let lines = json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 20, "character": 0 } });
            let range = json!({ "textDocument": { "uri": uri }, "range": lines });
            for (method, params) in [
                ("textDocument/completion", &position),
                ("textDocument/signatureHelp", &position),
                ("textDocument/prepareCallHierarchy", &position),
                ("textDocument/inlayHint", &range),
                ("textDocument/codeLens", &document),
            ] {
                assert_eq!(
                    request(&mut world, method, params.clone()),
                    Value::Null,
                    "{mode} {method}"
                );
            }
            world.set_text(path.clone(), TEXT.replace("assign q = n;", "assign   q=n;"));
            let edits = request(
                &mut world,
                "textDocument/formatting",
                json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 2, "insertSpaces": true } }),
            );
            assert!(edits.as_array().is_none_or(Vec::is_empty), "{mode} {edits}");
            world.refresh();
            assert!(world.notices.is_empty(), "{mode}");
            let (_dir, _, world) = world_in(bad, mode);
            assert!(crate::handlers::diagnostics(&world).is_empty(), "{mode}");
        }
    }

    #[test]
    fn syntax_errors_are_published() {
        let (_dir, path, world) = world("module m;\n  assign a = ;\nendmodule\n");
        let diagnostics = crate::handlers::diagnostics(&world);
        let uri = lsp_types::Url::from_file_path(&path).unwrap();
        let (_, found) = diagnostics.iter().find(|(u, _)| *u == uri).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].range.start.line, 1);
    }
}
