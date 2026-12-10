//! Declarations and uses: names nothing declares, implicit nets, names
//! declared twice, signals never used, read or driven, and naming
//! conventions.

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_sema::{Edit, Fix, codes};
use vfl_syntax::green_walk::descendants_where;
use vfl_verilog_syntax::summary::Direction;
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, TextRange, TextSize};

use super::scope::{self, Access, Decl, Kind, Use, ident, is_unit, ref_name};
use super::{Unit, instances, members};
use crate::Finding;
use crate::naming::Convention;

pub fn check(unit: &mut Unit, enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    let visible = Visible::new(unit);
    if enabled("verilog/unchecked-names") {
        unchecked(unit, &visible, out);
    }
    implicit_nets(unit, &visible, enabled, out);
    if enabled(codes::UNRESOLVED_NAME) {
        unresolved(unit, &visible, out);
    }
    members::check(unit, &visible, enabled, out);
    if enabled(codes::DUPLICATE_DECLARATION) {
        duplicates(unit, out);
    }
    usage(unit, enabled, out);
    if !unit.ctx.conventions.is_empty() {
        naming(unit, out);
    }
}

/// Whether the unit sees a declaration of `name` beyond its own: from the
/// compilation unit, a package, an included file or another unit.
pub struct Visible {
    file: FxHashSet<String>,
    /// What the file declares outside its units.
    pub scope: scope::Scope,
    /// Some names may come from where the rules cannot see.
    pub open: bool,
    /// The first package the unit imports and the first file it includes
    /// that the project does not have.
    package: Option<String>,
    include: Option<String>,
}

impl Visible {
    fn new(unit: &Unit) -> Visible {
        let project = unit.ctx.project;
        let mut file = FxHashSet::default();
        let mut open = unit.scope.open;
        let mut package = None;
        let mut include = None;
        let file_scope = scope::Scope::collect(unit.ctx.root);
        file.extend(file_scope.decls.iter().map(|d| d.name.clone()));
        file.extend(file_scope.hidden.iter().cloned());
        for name in file_scope.imports.iter().chain(&unit.scope.imports) {
            match project.packages.get(name) {
                Some(names) => file.extend(names.iter().cloned()),
                None => {
                    open = true;
                    package.get_or_insert_with(|| name.clone());
                }
            }
        }
        for name in unit.ctx.includes {
            match project.include(name) {
                Some(exports) => file.extend(exports.names.iter().cloned()),
                None => {
                    open = true;
                    include.get_or_insert_with(|| name.clone());
                }
            }
        }
        Visible {
            file,
            scope: file_scope,
            open,
            package,
            include,
        }
    }

    fn declared(&self, unit: &Unit, name: &str) -> bool {
        let project = unit.ctx.project;
        unit.scope.by_name.contains_key(name)
            || unit.scope.hidden.contains(name)
            || unit.implicit.contains(name)
            || self.file.contains(name)
            || project.globals.contains(name)
            || project.units.contains(name)
    }
}

