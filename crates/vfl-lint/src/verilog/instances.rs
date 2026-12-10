//! Instances of the project's modules: connections by position, ports and
//! parameters that do not exist, inputs left unconnected, and widths that
//! differ from the port's.

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_sema::{Edit, Fix, ForeignModule, Mode, codes};
use vfl_syntax::green_walk::descendants_where;
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, TextRange};

use super::scope::{self, Access, has_token, ident};
use super::{Project, Target, Unit, width};
use crate::Finding;

/// A connection of an instance or of a parameter value list.
struct Connection {
    node: SyntaxNode,
    /// `.name(...)` or `.name`; `None` by position.
    name: Option<String>,
    /// The connected expression; `None` for `.name()` or an empty
    /// position.
    expr: Option<SyntaxNode>,
}

fn connections(list: &SyntaxNode) -> Vec<Connection> {
    list.children()
        .filter(|n| n.kind() == K::CONNECTION && !has_token(n, K::DOT_STAR))
        .map(|node| {
            let name = has_token(&node, K::DOT)
                .then(|| scope::name_token(&node))
                .flatten()
                .map(|t| ident(&t));
            let expr = node.children().find(|n| n.kind() != K::NAME);
            Connection { node, name, expr }
        })
        .collect()
}

/// The module an instance or connection instantiates, through its
/// `INSTANTIATION`.
fn module_of<'p>(project: &'p Project, node: &SyntaxNode) -> Option<Target<'p>> {
    let instantiation = node.ancestors().find(|n| n.kind() == K::INSTANTIATION)?;
    resolve(project, &instantiation).ok()
}

/// The module `instantiation` names, when the project has it. The error
/// says whether the project has a VHDL entity of the name that the
/// instance cannot be one of.
fn resolve<'p>(project: &'p Project, instantiation: &SyntaxNode) -> Result<Target<'p>, bool> {
    let module = instantiation
        .first_child()
        .filter(|n| n.kind() == K::NAME_REF && scope::is_simple_ref(n));
    let name = module.as_ref().and_then(scope::ref_name).ok_or(false)?;
    let target = project.module(&ident(&name)).ok_or(false)?;
    // An entity that has none of the ports and generics the instance names
    // is another module of the name, in a file the project does not have.
    let mut named = (instantiation.children())
        .filter(|n| matches!(n.kind(), K::PARAM_VALUES | K::INSTANCE))
        .flat_map(|list| {
            let parameters = list.kind() == K::PARAM_VALUES;
            (connections(&list).into_iter()).filter_map(move |c| Some((parameters, c.name?)))
        })
        .peekable();
    let stranger = target.vhdl
        && named.peek().is_some()
        && !named.any(|(parameters, name)| match parameters {
            true => target.has_parameter(&name),
            false => target.port(&name).is_some(),
        });
    if stranger { Err(true) } else { Ok(target) }
}

fn access(mode: Option<Mode>) -> Access {
    match mode {
        Some(Mode::In) => Access::Read,
        Some(Mode::Out | Mode::Buffer) => Access::Write,
        _ => Access::Both,
    }
}

/// How a port connection uses what it connects: read for an input, written
/// for an output. `None` when that is not known.
pub fn port_access(project: &Project, connection: &SyntaxNode) -> Option<Access> {
    let list = connection.parent()?;
    if list.kind() == K::PARAM_VALUES {
        return Some(Access::Read);
    }
    let instantiation = list.parent()?;
    // A gate: `and g (y, a, b)` drives its first terminal.
    let gate = scope::tokens(&instantiation)
        .next()
        .is_some_and(|t| t.kind().is_keyword());
    let position = list
        .children()
        .filter(|n| n.kind() == K::CONNECTION)
        .position(|n| n == *connection)?;
    if gate {
        return Some(if position == 0 {
            Access::Write
        } else {
            Access::Read
        });
    }
    let target = module_of(project, connection)?;
    let index = match scope::name_token(connection).filter(|_| has_token(connection, K::DOT)) {
        Some(name) => target.port(&ident(&name))?,
        None => position,
    };
    Some(access(target.module.ports.get(index)?.mode))
}

/// The ports `.*` connects, with how each is used; `None` when the module
/// is not known, or is a VHDL entity, whose names have no case.
pub fn wildcard_ports<'p>(
    project: &'p Project,
    connection: &SyntaxNode,
) -> Option<Vec<(&'p str, Access)>> {
    let target = module_of(project, connection).filter(|t| !t.vhdl)?;
    Some(
        (target.module)
            .ports
            .iter()
            .map(|p| (p.name.as_str(), access(p.mode)))
            .collect(),
    )
}

