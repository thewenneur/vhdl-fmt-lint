//! What an editor offers while a Verilog file is written and read: the
//! names that complete the word at the cursor, the ports or arguments of
//! the instance or call around it, the names of what is connected by
//! position, and who calls a function or a task.
//!
//! Names are found as [`Nav`] resolves them, on the file being edited and
//! on what it leads to. Of the rest of the project only the names of its
//! units are read, which the project keeps: nothing here walks the other
//! files, but the callers of a routine, which are asked for by a command.

use lsp_types::{
    CompletionItemKind, ParameterInformation, ParameterLabel, SignatureHelp, SignatureInformation,
    SymbolKind,
};
use rustc_hash::FxHashSet;
use vfl_config::InlayHintsConfig;

use super::*;
use crate::inlay::Hint;
use crate::types::utf16_len;

/// A port, a parameter or an argument: what an instance or a call gives
/// a value to.
struct Formal {
    name: String,
    /// As it is declared alone: `input logic [7:0] d`.
    text: String,
    /// The direction and the type of a port: `input logic [7:0]`.
    ty: String,
}

/// The system tasks and functions offered after a `$`.
const SYSTEM: &[&str] = &[
    "$bits",
    "$bitstoreal",
    "$cast",
    "$ceil",
    "$changed",
    "$clog2",
    "$countbits",
    "$countones",
    "$dimensions",
    "$display",
    "$dumpfile",
    "$dumpvars",
    "$error",
    "$exp",
    "$fatal",
    "$fclose",
    "$fdisplay",
    "$fell",
    "$feof",
    "$fgets",
    "$finish",
    "$floor",
    "$fopen",
    "$fscanf",
    "$fwrite",
    "$high",
    "$increment",
    "$info",
    "$isunknown",
    "$itor",
    "$left",
    "$ln",
    "$log10",
    "$low",
    "$monitor",
    "$onehot",
    "$onehot0",
    "$past",
    "$pow",
    "$random",
    "$readmemb",
    "$readmemh",
    "$realtime",
    "$realtobits",
    "$right",
    "$rose",
    "$rtoi",
    "$sformat",
    "$sformatf",
    "$signed",
    "$size",
    "$sqrt",
    "$stable",
    "$stime",
    "$stop",
    "$strobe",
    "$test$plusargs",
    "$time",
    "$timeformat",
    "$typename",
    "$unpacked_dimensions",
    "$unsigned",
    "$urandom",
    "$urandom_range",
    "$value$plusargs",
    "$warning",
    "$write",
    "$writememb",
    "$writememh",
];

/// The modules whose instantiation is written out in a completion, at
/// most: with more of them, the list is asked for again as the word gets
/// longer.
const INSTANTIATIONS: usize = 20;

/// A completion candidate.
pub(crate) struct Item {
    pub label: String,
    pub kind: CompletionItemKind,
    /// What it is, or its declaration. May be empty.
    pub detail: String,
    /// What is inserted, when it is more than the label: the instantiation
    /// of a module.
    pub insert: Option<String>,
}

/// The completions at a place of a file.
pub(crate) struct Completions {
    /// Where the word being completed starts.
    pub start: TextSize,
    pub items: Vec<Item>,
    /// Whether a longer word gets more: the instantiations left out.
    pub incomplete: bool,
}

/// Candidates, each name once: the first one given wins, as the nearest
/// declaration hides the others.
#[derive(Default)]
struct Items {
    items: Vec<Item>,
    seen: FxHashSet<String>,
}

impl Items {
    fn push(&mut self, label: &str, kind: CompletionItemKind, detail: &str) {
        if !label.is_empty() && self.seen.insert(label.to_owned()) {
            self.items.push(Item {
                label: label.to_owned(),
                kind,
                detail: detail.to_owned(),
                insert: None,
            });
        }
    }

    fn decl(&mut self, decl: &Decl) {
        use CompletionItemKind as C;
        let (kind, detail) = match decl.kind {
            _ if is_argument(decl) => (C::VARIABLE, "argument"),
            Kind::Port(_) | Kind::HeaderPort => (C::FIELD, "port"),
            Kind::Net => (C::VARIABLE, "net"),
            Kind::Var => (C::VARIABLE, "variable"),
            Kind::Param => (C::CONSTANT, "parameter"),
            Kind::LocalParam => (C::CONSTANT, "localparam"),
            Kind::Genvar => (C::CONSTANT, "genvar"),
            Kind::Type => (C::STRUCT, "type"),
            Kind::EnumMember => (C::ENUM_MEMBER, "enum member"),
            Kind::Function => (C::FUNCTION, "function"),
            Kind::Task => (C::METHOD, "task"),
            Kind::Instance => (C::REFERENCE, "instance"),
            Kind::Label => (C::REFERENCE, "block"),
            Kind::Modport => (C::INTERFACE, "modport"),
            Kind::Import => (C::REFERENCE, "import"),
            Kind::Other => (C::REFERENCE, ""),
        };
        self.push(&decl.name, kind, detail);
    }
}

/// The token before `token` that is not white space or a comment.
fn previous(token: &SyntaxToken) -> Option<SyntaxToken> {
    let mut token = token.prev_token();
    while token.as_ref().is_some_and(|t| t.kind().is_trivia()) {
        token = token?.prev_token();
    }
    token
}

/// Whether `decl` is an argument of a function or of a task.
fn is_argument(decl: &Decl) -> bool {
    let routine = matches!(decl.region.kind(), K::FUNCTION_DECL | K::TASK_DECL);
    routine && (is_port(decl.kind) || decl.node.kind() == K::PORT)
}