/// Says why the names of the unit are not checked, where the cause is.
fn unchecked(unit: &Unit, visible: &Visible, out: &mut Vec<Finding>) {
    if !visible.open {
        return;
    }
    let root = unit.ctx.root;
    let tokens = |node: &SyntaxNode| {
        node.descendants_with_tokens()
            .filter_map(|e| e.into_token())
    };
    // A macro where a declaration goes, a package, then a file.
    let item = unit.node.descendants().find(|n| {
        n.kind() == K::MACRO_ITEM
            && (n.parent()).is_some_and(|p| is_unit(p.kind()) || p.kind() == K::GENERATE_BLOCK)
    });
    let cause = if let Some(token) = item.as_ref().and_then(|n| n.first_token()) {
        let name = token.text().trim_start_matches('`');
        let undefined = (unit.ctx.parse.undefined_macros().iter()).any(|(n, _)| n == name);
        let why = if undefined {
            "is not defined"
        } else {
            "is not expanded"
        };
        let what = format!("the macro `{name}` {why}, and it may declare names");
        Some((token.text_range(), what))
    } else if let Some(package) = &visible.package {
        let import = tokens(root).find(|t| {
            t.text() == package && t.parent().is_some_and(|p| p.kind() == K::IMPORT_ITEM)
        });
        let what = format!("no file of the project declares the package `{package}`");
        import.map(|t| (t.text_range(), what))
    } else if let Some(include) = &visible.include {
        let directive = tokens(root).find(|t| {
            t.kind() == K::DIRECTIVE
                && t.text().starts_with("`include")
                && t.text().contains(include.as_str())
        });
        let what = format!("no file of the project is the included file `{include}`");
        directive.map(|t| (t.text_range(), what))
    } else {
        None
    };
    let Some(name) = scope::name_token(&unit.node) else {
        return;
    };
    // A file included by an included file is reported at the unit.
    let (range, what) = cause.unwrap_or_else(|| {
        let include = visible.include.as_deref().unwrap_or_default();
        let what = format!("no file of the project is the included file `{include}`");
        (name.text_range(), what)
    });
    out.push(Finding::new(
        "verilog/unchecked-names",
        range,
        format!("the names of `{}` are not checked: {what}", name.text()),
    ));
}

/// Names nothing declares where they declare an implicit net: connected
/// to a port, or the target of a continuous assignment.
fn implicit_nets(
    unit: &mut Unit,
    visible: &Visible,
    enabled: &impl Fn(&str) -> bool,
    out: &mut Vec<Finding>,
) {
    if unit.nettype_none {
        return;
    }
    let mut found: Vec<(String, TextRange)> = Vec::new();
    {
        if visible.open {
            return;
        }
        for u in &unit.uses {
            if !u.checked
                || visible.declared(unit, &u.name)
                || found.iter().any(|(n, _)| *n == u.name)
            {
                continue;
            }
            let Some(parent) = u.node.parent() else {
                continue;
            };
            let declares = match parent.kind() {
                K::CONNECTION => parent.parent().is_some_and(|p| p.kind() == K::INSTANCE),
                K::ASSIGN_EXPR => {
                    parent.first_child().as_ref() == Some(&u.node)
                        && parent
                            .parent()
                            .is_some_and(|p| p.kind() == K::CONTINUOUS_ASSIGN)
                }
                _ => false,
            };
            if declares {
                found.push((u.name.clone(), u.range));
            }
        }
    }
    for (name, range) in found {
        if enabled("verilog/implicit-net") {
            out.push(Finding::new(
                "verilog/implicit-net",
                range,
                format!("`{name}` is not declared, so it is an implicit 1-bit wire"),
            ));
        }
        unit.implicit.insert(name);
    }
}

fn unresolved(unit: &Unit, visible: &Visible, out: &mut Vec<Finding>) {
    if visible.open {
        return;
    }
    for u in &unit.uses {
        // A SystemVerilog keyword in a Verilog file (`assert` for a tool
        // that knows it) is not a name the file forgot to declare.
        let keyword = K::keyword(&u.name, vfl_verilog_syntax::Standard::Sv2023).is_some();
        let iterator = is_iterator(u);
        // `randomize(x)` with no scope is `std::randomize` (1800-2017 18.12).
        let std =
            u.name == "randomize" && u.node.parent().is_some_and(|p| p.kind() == K::CALL_EXPR);
        // `u_dut.q`: a name that starts with an instance of the project
        // is looked up through the modules above this one (1800-2017 23.8).
        let upward = || {
            unit.ctx.project.instances.contains(&u.name)
                && (u.node.parent()).is_some_and(|p| {
                    p.kind() == K::FIELD_EXPR && p.first_child().as_ref() == Some(&u.node)
                })
        };
        if u.checked
            && !keyword
            && !iterator
            && !std
            && !visible.declared(unit, &u.name)
            && !upward()
        {
            out.push(Finding::new(
                codes::UNRESOLVED_NAME,
                u.range,
                format!("`{}` is not declared", u.name),
            ));
        }
    }
}