/// An input left unconnected floats; Verilog allows it, so it has its own
/// rule rather than VHDL's `sema/unassociated-port` and `sema/open-input`.
const UNCONNECTED: &str = "verilog/unconnected-input";

/// The headers of the modules a unit instantiates whose ports have
/// widths set by parameters, parsed when a connection first needs one.
#[derive(Default)]
struct Headers<'a> {
    parsed: FxHashMap<String, Option<width::Header<'a>>>,
    /// The names the `defparam`s of the unit have: an instance one of
    /// them names has parameter values its `#(...)` does not show.
    defparams: FxHashSet<String>,
}

/// Gives the header of `module` the parameter values of the instance
/// `instance`, each worked out in the unit that holds the instance.
fn give<'a>(
    unit: &Unit<'a>,
    headers: &mut Headers<'a>,
    module: &ForeignModule,
    instance: &SyntaxNode,
) -> Option<()> {
    if scope::name_token(instance).is_some_and(|n| headers.defparams.contains(&ident(&n))) {
        return None;
    }
    let header = (headers.parsed)
        .entry(module.name.clone())
        .or_insert_with(|| width::Header::new(unit.ctx, module))
        .as_mut()?;
    let values = instance.parent().and_then(|instantiation| {
        instantiation
            .children()
            .find(|n| n.kind() == K::PARAM_VALUES)
    });
    let mut given = FxHashMap::default();
    for (i, c) in values.iter().flat_map(connections).enumerate() {
        let name = match &c.name {
            Some(name) => name.clone(),
            None => module.generics.get(i)?.name.clone(),
        };
        let value = c.expr.as_ref().and_then(|e| width::constant(unit, e, 0));
        given.insert(name, value);
    }
    header.give(given);
    Some(())
}

pub fn check<'a>(unit: &Unit<'a>, enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    let project = unit.ctx.project;
    let mut headers = Headers::default();
    if enabled(codes::WIDTH_MISMATCH) {
        let defparam = |u: &&scope::Use| u.node.kind() == K::DEFPARAM_DECL;
        let names = unit.uses.iter().filter(defparam).map(|u| u.name.clone());
        headers.defparams.extend(names);
    }
    for instantiation in descendants_where(&unit.node, |k| k == K::INSTANTIATION) {
        // Gates and primitives are positional by definition.
        let Some(type_ref) = instantiation
            .first_child()
            .filter(|n| n.kind() == K::NAME_REF && scope::is_simple_ref(n))
        else {
            continue;
        };
        let Some(name) = scope::ref_name(&type_ref) else {
            continue;
        };
        let module = resolve(project, &instantiation);
        if enabled(UNKNOWN) {
            unknown(unit, &name, matches!(module, Err(true)), out);
        }
        let module = module.ok();
        let lists = instantiation
            .children()
            .filter(|n| n.kind() == K::PARAM_VALUES || n.kind() == K::INSTANCE);
        for list in lists {
            let parameters = list.kind() == K::PARAM_VALUES;
            let conns = connections(&list);
            let wildcard = list
                .children()
                .any(|n| n.kind() == K::CONNECTION && has_token(&n, K::DOT_STAR));
            if enabled("style/positional-association") {
                positional(&list, &conns, module, parameters, out);
            }
            let Some(target) = module else {
                continue;
            };
            let module = target.module;
            if enabled(codes::UNRESOLVED_NAME) {
                let (what, declared) = if parameters {
                    ("parameter", module.generics.len())
                } else {
                    ("port", module.ports.len())
                };
                too_many(&conns, &module.name, what, declared, out);
            }
            if parameters {
                if enabled(codes::UNRESOLVED_NAME) {
                    for c in &conns {
                        if let Some(name) = &c.name
                            && !target.has_parameter(name)
                        {
                            out.push(Finding::new(
                                codes::UNRESOLVED_NAME,
                                name_range(c),
                                format!("`{}` has no parameter `{name}`", module.name),
                            ));
                        }
                    }
                }
                continue;
            }
            ports(
                unit,
                &list,
                &conns,
                target,
                wildcard,
                &mut headers,
                enabled,
                out,
            );
        }
    }
}

/// A module nothing of the project declares. A file that is not there, or
/// a macro, may declare it.
const UNKNOWN: &str = "verilog/unknown-module";