/// A declaration as it is written alone, and the direction and the type
/// it has there.
fn declared(decl: &Decl) -> Formal {
    let statement = match decl.node.kind() {
        K::DECLARATOR => decl.node.parent(),
        _ => Some(decl.node.clone()),
    };
    let text = match statement {
        Some(statement) if is_port(decl.kind) || statement.kind() == K::PORT => {
            port_text(decl, &statement)
        }
        Some(statement) => one(&statement, &decl.node),
        None => decl.name.clone(),
    };
    // Not the `;` of `input [3:0] a;`, as a routine declares it in its
    // body.
    let text = text.trim_end_matches(';').trim_end().to_owned();
    let ty = text
        .rfind(&decl.name)
        .map_or("", |at| text[..at].trim_end());
    Formal {
        name: decl.name.clone(),
        ty: ty.to_owned(),
        text,
    }
}

/// The declarations of `region` itself that `wanted` keeps, in order,
/// each name once.
fn formals_in(scope: &Scope, region: &SyntaxNode, wanted: impl Fn(&Decl) -> bool) -> Vec<Formal> {
    let mut out: Vec<Formal> = Vec::new();
    let own = scope.decls.iter().filter(|d| d.region == *region);
    for decl in own.filter(|d| wanted(d)) {
        match out.iter_mut().find(|f| f.name == decl.name) {
            // `output q` says more than the `q` of the list of a module.
            Some(formal) if matches!(decl.kind, Kind::Port(_)) => *formal = declared(decl),
            Some(_) => {}
            None => out.push(declared(decl)),
        }
    }
    out
}

/// The routine, the procedure or the unit that makes the calls written
/// in `node`.
fn calling(node: &SyntaxNode) -> Option<SyntaxNode> {
    let calls = |n: &SyntaxNode| {
        matches!(n.kind(), K::FUNCTION_DECL | K::TASK_DECL | K::PROCEDURE)
            || scope::is_unit(n.kind())
    };
    node.ancestors().find(calls)
}

/// What makes calls, or is called: a function or a task, an `always` or
/// an `initial` procedure, or a unit.
pub(crate) struct Caller {
    pub name: String,
    /// What it is: `function`, `always_ff`, `module`.
    pub detail: String,
    pub kind: SymbolKind,
    /// The Verilog file it is in, by its index in the project.
    pub file: usize,
    pub range: TextRange,
    /// Its name, or the keyword of a procedure: where a hierarchy item
    /// finds it again.
    pub name_range: TextRange,
}

/// Calls between a routine and another, or a procedure, or a unit.
pub(crate) struct Calls {
    pub other: Caller,
    /// The file the calls are written in.
    pub file: usize,
    /// The name of the routine called, at each call.
    pub ranges: Vec<TextRange>,
}

/// `node`, of `file`, as what makes calls.
fn caller(file: usize, node: &SyntaxNode) -> Option<Caller> {
    let made = |name: String, detail: &str, kind, name_range| Caller {
        name,
        detail: detail.to_owned(),
        kind,
        file,
        range: node.text_range(),
        name_range,
    };
    let named = |detail: &str, kind| {
        let name = scope::name_token(node)?;
        Some(made(scope::ident(&name), detail, kind, name_range(&name)))
    };
    match node.kind() {
        K::FUNCTION_DECL => named("function", SymbolKind::FUNCTION),
        K::TASK_DECL => named("task", SymbolKind::METHOD),
        K::PROCEDURE => {
            let keyword = node.first_token()?;
            let block = node.descendants().find(|n| n.kind() == K::BLOCK_STMT);
            let label = block.and_then(|b| crate::verilog::block_label(&b));
            let name = label.map_or_else(|| keyword.text().to_owned(), |l| scope::ident(&l));
            let range = keyword.text_range();
            Some(made(name, keyword.text(), SymbolKind::EVENT, range))
        }
        K::MODULE_DECL => named("module", SymbolKind::MODULE),
        K::INTERFACE_DECL => named("interface", SymbolKind::INTERFACE),
        K::PROGRAM_DECL => named("program", SymbolKind::MODULE),
        K::PACKAGE_DECL => named("package", SymbolKind::PACKAGE),
        _ => None,
    }
}

/// `calls` with one more, from or to `other`.
fn add_call(calls: &mut Vec<Calls>, other: Caller, file: usize, range: TextRange) {
    let same =
        |c: &&mut Calls| c.other.file == other.file && c.other.name_range == other.name_range;
    match calls.iter_mut().find(same) {
        Some(found) => found.ranges.push(range),
        None => calls.push(Calls {
            other,
            file,
            ranges: vec![range],
        }),
    }
}

/// The call or the instance that a place of a file is in the parentheses
/// of.
struct Around {
    /// The token before the `(`.
    before: SyntaxToken,
    /// The commas between the `(` and the place.
    commas: usize,
    /// The port or the argument named at the place: `.name(`.
    formal: Option<String>,
}