/// Whether a use is the iterator of an array method: `item` in
/// `a.find with (item > 0)`, or the name the call gives it, in
/// `a.find(x) with (x > 0)` (1800-2017 7.12).
fn is_iterator(u: &Use) -> bool {
    let has = |node: &SyntaxNode, kind| node.children().find(|c| c.kind() == kind);
    // `a.find(x)`: what the call names its iterator.
    let named = |call: &SyntaxNode| {
        let args = has(call, K::ARG_LIST)?;
        let mut names = args.children();
        let name = names.next().filter(|n| n.kind() == K::NAME_REF)?;
        names.next().is_none().then(|| ref_name(&name))?
    };
    // The name where the call gives it.
    let call = u
        .node
        .parent()
        .filter(|p| p.kind() == K::ARG_LIST)
        .and_then(|p| p.parent());
    if let Some(call) = call {
        let with = has(&call, K::WITH_CLAUSE).is_some()
            || call
                .next_sibling()
                .is_some_and(|n| n.kind() == K::WITH_CLAUSE);
        if with && named(&call).is_some_and(|t| t.text_range() == u.range) {
            return true;
        }
    }
    u.node
        .ancestors()
        .filter(|a| a.kind() == K::WITH_CLAUSE)
        .any(|with| {
            // The clause follows a call with arguments, and is in one
            // without.
            let call = with
                .prev_sibling()
                .or_else(|| with.parent())
                .filter(|c| c.kind() == K::CALL_EXPR);
            match call.as_ref().and_then(named) {
                Some(name) => ident(&name) == u.name,
                None => u.name == "item",
            }
        })
}

fn duplicates(unit: &Unit, out: &mut Vec<Finding>) {
    let mut groups: FxHashMap<(&SyntaxNode, &str), Vec<&Decl>> = FxHashMap::default();
    for decl in &unit.scope.decls {
        if matches!(
            decl.kind,
            Kind::Label | Kind::Other | Kind::Import | Kind::HeaderPort
        ) {
            continue;
        }
        groups
            .entry((&decl.region, decl.name.as_str()))
            .or_default()
            .push(decl);
    }
    let mut found: Vec<(&Decl, &Decl)> = Vec::new();
    for decls in groups.values_mut().filter(|d| d.len() > 1) {
        decls.sort_by_key(|d| d.range.start());
        // `output q; reg q;`: a port declared again with its type.
        let port_decl =
            |d: &Decl| matches!(d.kind, Kind::Port(_)) && d.node.kind() == K::DECLARATOR;
        let data = |d: &Decl| matches!(d.kind, Kind::Net | Kind::Var);
        let redeclared =
            (port_decl(decls[0]) && data(decls[1])) || (data(decls[0]) && port_decl(decls[1]));
        let skip = if redeclared { 2 } else { 1 };
        for decl in &decls[skip..] {
            if !exclusive(&decls[0].node, &decl.node) {
                found.push((decls[0], decl));
            }
        }
    }
    found.sort_by_key(|(_, d)| d.range.start());
    for (first, decl) in found {
        out.push(Finding::new(
            codes::DUPLICATE_DECLARATION,
            decl.range,
            format!(
                "`{}` is already declared at line {}",
                decl.name,
                unit.ctx.line(first.range.start())
            ),
        ));
    }
}

/// Whether two nodes are in different alternatives of an `if` or `case`
/// generate, which never coexist: `if (A) m u (); else n u ();`.
pub fn exclusive(a: &SyntaxNode, b: &SyntaxNode) -> bool {
    a.ancestors()
        .filter(|g| matches!(g.kind(), K::GENERATE_IF | K::GENERATE_CASE))
        .any(|g| {
            let branch = |n: &SyntaxNode| {
                n.ancestors()
                    .take_while(|x| *x != g)
                    .last()
                    .filter(|x| x.parent().as_ref() == Some(&g))
            };
            g.text_range().contains_range(b.text_range())
                && matches!((branch(a), branch(b)), (Some(x), Some(y)) if x != y)
        })
}