fn unknown(
    unit: &Unit,
    name: &vfl_verilog_syntax::SyntaxToken,
    stranger: bool,
    out: &mut Vec<Finding>,
) {
    let ctx = unit.ctx;
    let module = ident(name);
    let declared = (ctx.project.instantiable(&module) && !stranger)
        || unit.scope.by_name.contains_key(&module)
        || unit.scope.hidden.contains(&module)
        || vfl_sema::vendor_primitive(&module);
    let open = || {
        !ctx.parse.missing_includes().is_empty()
            || ctx.root.children().any(|n| n.kind() == K::MACRO_ITEM)
            || (ctx.root.children_with_tokens())
                .filter_map(|e| e.into_token())
                .any(|t| t.kind() == K::INACTIVE && scope::words(t.text()).any(|w| w == module))
    };
    if declared || open() {
        return;
    }
    // A typo in the only name an instance of the entity writes looks the
    // same, so the entity is named.
    let entity = if stranger {
        ": the VHDL entity of that name has none of the ports and parameters the instance names"
    } else {
        ""
    };
    out.push(Finding::new(
        UNKNOWN,
        name.text_range(),
        format!("no file of the project declares the module `{module}`{entity}"),
    ));
}

/// More connections by position than the module has ports or parameters.
fn too_many(
    conns: &[Connection],
    module: &str,
    what: &str,
    declared: usize,
    out: &mut Vec<Finding>,
) {
    if conns.len() <= declared || !conns.iter().all(|c| c.name.is_none()) {
        return;
    }
    let range = (conns[declared].node.text_range()).cover(conns[conns.len() - 1].node.text_range());
    let plural = if declared == 1 { "" } else { "s" };
    out.push(Finding::new(
        codes::UNRESOLVED_NAME,
        range,
        format!(
            "`{module}` has {declared} {what}{plural}, but {} are connected",
            conns.len()
        ),
    ));
}

fn name_range(c: &Connection) -> TextRange {
    scope::name_token(&c.node).map_or(c.node.text_range(), |t| t.text_range())
}

#[allow(clippy::too_many_arguments)]
fn ports<'a>(
    unit: &Unit<'a>,
    instance: &SyntaxNode,
    conns: &[Connection],
    target: Target,
    wildcard: bool,
    headers: &mut Headers<'a>,
    enabled: &impl Fn(&str) -> bool,
    out: &mut Vec<Finding>,
) {
    let module = target.module;
    let by_position = conns.iter().all(|c| c.name.is_none());
    // An instance with no connections at all: `sub u();` connects nothing
    // on purpose or is an interface.
    if conns.is_empty() && !wildcard {
        return;
    }
    let mut connected = vec![false; module.ports.len()];
    // Whether the module's header took the instance's parameter values,
    // once a port needs them.
    let mut given: Option<bool> = None;
    for (i, c) in conns.iter().enumerate() {
        let port = match &c.name {
            Some(name) => target.port(name),
            None if by_position => (i < module.ports.len()).then_some(i),
            None => None,
        };
        let Some(index) = port else {
            if let Some(name) = &c.name
                && enabled(codes::UNRESOLVED_NAME)
            {
                out.push(Finding::new(
                    codes::UNRESOLVED_NAME,
                    name_range(c),
                    format!("`{}` has no port `{name}`", module.name),
                ));
            }
            continue;
        };
        let port = &module.ports[index];
        connected[index] = true;
        let input = port.mode == Some(Mode::In);
        match &c.expr {
            // `.name()`, or an empty position: `sub u (a, , c)`.
            None if c.name.is_none() || has_token(&c.node, K::LPAREN) => {
                if input && !port.has_default && enabled(UNCONNECTED) {
                    out.push(Finding::new(
                        UNCONNECTED,
                        c.node.text_range(),
                        format!(
                            "input port `{}` of `{}` is connected to nothing",
                            port.name, module.name
                        ),
                    ));
                }
            }
            Some(expr) if enabled(codes::WIDTH_MISMATCH) => {
                let Some((value, arithmetic)) = width::value_width(unit, expr) else {
                    continue;
                };
                let port_width = match port.width {
                    Some(bits) => Some(width::Linear::from(bits)),
                    // `[W-1:0]`: for the `W` this instance gives.
                    None if !target.vhdl && port.declaration.contains('[') => {
                        let header = *given
                            .get_or_insert_with(|| give(unit, headers, module, instance).is_some());
                        (headers.parsed.get(&module.name).filter(|_| header))
                            .and_then(Option::as_ref)
                            .and_then(|h| h.port_width(&port.name))
                    }
                    None => None,
                };
                let Some(port_width) = port_width else {
                    continue;
                };
                // An input takes the value; an output gives it.
                let found = |port_width: &width::Linear| {
                    if port.mode == Some(Mode::Out) {
                        width::mismatch(&value, port_width, false).map(|(v, p)| (p, v))
                    } else {
                        width::mismatch(port_width, &value, arithmetic)
                    }
                };
                // `sub u [3:0] (.d(x))`: each instance takes all of `x`,
                // or `x` has the bits of the four ports one after another.
                let mut dimensions = instance.children().filter(|n| n.kind() == K::DIMENSION);
                let count = dimensions.try_fold(1i64, |count, dimension| {
                    width::elements(unit, &dimension)?.checked_mul(count)
                });
                let together = match count {
                    Some(1) => true,
                    Some(count) => found(&port_width.scale(count)).is_some(),
                    None => continue,
                };
                if let Some((p, v)) = found(&port_width).filter(|_| together) {
                    out.push(Finding::new(
                        codes::WIDTH_MISMATCH,
                        c.node.text_range(),
                        format!(
                            "port `{}` of `{}` has {p} bits but is connected to {v}",
                            port.name, module.name
                        ),
                    ));
                }
            }
            _ => {}
        }
    }
    if wildcard || !enabled(UNCONNECTED) {
        return;
    }
    let missing: Vec<&str> = module
        .ports
        .iter()
        .zip(&connected)
        .filter(|(p, c)| !**c && p.mode == Some(Mode::In) && !p.has_default)
        .map(|(p, _)| p.name.as_str())
        .collect();
    if missing.is_empty() {
        return;
    }
    let range = scope::name_token(instance).map_or(instance.text_range(), |t| t.text_range());
    let quoted: Vec<String> = missing.iter().map(|n| format!("`{n}`")).collect();
    out.push(Finding::new(
        UNCONNECTED,
        range,
        format!(
            "input {} {} of `{}` {} not connected",
            if missing.len() == 1 { "port" } else { "ports" },
            quoted.join(", "),
            module.name,
            if missing.len() == 1 { "is" } else { "are" }
        ),
    ));
}