/// The parentheses around `offset` that are not those of an expression
/// or of a named connection.
fn around(root: &SyntaxNode, offset: TextSize) -> Option<Around> {
    let mut token = root.token_at_offset(offset).left_biased()?;
    let (mut depth, mut commas) = (0u32, 0usize);
    let mut formal = None;
    // The token after the one looked at.
    let mut next: Option<SyntaxToken> = None;
    // A list longer than this is not one written by hand.
    for _ in 0..10_000 {
        if token.text_range().start() < offset && !token.kind().is_trivia() {
            match token.kind() {
                K::RPAREN | K::RBRACKET | K::RBRACE => depth += 1,
                K::LPAREN | K::LBRACKET | K::LBRACE if depth > 0 => depth -= 1,
                // In `{a, b}` or `[i]` of a value.
                K::LBRACKET | K::LBRACE => commas = 0,
                K::LPAREN => {
                    let before = previous(&token)?;
                    let listed = |t: SyntaxToken| matches!(t.kind(), K::COMMA | K::LPAREN);
                    let dot = previous(&before).filter(|t| t.kind() == K::DOT);
                    let named = scope::is_ident(before.kind())
                        && dot.and_then(|d| previous(&d)).is_some_and(listed);
                    // What a list follows: a name, `#`, `u [3:0]`, or a
                    // word that has no list to show.
                    let lists = matches!(before.kind(), K::HASH | K::RBRACKET | K::SYSTEM_IDENT)
                        || scope::is_ident(before.kind())
                        || before.kind().is_keyword();
                    if named {
                        // `.name(` of the list around it.
                        formal = Some(scope::ident(&before));
                    } else if lists {
                        return Some(Around {
                            before,
                            commas,
                            formal,
                        });
                    } else {
                        // `(a + b)` of a value: the list is further out.
                        formal = None;
                    }
                    commas = 0;
                }
                K::COMMA if depth == 0 => commas += 1,
                K::SEMI if depth == 0 => return None,
                // `.name` being written.
                K::DOT if depth == 0 && commas == 0 && formal.is_none() => {
                    let listed = |t: SyntaxToken| matches!(t.kind(), K::COMMA | K::LPAREN);
                    let name = next.as_ref().filter(|t| scope::is_ident(t.kind()));
                    if let Some(name) = name
                        && previous(&token).is_some_and(listed)
                    {
                        formal = Some(scope::ident(name));
                    }
                }
                _ => {}
            }
            next = Some(token.clone());
        }
        token = token.prev_token()?;
    }
    None
}

/// A signature, and where each of `formals` is in it.
fn signature(head: &str, formals: &[Formal]) -> (String, Vec<[u32; 2]>) {
    let mut label = format!("{head}(");
    let mut offsets = Vec::new();
    for (i, formal) in formals.iter().enumerate() {
        if i > 0 {
            label.push_str(", ");
        }
        let start = utf16_len(&label);
        label.push_str(&formal.text);
        offsets.push([start, utf16_len(&label)]);
    }
    label.push(')');
    (label, offsets)
}