#[derive(Default, Clone, Copy)]
struct Usage {
    reads: bool,
    writes: bool,
}

fn usage(unit: &Unit, enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    let rules = [
        codes::UNUSED_SIGNAL,
        codes::UNREAD_SIGNAL,
        codes::UNDRIVEN_SIGNAL,
        codes::UNUSED_PORT,
        codes::UNUSED_GENERIC,
        codes::UNUSED_CONSTANT,
        codes::UNUSED_VARIABLE,
        codes::UNUSED_SUBPROGRAM,
        codes::UNUSED_USE,
        UNUSED_TYPE,
    ];
    if unit.node.kind() == K::PACKAGE_DECL && enabled(codes::UNUSED_SUBPROGRAM) {
        public_routines(unit, out);
    }
    if !rules.iter().any(|r| enabled(r))
        || matches!(unit.node.kind(), K::INTERFACE_DECL | K::PACKAGE_DECL)
    {
        return;
    }
    // Code included into the unit may use anything.
    let includes = unit
        .node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == K::DIRECTIVE && t.text().starts_with("`include"));
    if includes {
        return;
    }
    let mut usage: FxHashMap<&str, Usage> = FxHashMap::default();
    let mut all = false;
    for u in &unit.uses {
        let entry = usage.entry(u.name.as_str()).or_default();
        entry.reads |= u.access.reads();
        entry.writes |= u.access.writes();
    }
    for name in &unit.scope.hidden {
        usage.insert(
            name.as_str(),
            Usage {
                reads: true,
                writes: true,
            },
        );
    }
    // `.*` and `.name` connect ports to signals of the same name.
    for connection in descendants_where(&unit.node, |k| k == K::CONNECTION) {
        if scope::has_token(&connection, K::DOT_STAR) {
            match instances::wildcard_ports(unit.ctx.project, &connection) {
                Some(ports) => {
                    for (name, access) in ports {
                        if let Some(decl) = unit.decl(name) {
                            let entry = usage.entry(decl.name.as_str()).or_default();
                            entry.reads |= access.reads();
                            entry.writes |= access.writes();
                        }
                    }
                }
                None => all = true,
            }
        } else if scope::has_token(&connection, K::DOT)
            && !scope::has_token(&connection, K::LPAREN)
            && let Some(name) = scope::name_token(&connection)
        {
            let access =
                instances::port_access(unit.ctx.project, &connection).unwrap_or(Access::Both);
            if let Some(decl) = unit.decl(&scope::ident(&name)) {
                let entry = usage.entry(decl.name.as_str()).or_default();
                entry.reads |= access.reads();
                entry.writes |= access.writes();
            }
        }
    }
    if all {
        return;
    }
    if enabled(codes::UNUSED_USE) && !unit.scope.open {
        unused_imports(unit, &usage, out);
    }
    let names: FxHashSet<&str> = unit.scope.decls.iter().map(|d| d.name.as_str()).collect();
    let mut reported: FxHashSet<&str> = FxHashSet::default();
    for decl in &unit.scope.decls {
        // `unused_x = x;` marks a signal left unused on purpose, as
        // Verilator's `--unused-regexp` does.
        if decl.region != unit.node
            || !names.contains(decl.name.as_str())
            || decl.name.to_ascii_lowercase().contains("unused")
        {
            continue;
        }
        let used = usage.get(decl.name.as_str()).copied().unwrap_or_default();
        let port = unit.scope.named(&decl.name).find_map(|d| match d.kind {
            Kind::Port(dir) => Some(dir),
            _ => None,
        });
        let initialized = unit.scope.named(&decl.name).any(|d| d.init);
        let finding = match (decl.kind, port) {
            (Kind::Net | Kind::Var, None) => {
                // A net with a constant value, or a pulled one.
                let constant = matches!(
                    decl.net_keyword(),
                    Some(K::SUPPLY0_KW | K::SUPPLY1_KW | K::TRI0_KW | K::TRI1_KW)
                );
                if !used.reads && !used.writes && !initialized {
                    let fix = removal(unit, decl);
                    Some((
                        codes::UNUSED_SIGNAL,
                        format!("signal `{}` is never used", decl.name),
                        fix,
                    ))
                } else if !used.reads {
                    Some((
                        codes::UNREAD_SIGNAL,
                        format!("signal `{}` is assigned but never read", decl.name),
                        None,
                    ))
                } else if !used.writes && !initialized && !constant {
                    Some((
                        codes::UNDRIVEN_SIGNAL,
                        format!("signal `{}` is read but never assigned", decl.name),
                        None,
                    ))
                } else {
                    None
                }
            }
            (Kind::Port(Some(Direction::Output)), _) if !used.writes && !initialized => Some((
                codes::UNDRIVEN_SIGNAL,
                format!("output port `{}` is never assigned", decl.name),
                None,
            )),
            (Kind::Port(Some(Direction::Input)), _) if !used.reads => Some((
                codes::UNUSED_PORT,
                format!("port `{}` is never used", decl.name),
                None,
            )),
            (Kind::Param, _) if !used.reads => Some((
                codes::UNUSED_GENERIC,
                format!("parameter `{}` is never used", decl.name),
                None,
            )),
            // A macro that is not expanded may use any of these.
            _ if unit.scope.open => None,
            (Kind::LocalParam, _) if !used.reads => Some((
                codes::UNUSED_CONSTANT,
                format!("`localparam` `{}` is never used", decl.name),
                removal(unit, decl),
            )),
            (Kind::Genvar, _) if !used.reads && !used.writes => Some((
                codes::UNUSED_VARIABLE,
                format!("genvar `{}` is never used", decl.name),
                None,
            )),
            (Kind::Function | Kind::Task, _) if !used.reads => {
                let what = if decl.kind == Kind::Task {
                    "task"
                } else {
                    "function"
                };
                Some((
                    codes::UNUSED_SUBPROGRAM,
                    format!("{what} `{}` is never called", decl.name),
                    whole_removal(unit, decl, &[K::FUNCTION_DECL, K::TASK_DECL]),
                ))
            }
            // The names of an enumeration are used without its type.
            (Kind::Type, _) if !used.reads => {
                let members = (decl.data_type.iter())
                    .flat_map(|t| t.descendants())
                    .filter(|n| n.kind() == K::ENUM_MEMBER)
                    .flat_map(|m| scope::enum_names(&m))
                    .any(|name| usage.contains_key(name.as_str()));
                (!members).then(|| {
                    (
                        UNUSED_TYPE,
                        format!("type `{}` is never used", decl.name),
                        whole_removal(unit, decl, &[K::TYPEDEF_DECL]),
                    )
                })
            }
            _ => None,
        };
        if let Some((rule, message, fix)) = finding
            && enabled(rule)
            && reported.insert(decl.name.as_str())
        {
            let mut finding = Finding::new(rule, decl.range, message);
            finding.fix = fix;
            out.push(finding);
        }
    }
}