/// The edit making the empty position `connection` connect `name` to
/// nothing: `.name()` between the separators around it. `None` when a
/// comment is in the way.
fn empty_position(connection: &SyntaxNode, name: &str) -> Option<Edit> {
    let significant =
        |e: &rowan::NodeOrToken<SyntaxNode, vfl_verilog_syntax::SyntaxToken>| !e.kind().is_trivia();
    let before = std::iter::successors(connection.prev_sibling_or_token(), |e| {
        e.prev_sibling_or_token()
    })
    .find(significant)?;
    let after = std::iter::successors(connection.next_sibling_or_token(), |e| {
        e.next_sibling_or_token()
    })
    .find(significant)?;
    let range = TextRange::new(before.text_range().end(), after.text_range().start());
    let blocked = connection
        .parent()?
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .any(|t| range.contains_range(t.text_range()) && t.kind() != K::WHITESPACE);
    if blocked {
        return None;
    }
    let space = if before.kind() == K::COMMA { " " } else { "" };
    Some(Edit {
        range,
        text: format!("{space}.{name}()"),
    })
}

/// Connections by position, with a fix naming them from the module.
fn positional(
    list: &SyntaxNode,
    conns: &[Connection],
    module: Option<Target>,
    parameters: bool,
    out: &mut Vec<Finding>,
) {
    let module = module.map(|t| t.module);
    if !conns.iter().any(|c| c.name.is_none() && c.expr.is_some()) {
        return;
    }
    let what = if parameters { "parameter" } else { "port" };
    let names: Option<Vec<&str>> = module.map(|m| {
        if parameters {
            m.generics.iter().map(|g| g.name.as_str()).collect()
        } else {
            m.ports.iter().map(|p| p.name.as_str()).collect()
        }
    });
    let fix = names.and_then(|names| {
        let mut edits = Vec::new();
        for (i, c) in conns.iter().enumerate() {
            if c.name.is_some() {
                continue;
            }
            let name = names.get(i)?;
            let range = match &c.expr {
                Some(expr) => super::trimmed_range(expr),
                // An empty position: names may not mix with positions, so
                // it becomes `.name()`.
                None => {
                    edits.push(empty_position(&c.node, name)?);
                    continue;
                }
            };
            edits.push(Edit {
                range: TextRange::empty(range.start()),
                text: format!(".{name}("),
            });
            edits.push(Edit {
                range: TextRange::empty(range.end()),
                text: ")".into(),
            });
        }
        Some(Fix {
            title: format!("Name the {what}s"),
            edits,
            safe: true,
        })
    });
    let range = match (conns.first(), conns.last()) {
        (Some(first), Some(last)) => first.node.text_range().cover(last.node.text_range()),
        _ => list.text_range(),
    };
    let mut finding = Finding::new(
        "style/positional-association",
        range,
        format!("{what}s are connected by position; name them"),
    );
    finding.fix = fix;
    out.push(finding);
}