impl Nav<'_> {
    /// The unit or the VHDL entity that `instantiation` is of.
    fn instantiated(&self, instantiation: &SyntaxNode) -> Option<Symbol> {
        let module = instantiation.first_child()?;
        let module = scope::ref_name(&module).filter(|_| module.kind() == K::NAME_REF)?;
        self.module(&scope::ident(&module), instantiation)
    }

    /// The unit or the VHDL entity whose parameters the `#(` at `hash`
    /// gives values to,
    /// where no instance is written after them yet.
    fn parameterized(&self, hash: &SyntaxToken) -> Option<Symbol> {
        let name = previous(hash).filter(|t| scope::is_ident(t.kind()))?;
        self.module_taking(&scope::ident(&name), &[])
    }

    /// The ports of the unit or of the VHDL entity `symbol` or, with
    /// `parameters`, its parameters, in the order of their declaration.
    fn unit_formals(&self, symbol: &Symbol, parameters: bool) -> Vec<Formal> {
        let world = self.world;
        match symbol {
            &Symbol::Decl(file, range) => {
                let modules = &world.project.verilog[file].modules;
                if let Some(module) = modules.iter().find(|m| m.name_range == range) {
                    let parameter = |p: &summary::Parameter| Formal {
                        name: p.name.clone(),
                        text: p.declaration(),
                        ty: String::new(),
                    };
                    let port = |p: &summary::Port| {
                        let direction = p.direction.map_or("", Direction::as_str);
                        let parts = [direction, p.ty.as_str()];
                        let parts: Vec<&str> =
                            parts.into_iter().filter(|p| !p.is_empty()).collect();
                        Formal {
                            name: p.name.clone(),
                            text: p.declaration(),
                            ty: parts.join(" "),
                        }
                    };
                    return match parameters {
                        true => module.parameters.iter().map(parameter).collect(),
                        false => module.ports.iter().map(port).collect(),
                    };
                }
                // An interface or a program.
                let source = self.file(file);
                let Some(unit) = source.unit(range) else {
                    return Vec::new();
                };
                formals_in(unit.scope(), &unit.node, |decl| match parameters {
                    true => decl.kind == Kind::Param,
                    false => is_port(decl.kind),
                })
            }
            Symbol::Vhdl(entity) => {
                let analysis = &world.analysis;
                let decls = analysis.unit_decls(entity.unit).iter();
                let own = decls.filter(|d| {
                    let wanted = match d.kind {
                        DeclKind::Port { .. } => !parameters,
                        DeclKind::Generic { .. } => parameters,
                        _ => false,
                    };
                    wanted && d.parent == Some(*entity)
                });
                own.map(|d| {
                    let mut ty = match d.kind {
                        DeclKind::Port { mode, .. } => mode.as_str().to_owned(),
                        _ => String::new(),
                    };
                    if let Some(subtype) = d.subtype.and_then(|t| analysis.decl(t)) {
                        ty.push(' ');
                        ty.push_str(&subtype.spelling);
                    }
                    Formal {
                        name: d.spelling.clone(),
                        text: crate::types::param_text(world, d),
                        ty: ty.trim_start().to_owned(),
                    }
                })
                .collect()
            }
            _ => Vec::new(),
        }
    }

    /// The function or the task `symbol` is: its file and its node.
    fn routine(&self, symbol: &Symbol) -> Option<(usize, SyntaxNode)> {
        let &Symbol::Decl(file, range) = symbol else {
            return None;
        };
        let node = self.declared_at(file, range, |_, decl| decl.map(|(_, d)| d.node.clone()))??;
        let routine = matches!(node.kind(), K::FUNCTION_DECL | K::TASK_DECL);
        routine.then_some((file, node))
    }

    /// The arguments of `routine`, a function or a task of `file`.
    fn arguments(&self, file: usize, routine: &SyntaxNode) -> Vec<Formal> {
        let source = self.file(file);
        let unit = source.unit_at(routine.text_range());
        let scope = unit.map_or(&source.scope, Unit::scope);
        formals_in(scope, routine, is_argument)
    }

    /// Whether `symbol` is a modport, or a port that is one of an
    /// interface: `bus_if.master bus`.
    fn through_modport(&self, symbol: &Symbol) -> bool {
        let &Symbol::Decl(file, range) = symbol else {
            return false;
        };
        let found = self.declared_at(file, range, |_, decl| {
            let (scope, decl) = decl?;
            let selects = |d: &Decl| {
                let name = d
                    .data_type
                    .as_ref()?
                    .children()
                    .find(|n| n.kind() == K::NAME_REF)?;
                Some(name.has_child(|k| k == K::DOT))
            };
            let typed = same(scope, decl).any(|d| selects(d) == Some(true));
            Some(decl.kind == Kind::Modport || typed)
        });
        found.flatten() == Some(true)
    }

    /// What `region` of `file`, a unit or a block, declares at its own
    /// level and, for a package, what it exports. With `modport`, not the
    /// modports of an interface: it is seen through one of them.
    fn members(
        &self,
        file: usize,
        region: &SyntaxNode,
        modport: bool,
        depth: u8,
        items: &mut Items,
    ) {
        // Packages that export each other.
        if depth > 8 {
            return;
        }
        let source = self.file(file);
        let unit = source.unit_at(region.text_range());
        let scope = unit.map_or(&source.scope, Unit::scope);
        let own = scope.decls.iter().filter(|d| declared_in(d, region));
        // Not the label of the block itself: `g.g`.
        let labels = |d: &&Decl| d.node.kind() == K::END_LABEL && d.region == *region;
        let kept = |d: &&Decl| d.kind != Kind::Import && !(modport && d.kind == Kind::Modport);
        for decl in own.filter(|d| !labels(d)).filter(kept) {
            items.decl(decl);
        }
        if region.kind() != K::PACKAGE_DECL {
            return;
        }
        // `export q::*;`, `export q::name;`, `export *::*;`
        let exports = region.children().filter(|n| n.kind() == K::PACKAGE_EXPORT);
        for item in exports.flat_map(|e| e.children().filter(|n| n.kind() == K::IMPORT_ITEM)) {
            let mut idents = scope::tokens(&item).filter(|t| scope::is_ident(t.kind()));
            let packages = match idents.next() {
                Some(package) => vec![scope::ident(&package)],
                None => scope.imports.clone(),
            };
            match idents.next() {
                Some(name) => items.push(&scope::ident(&name), CompletionItemKind::REFERENCE, ""),
                None => packages
                    .iter()
                    .for_each(|p| self.package(p, depth + 1, items)),
            }
        }
    }

    /// What the package named `name` gives to those that import it.
    fn package(&self, name: &str, depth: u8, items: &mut Items) {
        let node = self.unit(name).and_then(|(file, range)| {
            let node = self.file(file).unit(range)?.node.clone();
            Some((file, node))
        });
        if let Some((file, node)) = node {
            self.members(file, &node, false, depth, items);
        }
    }

    /// What can follow `dot`, a `.` of `file`: the ports or the
    /// parameters an instance has not connected yet, the arguments of a
    /// call, or what the name before it holds: the signals of an
    /// interface, the members of a `struct`.
    fn after_dot(&self, file: usize, dot: &SyntaxToken, items: &mut Items) -> Option<()> {
        use CompletionItemKind as C;
        let parent = dot.parent()?;
        let list = parent.parent()?;
        // The names a list has given a value to already: not the one
        // being written.
        let given = |kind: K| {
            let named = list.children().filter(|n| n.kind() == kind && *n != parent);
            let names = named.filter_map(|n| Some(scope::ident(&scope::name_token(&n)?)));
            names.collect::<Vec<String>>()
        };
        match (parent.kind(), list.kind()) {
            (K::CONNECTION, K::INSTANCE | K::PARAM_VALUES) => {
                let parameters = list.kind() == K::PARAM_VALUES;
                let instantiation = list.parent().filter(|n| n.kind() == K::INSTANTIATION)?;
                let symbol = self.instantiated(&instantiation)?;
                let vhdl = matches!(symbol, Symbol::Vhdl(_));
                let given = given(K::CONNECTION);
                for formal in self.unit_formals(&symbol, parameters) {
                    let is = |name: &String| match vhdl {
                        true => name.eq_ignore_ascii_case(&formal.name),
                        false => *name == formal.name,
                    };
                    if !given.iter().any(is) {
                        items.push(&formal.name, C::FIELD, &formal.text);
                    }
                }
            }
            (K::NAMED_ARG, K::ARG_LIST) => {
                let call = list.parent().filter(|n| n.kind() == K::CALL_EXPR)?;
                let callee = self.selected_in(file, &call.first_child()?, None)?;
                let (routine_file, routine) = self.routine(&callee)?;
                let given = given(K::NAMED_ARG);
                for formal in self.arguments(routine_file, &routine) {
                    if !given.contains(&formal.name) {
                        items.push(&formal.name, C::VARIABLE, &formal.text);
                    }
                }
            }
            _ => {
                let owner = previous(dot)?;
                if matches!(owner.kind(), K::LPAREN | K::COMMA) {
                    // `sub #(.`, before the instance is written.
                    let root = &self.file(file).root;
                    let list = around(root, dot.text_range().start())?;
                    let hash = Some(list.before).filter(|t| t.kind() == K::HASH)?;
                    for formal in self.unit_formals(&self.parameterized(&hash)?, true) {
                        items.push(&formal.name, C::FIELD, &formal.text);
                    }
                    return Some(());
                }
                let end = owner.text_range().end();
                let mut expr = owner.parent()?;
                let selects = |n: &SyntaxNode| {
                    let kinds = [K::NAME_REF, K::FIELD_EXPR, K::INDEX_EXPR, K::PAREN_EXPR];
                    n.text_range().end() == end && kinds.contains(&n.kind())
                };
                while let Some(outer) = expr.parent().filter(selects) {
                    expr = outer;
                }
                let owner = self.selected_in(file, &expr, None)?;
                if let Some((home, region)) = self.home(&owner, 0) {
                    let modport = self.through_modport(&owner);
                    self.members(home, &region, modport, 0, items);
                } else {
                    let (_, fields) = self.fields(&owner, 0)?;
                    for field in field_names(&fields) {
                        items.push(&scope::ident(&field), C::FIELD, "member");
                    }
                }
            }
        }
        Some(())
    }

    /// The names that can be written at `offset` of `file`: what its
    /// unit and the file declare around it, nearest first, then what
    /// they import and what the file includes.
    fn visible(&self, file: usize, offset: TextSize, items: &mut Items) {
        let source = self.file(file);
        let at = TextRange::empty(offset);
        let unit = source.unit_at(at);
        let around = |d: &&Decl| {
            let label = || label_scope(&d.region).filter(|_| d.node.kind() == K::END_LABEL);
            d.region.text_range().contains_range(at)
                || label().is_some_and(|l| l.text_range().contains_range(at))
        };
        for scope in unit.map(Unit::scope).into_iter().chain([&source.scope]) {
            let mut found: Vec<&Decl> = scope.decls.iter().filter(around).collect();
            found.sort_by_key(|d| d.region.text_range().len());
            // The units are named with those of the project.
            let units = |d: &&&Decl| !scope::is_unit(d.node.kind());
            found.iter().filter(units).for_each(|d| items.decl(d));
        }
        let imports = unit.map(|u| u.scope().imports.as_slice());
        let imports = imports.unwrap_or_default().iter();
        for package in imports.chain(&source.scope.imports) {
            self.package(package, 0, items);
        }
        for &other in &source.included {
            let included = self.file(other);
            let own = included.scope.decls.iter();
            own.filter(|d| d.region == included.root)
                .for_each(|d| items.decl(d));
            for package in &included.scope.imports {
                self.package(package, 0, items);
            }
        }
    }

    /// The units of the project: those of its Verilog files, and its VHDL
    /// entities, which a module can instantiate.
    fn units(&self, items: &mut Items) {
        use CompletionItemKind as C;
        for file in &self.world.project.verilog {
            for (i, unit) in file.summary.units.iter().enumerate() {
                let range = std::ops::Range::<usize>::from(unit.name_range);
                let name = file.text.get(range).unwrap_or_default();
                let (kind, detail) = match unit.kind {
                    _ if i < file.modules.len() => (C::INTERFACE, "module"),
                    vfl_project::UnitKind::Package => (C::MODULE, "package"),
                    _ => (C::INTERFACE, "interface"),
                };
                items.push(ident_text(name), kind, detail);
            }
        }
        for (name, _) in self.entities() {
            items.push(name, C::INTERFACE, "entity");
        }
    }

    /// The VHDL entities of the project: the name of each as written,
    /// and its unit.
    fn entities(&self) -> impl Iterator<Item = (&str, vfl_sema::UnitId)> {
        let analysis = &self.world.analysis;
        // Without VHDL files, the units are the modules and the libraries
        // that come with the tool.
        let units = match analysis.user_files().is_empty() {
            true => &[][..],
            false => analysis.units(),
        };
        units.iter().enumerate().filter_map(|(i, unit)| {
            let file = &analysis.files()[unit.file as usize];
            let entity = unit.kind == DeclKind::Entity && !file.builtin && file.foreign.is_none();
            let name = file
                .text
                .get(std::ops::Range::<usize>::from(unit.name_range))?;
            entity.then_some((name, i as vfl_sema::UnitId))
        })
    }

    /// Writes out the instantiation of the modules and of the entities
    /// whose name starts with `word`, in the items that name them, as
    /// **Insert instantiation** does: for the file at `path`. Whether
    /// there are too many of them to.
    fn instantiations(&self, path: &Path, word: &str, items: &mut [Item]) -> bool {
        let world = self.world;
        let starts = |name: &str| !word.is_empty() && name.starts_with(word);
        let mut found: Vec<(&str, vfl_gen::Module)> = Vec::new();
        let modules = world.project.verilog.iter().flat_map(|f| f.modules.iter());
        for module in modules.filter(|m| starts(&m.name)) {
            if found.len() == INSTANTIATIONS {
                return true;
            }
            found.push((&module.name, vfl_gen::Module::from_summary(module)));
        }
        for (name, unit) in self.entities().filter(|(name, _)| starts(name)) {
            if found.len() == INSTANTIATIONS {
                return true;
            }
            let entity = Symbol::Vhdl(DeclId { unit, index: 0 });
            let names = |parameters| {
                let formals = self.unit_formals(&entity, parameters);
                formals.into_iter().map(|f| f.name)
            };
            let module = vfl_gen::Module {
                name: name.to_owned(),
                parameters: names(true)
                    .map(|name| vfl_gen::Parameter {
                        name,
                        ty: String::new(),
                        default: None,
                        local: false,
                        todo: None,
                    })
                    .collect(),
                ports: names(false)
                    .map(|name| vfl_gen::ModulePort {
                        name,
                        direction: None,
                        ty: vfl_gen::PortType::Bits(String::new()),
                        unpacked: String::new(),
                        default: None,
                        todo: None,
                    })
                    .collect(),
                imports: Vec::new(),
                notes: Vec::new(),
            };
            found.push((name, module));
        }
        let config = world.config_of(path);
        let sv = vfl_gen::is_sv(config, path);
        for (name, module) in found {
            let unit = |i: &&mut Item| i.label == name && i.kind == CompletionItemKind::INTERFACE;
            if let Some(item) = items.iter_mut().find(unit) {
                let text = vfl_gen::verilog_instance(&module, config, sv).ok();
                item.insert = text.map(|t| t.trim_end().to_owned());
            }
        }
        word.is_empty()
    }

    /// The hints of the instances and of the calls under `node`, of
    /// `file`, that are within `range`.
    fn hints(
        &self,
        file: usize,
        node: &SyntaxNode,
        range: TextRange,
        config: InlayHintsConfig,
        out: &mut Vec<Hint>,
    ) {
        for child in node.children() {
            let r = child.text_range();
            if r.end() < range.start() {
                continue;
            }
            if r.start() > range.end() {
                break;
            }
            match child.kind() {
                K::INSTANTIATION if config.ports || config.generics || config.port_types => {
                    self.instance_hints(&child, range, config, out);
                }
                K::CALL_EXPR if config.parameters => {
                    self.call_hints(file, &child, range, out);
                }
                _ => {}
            }
            self.hints(file, &child, range, config, out);
        }
    }

    fn instance_hints(
        &self,
        instantiation: &SyntaxNode,
        range: TextRange,
        config: InlayHintsConfig,
        out: &mut Vec<Hint>,
    ) {
        let Some(symbol) = self.instantiated(instantiation) else {
            return;
        };
        let vhdl = matches!(symbol, Symbol::Vhdl(_));
        for list in instantiation.children() {
            let parameters = match list.kind() {
                K::PARAM_VALUES => true,
                K::INSTANCE => false,
                _ => continue,
            };
            let wanted = match parameters {
                true => config.generics,
                false => config.ports || config.port_types,
            };
            if !wanted {
                continue;
            }
            let formals = self.unit_formals(&symbol, parameters);
            let connections = list.children().filter(|n| n.kind() == K::CONNECTION);
            for (i, connection) in connections.enumerate() {
                let Some(first) = connection.first_token() else {
                    continue;
                };
                let named = matches!(first.kind(), K::DOT | K::DOT_STAR);
                let formal = match named {
                    false => formals.get(i),
                    true => scope::name_token(&connection).and_then(|name| {
                        let name = scope::ident(&name);
                        formals.iter().find(|f| match vhdl {
                            true => f.name.eq_ignore_ascii_case(&name),
                            false => f.name == name,
                        })
                    }),
                };
                let Some(formal) = formal else {
                    continue;
                };
                let (start, end) = (
                    connection.text_range().start(),
                    connection.text_range().end(),
                );
                let names = parameters || config.ports;
                if !named
                    && names
                    && range.contains_inclusive(start)
                    && connection.text() != *formal.name
                {
                    out.push(Hint {
                        offset: start,
                        label: format!("{}:", formal.name),
                        parameter: true,
                    });
                }
                let typed = !parameters && config.port_types && !formal.ty.is_empty();
                if typed && range.contains_inclusive(end) {
                    out.push(Hint {
                        offset: end,
                        label: format!(": {}", formal.ty),
                        parameter: false,
                    });
                }
            }
        }
    }

    fn call_hints(&self, file: usize, call: &SyntaxNode, range: TextRange, out: &mut Vec<Hint>) {
        let arguments = call.children().find(|n| n.kind() == K::ARG_LIST);
        let Some(arguments) = arguments.filter(|a| a.first_child().is_some()) else {
            return;
        };
        let callee = call.first_child().filter(|c| *c != arguments);
        let routine = callee
            .and_then(|c| self.selected_in(file, &c, None))
            .and_then(|symbol| self.routine(&symbol));
        let Some((routine_file, routine)) = routine else {
            return;
        };
        let formals = self.arguments(routine_file, &routine);
        let positional = arguments
            .children()
            .take_while(|a| a.kind() != K::NAMED_ARG);
        for (argument, formal) in positional.zip(&formals) {
            let start = argument.text_range().start();
            if range.contains_inclusive(start) && argument.text() != *formal.name {
                out.push(Hint {
                    offset: start,
                    label: format!("{}:", formal.name),
                    parameter: true,
                });
            }
        }
    }

    /// What is named where a hierarchy item says: a function or a task,
    /// a procedure by its keyword, or a unit; with its node.
    fn anchored(&self, file: usize, offset: TextSize) -> Option<(Caller, SyntaxNode)> {
        let source = self.file(file);
        let token = source.root.token_at_offset(offset).right_biased()?;
        let parent = token.parent()?;
        let node = if !scope::is_ident(token.kind()) {
            parent.ancestors().find(|n| n.kind() == K::PROCEDURE)?
        } else if let Some(unit) = source.unit(token.text_range()) {
            unit.node.clone()
        } else {
            let (home, routine) = self.routine(&self.resolve(file, &token)?)?;
            (home == file).then_some(routine)?
        };
        let found = caller(file, &node)?;
        (found.name_range.start() == token.text_range().start()).then_some((found, node))
    }
}