/// The functions and tasks of a package that no file of the project
/// calls: with the `public` option of `sema/unused-subprogram`, as the
/// subprograms of VHDL packages.
fn public_routines(unit: &Unit, out: &mut Vec<Finding>) {
    let lint = unit.ctx.lint;
    let public = crate::rules::bool_option(lint, codes::UNUSED_SUBPROGRAM, "public", false);
    if public != Ok(true) || unit.scope.open {
        return;
    }
    for decl in &unit.scope.decls {
        let what = match decl.kind {
            Kind::Function => "function",
            Kind::Task => "task",
            _ => continue,
        };
        // A use without `()` in the package itself is one too.
        let used = || unit.uses.iter().any(|u| u.name == decl.name);
        if decl.region != unit.node
            || decl.name.to_ascii_lowercase().contains("unused")
            || unit.ctx.project.called(&decl.name)
            || used()
        {
            continue;
        }
        out.push(Finding::new(
            codes::UNUSED_SUBPROGRAM,
            decl.range,
            format!("{what} `{}` is never called in the project", decl.name),
        ));
    }
}

/// A type declared in a module that nothing in it names. VHDL has no such
/// rule: a type there is declared in a package, for others.
const UNUSED_TYPE: &str = "verilog/unused-type";

/// The imports of the unit that give it nothing it uses.
fn unused_imports(unit: &Unit, usage: &FxHashMap<&str, Usage>, out: &mut Vec<Finding>) {
    let project = unit.ctx.project;
    for item in descendants_where(&unit.node, |k| k == K::IMPORT_ITEM) {
        let mut idents = scope::tokens(&item).filter(|t| scope::is_ident(t.kind()));
        let Some(package) = idents.next() else {
            continue;
        };
        let name = scope::ident(&package);
        let message = match idents.next() {
            // `import p::x;`
            Some(item) => {
                let item = scope::ident(&item);
                (!usage.contains_key(item.as_str()))
                    .then(|| format!("`{name}::{item}` is imported but never used"))
            }
            // `import p::*;`: a package that imports others may export
            // their names, and one the project lacks declares anything.
            None => {
                let known = project.packages.get(&name);
                let exports = (project.members(&name)).is_none_or(|m| m.exports());
                known.filter(|_| !exports).and_then(|names| {
                    (!names.iter().any(|n| usage.contains_key(n.as_str())))
                        .then(|| format!("nothing of the package `{name}` is used"))
                })
            }
        };
        if let Some(message) = message {
            out.push(Finding::new(
                codes::UNUSED_USE,
                package.text_range(),
                message,
            ));
        }
    }
}