/// Whether `token`, which names a routine, calls it. `inside` says that
/// it is in the routine itself: the name of a function is also the value
/// it returns.
fn is_call(token: &SyntaxToken, inside: bool) -> bool {
    let Some(name) = token.parent() else {
        return false;
    };
    let called = name.parent().is_some_and(|p| p.kind() == K::CALL_EXPR);
    name.kind() != K::END_LABEL && (called || !inside)
}

/// The Verilog file at `path` that gets editor features, as [`open`]
/// gives it, with the word that ends at `offset` in it.
pub(crate) fn completion_at(world: &World, path: &Path, offset: TextSize) -> Option<Completions> {
    use CompletionItemKind as C;
    let (nav, file) = open(world, path)?;
    let source = nav.file(file);
    let verilog = &world.project.verilog[file];
    let before = verilog.text.get(..usize::from(offset))?;
    let start = before.trim_end_matches(is_word).len();
    let (head, word) = before.split_at(start);
    let start = TextSize::from(start as u32);
    let mut items = Items::default();
    let mut incomplete = false;
    if word.starts_with('$') {
        for name in SYSTEM {
            items.push(name, C::FUNCTION, "system task or function");
        }
    } else if head.ends_with('`') {
        let included = source.included.iter().map(|&i| &world.project.verilog[i]);
        for other in [verilog].into_iter().chain(included) {
            for name in other.parse.defined_macros() {
                items.push(name, C::CONSTANT, "macro");
            }
        }
        for directive in DIRECTIVES {
            items.push(directive, C::KEYWORD, "");
        }
    } else if let Some(package) = head.strip_suffix("::") {
        let name = &package[package.trim_end_matches(is_word).len()..];
        nav.package(name, 0, &mut items);
    } else if head.ends_with('.') {
        let dot = source.root.token_at_offset(start - TextSize::from(1));
        if let Some(dot) = dot.right_biased().filter(|t| t.kind() == K::DOT) {
            nav.after_dot(file, &dot, &mut items);
        }
    } else {
        nav.visible(file, start, &mut items);
        nav.units(&mut items);
        let standard = world.verilog_standard(path).unwrap_or_default();
        for keyword in K::keywords(standard) {
            items.push(keyword, C::KEYWORD, "");
        }
        // Where a module can be instantiated: after an item of a module
        // or of a generate block.
        let at = source.root.token_at_offset(start).right_biased();
        let token = at.as_ref().and_then(|t| {
            // At the end of the file, the last token is the one before.
            let last = t.text_range().end() <= start && !t.kind().is_trivia();
            if last { Some(t.clone()) } else { previous(t) }
        });
        let ends_item = token.as_ref().is_some_and(|t| {
            let label = || {
                t.parent()
                    .is_some_and(|p| matches!(p.kind(), K::LABEL | K::END_LABEL))
            };
            let ends = [
                K::SEMI,
                K::BEGIN_KW,
                K::END_KW,
                K::GENERATE_KW,
                K::ENDGENERATE_KW,
                K::ENDFUNCTION_KW,
                K::ENDTASK_KW,
                K::ELSE_KW,
            ];
            ends.contains(&t.kind()) || label()
        });
        let of_module = at.and_then(|t| t.parent()).is_some_and(|parent| {
            let region = calling(&parent);
            let kinds = [K::MODULE_DECL, K::INTERFACE_DECL];
            region.is_some_and(|r| kinds.contains(&r.kind()))
        });
        if ends_item && of_module {
            incomplete = nav.instantiations(path, word, &mut items.items);
        }
    }
    Some(Completions {
        start,
        items: items.items,
        incomplete,
    })
}

/// The signature of the instance or of the call that `offset` of the
/// Verilog file at `path` is in the parentheses of: the ports or the
/// parameters of the module, or of the VHDL entity, or the arguments of
/// the function or the task.
pub(crate) fn signature_help_at(
    world: &World,
    path: &Path,
    offset: TextSize,
) -> Option<SignatureHelp> {
    let (nav, file) = open(world, path)?;
    let source = nav.file(file);
    let call = around(&source.root, offset)?;
    let of_instance = |token: &SyntaxToken, list: K| {
        let list = token
            .parent_ancestors()
            .take(2)
            .find(|n| n.kind() == list)?;
        let instantiation = list.parent().filter(|n| n.kind() == K::INSTANTIATION)?;
        nav.instantiated(&instantiation)
    };
    // `sub #(`, `sub u (`, `sub u [3:0] (`
    let parameters = call.before.kind() == K::HASH;
    let instance = match call.before.kind() {
        K::HASH => {
            let written = of_instance(&call.before, K::PARAM_VALUES);
            written.or_else(|| nav.parameterized(&call.before))
        }
        K::RBRACKET | K::IDENT | K::ESC_IDENT => of_instance(&call.before, K::INSTANCE),
        _ => None,
    };
    let (label, offsets, names, vhdl) = if let Some(symbol) = instance {
        let formals = nav.unit_formals(&symbol, parameters);
        let names: Vec<String> = formals.iter().map(|f| f.name.clone()).collect();
        match &symbol {
            Symbol::Vhdl(entity) => {
                let decl = world.analysis.decl(*entity)?;
                let (label, offsets) = crate::types::signature(world, decl, Some(!parameters));
                (label, offsets, names, true)
            }
            &Symbol::Decl(unit_file, range) => {
                let unit = nav.file(unit_file);
                let unit = unit.unit(range)?;
                let hash = if parameters { "#" } else { "" };
                let head = format!("{} {} {hash}", unit.word(), unit.named());
                let (label, offsets) = signature(&head, &formals);
                (label, offsets, names, false)
            }
            _ => return None,
        }
    } else {
        let name = Some(&call.before).filter(|t| scope::is_ident(t.kind()))?;
        let (_, symbol) = nav.hit(file, name.text_range().start())?;
        let (routine_file, routine) = nav.routine(&symbol)?;
        let formals = nav.arguments(routine_file, &routine);
        let word = match routine.kind() {
            K::FUNCTION_DECL => "function",
            _ => "task",
        };
        let returned = routine.children().find(|n| n.kind() == K::DATA_TYPE);
        let returned = returned.map(|t| format!("{} ", summary::collapsed(&t)));
        let name = scope::ident(&scope::name_token(&routine)?);
        let head = format!("{word} {}{name}", returned.unwrap_or_default());
        let (label, offsets) = signature(&head, &formals);
        let names = formals.into_iter().map(|f| f.name).collect();
        (label, offsets, names, false)
    };
    let parameter = match &call.formal {
        Some(formal) => names.iter().position(|n| match vhdl {
            true => n.eq_ignore_ascii_case(formal),
            false => n == formal,
        }),
        None => Some(call.commas).filter(|&i| i < names.len()),
    };
    let active_parameter = Some(parameter.unwrap_or(names.len()) as u32);
    let parameters = offsets.into_iter().map(|o| ParameterInformation {
        label: ParameterLabel::LabelOffsets(o),
        documentation: None,
    });
    Some(SignatureHelp {
        signatures: vec![SignatureInformation {
            label,
            documentation: None,
            parameters: Some(parameters.collect()),
            active_parameter,
        }],
        active_signature: Some(0),
        active_parameter,
    })
}