/// Removing the declaration of an unused signal or constant, when it
/// declares nothing else: the whole line, if nothing else is on it.
fn removal(unit: &Unit, decl: &Decl) -> Option<Fix> {
    let declaration = decl.node.parent()?;
    let item = declaration
        .parent()
        .is_some_and(|p| p.kind() != K::PARAM_PORT_LIST);
    if !matches!(
        declaration.kind(),
        K::NET_DECL | K::DATA_DECL | K::PARAM_DECL
    ) || !item
        || declaration
            .children()
            .filter(|n| n.kind() == K::DECLARATOR)
            .count()
            != 1
    {
        return None;
    }
    remove_node(unit, &declaration, &decl.name)
}

/// Removing the whole declaration of `decl`: its nearest ancestor (or
/// itself) of one of `kinds`.
fn whole_removal(unit: &Unit, decl: &Decl, kinds: &[K]) -> Option<Fix> {
    let declaration = decl.node.ancestors().find(|n| kinds.contains(&n.kind()))?;
    remove_node(unit, &declaration, &decl.name)
}

/// Removing `declaration`: the whole lines, if nothing else is on them.
fn remove_node(unit: &Unit, declaration: &SyntaxNode, name: &str) -> Option<Fix> {
    let text = unit.ctx.text;
    let range = super::trimmed_range(declaration);
    let start = usize::from(range.start());
    let end = usize::from(range.end());
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
    let alone = text[line_start..start].trim().is_empty() && text[end..line_end].trim().is_empty();
    let removed = if alone {
        TextRange::new(
            TextSize::from(line_start as u32),
            TextSize::from(line_end as u32),
        )
    } else {
        range
    };
    Some(Fix {
        title: format!("Remove `{name}`"),
        edits: vec![Edit {
            range: removed,
            text: String::new(),
        }],
        safe: false,
    })
}