/// The hints of the Verilog file at `path` within `range`: the port, the
/// parameter or the argument before each value given by position and,
/// when asked for, the direction and the type of the port after each
/// connection.
pub(crate) fn hints(
    world: &World,
    path: &Path,
    range: TextRange,
    config: InlayHintsConfig,
) -> Vec<Hint> {
    let mut out = Vec::new();
    let wanted = config.ports || config.generics || config.parameters || config.port_types;
    if let Some((nav, file)) = open(world, path).filter(|_| wanted) {
        nav.hints(file, &nav.file(file).root, range, config, &mut out);
    }
    out
}

/// The modules and the VHDL entities named at `offset` of the Verilog
/// file at `path`, where one is declared or instantiated, as the analysis
/// has them: the nodes of the instance tree.
pub(crate) fn units_at(world: &World, path: &Path, offset: TextSize) -> Vec<DeclId> {
    let found = open(world, path).and_then(|(nav, file)| {
        let (_, symbol) = nav.hit(file, offset)?;
        let entity = |id: &DeclId| {
            let decl = world.analysis.decl(*id);
            decl.is_some_and(|d| d.kind == DeclKind::Entity)
        };
        Some(match symbol {
            Symbol::Vhdl(id) => vec![id].into_iter().filter(entity).collect(),
            Symbol::Decl(unit_file, range) => {
                nav.file(unit_file).unit(range)?;
                let ids = nav.vhdl_ids(unit_file, range);
                ids.into_iter().filter(entity).collect()
            }
            _ => Vec::new(),
        })
    });
    found.unwrap_or_default()
}

/// The function or the task named at `offset` of the Verilog file at
/// `path`.
pub(crate) fn routine_at(world: &World, path: &Path, offset: TextSize) -> Option<Caller> {
    let (nav, file) = open(world, path)?;
    let (_, symbol) = nav.hit(file, offset)?;
    let (routine_file, routine) = nav.routine(&symbol)?;
    caller(routine_file, &routine)
}

/// What calls the function or the task whose name starts at `offset` of
/// the Verilog file at `path`: the routines, the procedures and the units
/// of the project, with the calls of each.
pub(crate) fn incoming_calls(world: &World, path: &Path, offset: TextSize) -> Vec<Calls> {
    let mut out = Vec::new();
    let found = open(world, path).and_then(|(nav, file)| {
        let (_, node) = nav.anchored(file, offset)?;
        let name = scope::name_token(&node)?;
        let symbol = nav.resolve(file, &name)?;
        nav.routine(&symbol)?;
        Some((nav, symbol, node))
    });
    let Some((nav, symbol, routine)) = found else {
        return out;
    };
    for occurrence in nav.occurrences(&symbol, None) {
        let source = nav.file(occurrence.file);
        let token = source.root.token_at_offset(occurrence.range.start());
        let Some(token) = token.right_biased().filter(|_| !occurrence.declaration) else {
            continue;
        };
        let from = token.parent().and_then(|p| calling(&p));
        let inside = from.as_ref() == Some(&routine);
        if let Some(from) = from.and_then(|n| caller(occurrence.file, &n))
            && is_call(&token, inside)
        {
            add_call(&mut out, from, occurrence.file, occurrence.range);
        }
    }
    out
}

/// The functions and the tasks that are called by what is named at
/// `offset` of the Verilog file at `path`: a routine, a procedure (by its
/// keyword) or a unit, outside its routines and procedures.
pub(crate) fn outgoing_calls(world: &World, path: &Path, offset: TextSize) -> Vec<Calls> {
    let mut out = Vec::new();
    let found = open(world, path).and_then(|(nav, file)| {
        let (_, node) = nav.anchored(file, offset)?;
        Some((nav, file, node))
    });
    let Some((nav, file, from)) = found else {
        return out;
    };
    let tokens = from
        .descendants_with_tokens()
        .filter_map(|e| e.into_token());
    for token in tokens.filter(|t| scope::is_ident(t.kind())) {
        let name = token.parent().filter(|p| {
            // A call is made by the innermost that holds it.
            matches!(p.kind(), K::NAME_REF | K::FIELD_EXPR) && calling(p).as_ref() == Some(&from)
        });
        let routine = name
            .and_then(|_| nav.resolve(file, &token))
            .and_then(|symbol| nav.routine(&symbol));
        if let Some((routine_file, routine)) = routine
            && is_call(&token, routine == from)
            && let Some(to) = caller(routine_file, &routine)
        {
            add_call(&mut out, to, file, name_range(&token));
        }
    }
    out
}