/// The `naming/<kind>` rules that apply to a declaration, most general
/// first.
fn kinds(unit: &Unit, decl: &Decl) -> Vec<&'static str> {
    match decl.kind {
        // An argument of a function or task is a variable of it.
        Kind::Port(_) if matches!(decl.region.kind(), K::FUNCTION_DECL | K::TASK_DECL) => {
            vec!["variable"]
        }
        Kind::Port(dir) => match dir {
            Some(Direction::Input) => vec!["port", "input-port"],
            Some(Direction::Output) => vec!["port", "output-port"],
            Some(Direction::Inout) => vec!["port", "inout-port"],
            _ => vec!["port"],
        },
        Kind::Param => vec!["parameter"],
        Kind::LocalParam => vec!["constant"],
        Kind::Net | Kind::Var => {
            // `output q; reg q;`: the port's rules apply.
            if unit
                .scope
                .named(&decl.name)
                .any(|d| matches!(d.kind, Kind::Port(_)))
            {
                vec![]
            } else if decl.is_static() {
                vec!["signal"]
            } else {
                vec!["variable"]
            }
        }
        Kind::Type => vec!["type"],
        Kind::EnumMember => vec!["enum-member"],
        Kind::Genvar => vec!["genvar"],
        Kind::Modport => vec!["modport"],
        Kind::Function => vec!["function"],
        Kind::Task => vec!["task"],
        Kind::Instance => vec!["instance"],
        Kind::Label => match decl.node.parent() {
            Some(b) if b.kind() == K::GENERATE_BLOCK => vec!["generate"],
            Some(b)
                if b.kind() == K::BLOCK_STMT
                    && b.ancestors()
                        .find(|a| a.kind() == K::PROCEDURE)
                        .and_then(|p| super::procedure_body(&p))
                        .as_ref()
                        == Some(&b) =>
            {
                vec!["process"]
            }
            _ => vec![],
        },
        _ => vec![],
    }
}

fn naming(unit: &Unit, out: &mut Vec<Finding>) {
    let conventions = unit.ctx.conventions;
    let check =
        |kinds: &[&str], name: &str, range: TextRange, what: &str, out: &mut Vec<Finding>| {
            let applying: Vec<(&str, &Convention)> = kinds
                .iter()
                .filter_map(|kind| {
                    conventions
                        .iter()
                        .find(|(k, _)| k == kind)
                        .map(|(k, c)| (*k, c))
                })
                .collect();
            for (kind, convention) in &applying {
                if let Some(problem) = convention.check(name) {
                    out.push(Finding::new(
                        crate::naming::leak_id(kind),
                        range,
                        format!("{what} `{name}` {problem}"),
                    ));
                    break;
                }
            }
        };
    if let Some(name) = scope::name_token(&unit.node) {
        let (kind, what) = match unit.node.kind() {
            K::PACKAGE_DECL => ("package", "package"),
            // Without a convention of their own, that of modules.
            K::INTERFACE_DECL if conventions.iter().any(|(k, _)| *k == "interface") => {
                ("interface", "interface")
            }
            K::INTERFACE_DECL => ("module", "interface"),
            K::PROGRAM_DECL => ("module", "program"),
            _ => ("module", "module"),
        };
        check(&[kind], &scope::ident(&name), name.text_range(), what, out);
    }
    let mut previous = None;
    for decl in &unit.scope.decls {
        // Names of nested units are checked with them, and the names of
        // a range of an enumeration (`S[3]`) once.
        let again = previous.replace(decl.range) == Some(decl.range);
        if decl.kind == Kind::Other || is_unit(decl.node.kind()) || again {
            continue;
        }
        let kinds = kinds(unit, decl);
        if kinds.is_empty() {
            continue;
        }
        let what = match decl.kind {
            Kind::Port(_) if kinds[0] == "variable" => "argument",
            Kind::Port(_) => "port",
            Kind::EnumMember => "enumeration name",
            Kind::Genvar => "genvar",
            Kind::Modport => "modport",
            Kind::Param => "parameter",
            Kind::LocalParam => "constant",
            Kind::Net | Kind::Var if kinds[0] == "signal" => "signal",
            Kind::Net | Kind::Var => "variable",
            Kind::Type => "type",
            Kind::Function => "function",
            Kind::Task => "task",
            Kind::Instance => "instance",
            _ => "label",
        };
        check(&kinds, &decl.name, decl.range, what, out);
    }
}
