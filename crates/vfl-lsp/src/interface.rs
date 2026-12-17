//! Refactors that carry a changed interface to the whole project, so that
//! it stays valid: after editing an entity's generics or ports, its
//! components take the same clauses, every instance drops the
//! associations of what is gone and associates what it must, and signals
//! wired to a port whose type changed take its new type; after editing a
//! subprogram's parameters, its other declaration or body takes the same
//! specification and every call follows. And removing a signal with its
//! assignments, its name in sensitivity lists and its port connections.
//!
//! Offered from the syntax alone, which costs a walk down the tree; the
//! edits are worked out when the action is chosen.

use rowan::NodeOrToken;
use rustc_hash::FxHashMap;
use vfl_sema::{DeclId, DeclKind, FileId, Mode, Target};
use vfl_syntax::{SyntaxKind, SyntaxNode, TextRange, TextSize, identifier_key};

use crate::actions::Edits;
use crate::associate::{Missing, has_arrow};
use crate::world::World;

/// The code action kind of these refactors.
pub const KIND: &str = "refactor.rewrite.interface";

/// What a refactor works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// An entity, component or subprogram whose interface users follow.
    Interface,
    /// A signal to remove everywhere.
    Signal,
    /// The package body stubs of the package declared at the range.
    Body,
    /// The declarations the range touches, to move to a package.
    Move,
}

/// A refactor offered at a position: what, and the name it is about.
pub(crate) struct Offer {
    pub what: What,
    pub name: TextRange,
    pub title: String,
}

/// The refactors offered at `offset` of `file`: in an entity's header, a
/// component declaration or a subprogram's specification, updating what
/// uses it; on a signal declaration, removing it.
pub(crate) fn offers(world: &World, file: FileId, offset: TextSize) -> Vec<Offer> {
    let root = world.analysis.files()[file as usize].syntax();
    // Down the tree, a binary search among the children at each step.
    let mut path: Vec<SyntaxNode> = Vec::new();
    let mut token = None;
    let len = root.text_range().end();
    let mut node = root;
    let at = if offset < len {
        TextRange::at(offset, 1.into())
    } else {
        TextRange::empty(offset)
    };
    while let Some(child) = node.child_or_token_at_range(at) {
        match child {
            NodeOrToken::Node(n) => {
                path.push(n.clone());
                node = n;
            }
            NodeOrToken::Token(t) => {
                token = Some(t);
                break;
            }
        }
    }
    let mut out = Vec::new();
    for node in path.iter().rev() {
        match node.kind() {
            SyntaxKind::SIGNAL_DECL => {
                let Some(list) = node.children().find(|n| n.kind() == SyntaxKind::IDENT_LIST)
                else {
                    break;
                };
                let names: Vec<_> = idents(&list).collect();
                let name = token
                    .as_ref()
                    .filter(|t| names.contains(t))
                    .or_else(|| (names.len() == 1).then(|| &names[0]));
                if let Some(name) = name {
                    out.push(Offer {
                        what: What::Signal,
                        name: name.text_range(),
                        title: format!("Remove signal `{}` everywhere", name.text()),
                    });
                }
                break;
            }
            SyntaxKind::ENTITY_DECL | SyntaxKind::COMPONENT_DECL => {
                let Some(name) = idents(node).next() else {
                    break;
                };
                // An entity's header, not its statements or declarations.
                let header_end = node
                    .children()
                    .filter(|n| {
                        matches!(
                            n.kind(),
                            SyntaxKind::GENERIC_CLAUSE | SyntaxKind::PORT_CLAUSE
                        )
                    })
                    .last()
                    .map_or(name.text_range().end(), |n| n.text_range().end());
                if node.kind() == SyntaxKind::ENTITY_DECL && offset > header_end {
                    break;
                }
                let what = if node.kind() == SyntaxKind::ENTITY_DECL {
                    "components and instances"
                } else {
                    "instances"
                };
                out.push(Offer {
                    what: What::Interface,
                    name: name.text_range(),
                    title: format!("Update the {what} of `{}` to its interface", name.text()),
                });
                break;
            }
            SyntaxKind::FUNCTION_SPEC | SyntaxKind::PROCEDURE_SPEC => {
                if let Some(name) = idents(node).next() {
                    out.push(Offer {
                        what: What::Interface,
                        name: name.text_range(),
                        title: format!("Update the calls of `{}` to its parameters", name.text()),
                    });
                }
                break;
            }
            _ => {}
        }
    }
    out
}

/// The identifiers right under `node`.
fn idents(node: &SyntaxNode) -> impl Iterator<Item = vfl_syntax::SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
}

/// The edits of the refactor `what` on the name at `name` of `file`.
pub(crate) fn edits(
    world: &mut World,
    file: FileId,
    name: TextRange,
    what: What,
) -> Result<Edits, String> {
    match what {
        What::Body => return crate::package::body_edits(world, file, name),
        What::Move => return crate::package::move_edits(world, file, name),
        What::Interface | What::Signal => {}
    }
    let id = decl_named(world, file, name).ok_or("the declaration has changed")?;
    let edits = match what {
        What::Body | What::Move => unreachable!("handled above"),
        What::Signal => {
            let fix = world.analysis.remove_signal(id)?;
            fix.edits
                .into_iter()
                .map(|e| (file, e.range, e.text))
                .collect()
        }
        What::Interface => interface_edits(world, id)?,
    };
    if edits.is_empty() {
        return Err("everything already follows this interface".into());
    }
    Ok(edits)
}

/// The declaration named at `name`.
fn decl_named(world: &World, file: FileId, name: TextRange) -> Option<DeclId> {
    let analysis = &world.analysis;
    analysis.file_units(file).find_map(|unit| {
        let index = analysis
            .unit_decls(unit)
            .iter()
            .position(|d| d.file == file && d.range == name)?;
        Some(DeclId {
            unit,
            index: index as u32,
        })
    })
}

/// A list of formals: generics, ports or parameters, in order.
#[derive(Clone)]
struct Formals {
    ids: Vec<DeclId>,
    keys: Vec<String>,
    /// Each one's subtype, without spaces, in lower case.
    types: Vec<String>,
}

impl Formals {
    /// The generics (or ports, with `ports`) of an entity or component, or
    /// the parameters of a subprogram.
    fn of(world: &World, id: DeclId, ports: bool) -> Formals {
        let analysis = &world.analysis;
        let ids: Vec<DeclId> = match analysis.decl(id) {
            Some(d) if matches!(d.kind, DeclKind::Function | DeclKind::Procedure) => {
                d.params.as_deref().unwrap_or(&[]).to_vec()
            }
            Some(d) => d
                .members
                .iter()
                .flat_map(|m| m.iter())
                .filter(|&m| {
                    analysis.decl(m).is_some_and(|d| {
                        if ports {
                            matches!(d.kind, DeclKind::Port { .. })
                        } else {
                            matches!(
                                d.kind,
                                DeclKind::Generic { .. }
                                    | DeclKind::GenericType
                                    | DeclKind::GenericSubprogram
                                    | DeclKind::GenericPackage
                            )
                        }
                    })
                })
                .collect(),
            None => Vec::new(),
        };
        let keys = ids
            .iter()
            .map(|&i| {
                analysis
                    .decl(i)
                    .map_or_else(String::new, |d| d.name.clone())
            })
            .collect();
        let types = ids
            .iter()
            .map(|&i| subtype_of(world, i).map_or_else(String::new, |s| normalize(&s.1)))
            .collect();
        Formals { ids, keys, types }
    }
}

/// Whether a formal must be associated: an input without a default value,
/// a generic without one, or a parameter that is written.
fn required(world: &World, id: DeclId) -> bool {
    matches!(
        world.analysis.decl(id).map(|d| d.kind),
        Some(
            DeclKind::Port {
                mode: Mode::In,
                has_default: false
            } | DeclKind::Generic { has_default: false }
                | DeclKind::Parameter {
                    mode: Mode::In,
                    has_default: false
                }
                | DeclKind::Parameter {
                    mode: Mode::Out | Mode::InOut | Mode::Buffer,
                    ..
                }
        )
    )
}

/// One place that uses an interface: an instantiation or a call.
struct Site {
    file: FileId,
    /// The instantiation statement or the call.
    node: SyntaxNode,
    /// The entity, component or subprogram it names.
    target: DeclId,
}

fn interface_edits(world: &mut World, id: DeclId) -> Result<Edits, String> {
    let analysis = &world.analysis;
    let decl = analysis.decl(id).ok_or("the declaration is gone")?.clone();
    let subprogram = matches!(decl.kind, DeclKind::Function | DeclKind::Procedure);
    // What is the same thing: an entity's components, a subprogram's other
    // declaration or body. A component's own interface is the one followed,
    // not its entity's.
    let family: Vec<DeclId> = if decl.kind == DeclKind::Component {
        vec![id]
    } else {
        crate::refactor::linked(world, &[id], None)
            .into_iter()
            .filter(|&other| {
                analysis.decl(other).is_some_and(|d| {
                    if subprogram {
                        d.kind == decl.kind
                    } else {
                        matches!(d.kind, DeclKind::Entity | DeclKind::Component)
                    }
                })
            })
            .collect()
    };
    let mut family = family;
    if subprogram && family.len() == 1 {
        family.extend(counterpart(world, id));
    }
    let mut out: Edits = Vec::new();
    // The others take this one's text.
    for &other in family.iter().filter(|&&o| o != id) {
        if let Some(edit) = copy_interface(world, id, other) {
            out.push(edit);
        }
    }
    let lists: Vec<bool> = if subprogram {
        vec![true]
    } else {
        vec![false, true]
    };
    let new: Vec<Formals> = lists.iter().map(|&p| Formals::of(world, id, p)).collect();
    // The interface before the change, as a copy not yet updated has it.
    let old_of = |target: DeclId| -> Option<Vec<Formals>> {
        let differs = |o: DeclId| {
            lists.iter().zip(&new).any(|(&p, n)| {
                let o = Formals::of(world, o, p);
                o.keys != n.keys || o.types != n.types
            })
        };
        let from = if target != id && differs(target) {
            Some(target)
        } else {
            family.iter().copied().find(|&o| o != id && differs(o))
        }?;
        Some(lists.iter().map(|&p| Formals::of(world, from, p)).collect())
    };
    let olds: FxHashMap<DeclId, Option<Vec<Formals>>> =
        family.iter().map(|&t| (t, old_of(t))).collect();
    let sites = sites(world, &family, subprogram);
    let mut retypes: FxHashMap<DeclId, Option<(FileId, TextRange, String)>> = FxHashMap::default();
    let mut taken: Vec<(FileId, TextRange)> = Vec::new();
    for site in &sites {
        // shortcut: a call nested in another call of the same subprogram
        // is left for a second run, as both edits would overlap.
        if taken
            .iter()
            .any(|(f, r)| *f == site.file && r.contains_range(site.node.text_range()))
        {
            continue;
        }
        let old = olds.get(&site.target).cloned().flatten();
        let mut raw: Vec<(TextRange, String)> = Vec::new();
        for (i, &ports) in lists.iter().enumerate() {
            raw.extend(update_list(
                world,
                site,
                ports && !subprogram,
                subprogram,
                &new[i],
                old.as_ref().map(|o| &o[i]),
            ));
        }
        if !subprogram {
            wired_signals(world, site, &new[0], &new[1], old.as_ref(), &mut retypes);
        }
        if let Some(edit) = merge(world, site, raw) {
            taken.push((site.file, site.node.text_range()));
            out.push(edit);
        }
    }
    out.extend(retypes.into_values().flatten());
    Ok(out)
}

/// The instantiations of an entity or component of `family`, or the calls
/// of a subprogram of it, in the project's files.
fn sites(world: &World, family: &[DeclId], subprogram: bool) -> Vec<Site> {
    let analysis = &world.analysis;
    let mut out = Vec::new();
    for (file, range, _) in crate::handlers::occurrences(world, family, false, None) {
        let Some(target) = crate::types::reference_at(analysis, file, range).and_then(|r| {
            r.targets.iter().find_map(|t| match t {
                Target::Decl(d) if family.contains(d) => Some(*d),
                _ => None,
            })
        }) else {
            continue;
        };
        let root = analysis.files()[file as usize].syntax();
        let Some(name) = root.covering_element(range).parent() else {
            continue;
        };
        // From the name up to what it names, through `work.e`, `e(rtl)`.
        let mut node = name;
        let site = loop {
            let Some(parent) = node.parent() else {
                break None;
            };
            let first = parent.first_child().is_some_and(|c| c == node);
            match parent.kind() {
                SyntaxKind::NAME | SyntaxKind::SELECTED_NAME => node = parent,
                SyntaxKind::CALL_EXPR if first && !subprogram => node = parent,
                SyntaxKind::COMPONENT_INSTANTIATION_STMT if !subprogram => break Some(parent),
                SyntaxKind::CALL_EXPR if first => break Some(parent),
                // A call without arguments.
                SyntaxKind::PROCEDURE_CALL_STMT if subprogram => break Some(node),
                _ => break None,
            }
        };
        if let Some(node) = site {
            out.push(Site { file, node, target });
        }
    }
    out.sort_by_key(|s| {
        (
            s.file,
            s.node.text_range().start(),
            std::cmp::Reverse(s.node.text_range().end()),
        )
    });
    out.dedup_by_key(|s| (s.file, s.node.text_range()));
    out
}

/// The association list of a site: of its generic or port map, or of the
/// call.
fn list_of(site: &Site, ports: bool, call: bool) -> (Option<SyntaxNode>, Option<SyntaxNode>) {
    if call {
        let list = (site.node.kind() == SyntaxKind::CALL_EXPR)
            .then(|| {
                site.node
                    .children()
                    .find(|n| n.kind() == SyntaxKind::ASSOCIATION_LIST)
            })
            .flatten();
        return (None, list);
    }
    let kind = if ports {
        SyntaxKind::PORT_MAP_ASPECT
    } else {
        SyntaxKind::GENERIC_MAP_ASPECT
    };
    let aspect = site.node.children().find(|n| n.kind() == kind);
    let list = aspect.as_ref().and_then(|a| {
        a.children()
            .find(|n| n.kind() == SyntaxKind::ASSOCIATION_LIST)
    });
    (aspect, list)
}

/// The identifier keys of an association's formal part: `p`, `p(3)`,
/// `to_integer(p)`.
fn formal_keys(element: &SyntaxNode) -> Vec<String> {
    element
        .first_child()
        .into_iter()
        .flat_map(|f| f.descendants_with_tokens())
        .filter_map(|e| e.into_token())
        .filter(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
        .map(|t| identifier_key(t.text()))
        .collect()
}

/// The edits bringing one map (or a call's arguments) of `site` to `new`:
/// positional associations named when the formals before them changed,
/// as `old` lists them; the associations of formals that are gone
/// removed; the formals that must be associated and are not, added.
fn update_list(
    world: &mut World,
    site: &Site,
    ports: bool,
    call: bool,
    new: &Formals,
    old: Option<&Formals>,
) -> Vec<(TextRange, String)> {
    let (aspect, list) = list_of(site, ports, call);
    let elements: Vec<SyntaxNode> = list
        .iter()
        .flat_map(|l| l.children())
        .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
        .collect();
    let positional = elements.iter().take_while(|e| !has_arrow(e)).count();
    let name_them =
        old.is_some_and(|old| (0..positional).any(|i| old.keys.get(i) != new.keys.get(i)));
    let mut raw: Vec<(TextRange, String)> = Vec::new();
    let mut present = vec![false; new.ids.len()];
    let mut kept = vec![true; elements.len()];
    // Each association's formal by its rank in `new`, for the added ones
    // to keep the declaration order.
    let mut order: Vec<(TextRange, usize)> = Vec::new();
    for (i, element) in elements.iter().enumerate() {
        let found = if !has_arrow(element) {
            if !name_them {
                if let Some(p) = present.get_mut(i) {
                    *p = true;
                    order.push((element.text_range(), i));
                }
                continue;
            }
            let key = old.and_then(|o| o.keys.get(i));
            let Some(j) = key.and_then(|k| new.keys.iter().position(|n| n == k)) else {
                // Beyond the old interface: left as it is.
                if key.is_some() {
                    kept[i] = false;
                }
                continue;
            };
            let spelling = world.analysis.decl(new.ids[j]).map_or("", |d| &d.spelling);
            raw.push((
                TextRange::empty(element.text_range().start()),
                format!("{spelling} => "),
            ));
            Some(j)
        } else {
            let keys = formal_keys(element);
            new.keys.iter().position(|k| keys.contains(k))
        };
        match found {
            Some(j) => {
                present[j] = true;
                order.push((element.text_range(), j));
            }
            None => kept[i] = false,
        }
    }
    let (missing, ranks): (Vec<DeclId>, Vec<usize>) = new
        .ids
        .iter()
        .zip(&present)
        .enumerate()
        .filter(|&(_, (&id, &p))| !p && required(world, id) && world.analysis.decl(id).is_some())
        .map(|(j, (&id, _))| (id, j))
        .unzip();
    let removed: Vec<TextRange> = elements
        .iter()
        .zip(&kept)
        .filter(|(_, k)| !**k)
        .map(|(e, _)| e.text_range())
        .collect();
    if missing.is_empty() && removed.is_empty() {
        return raw;
    }
    let path = world.analysis.files()[site.file as usize].path.clone();
    let config = world.config(&path).clone();
    let name_undeclared =
        vfl_lint::rules::undeclared(&config.lint) == Ok(vfl_lint::rules::Undeclared::Name);
    // `[generate] placeholder` when set; a call cannot leave an argument
    // `open`: its own name, to fill in.
    let placeholder = config.generate.placeholder().map(str::to_owned);
    let new_pairs = crate::associate::actuals(
        world,
        site.file,
        site.node.text_range().start(),
        &missing,
        |id| {
            if let Some(chosen) = &placeholder {
                Some(chosen.clone())
            } else if call || (name_undeclared && required(world, id)) {
                None
            } else {
                Some("open".to_owned())
            }
        },
    );
    let text = world.doc(site.file).text;
    let last_kept = kept.iter().rposition(|k| *k);
    // Removals: up to the next association, or from the end of the last
    // one kept for those after it.
    for (i, element) in elements.iter().enumerate() {
        if kept[i] {
            continue;
        }
        match last_kept {
            Some(k) if i < k => raw.push((
                TextRange::new(
                    element.text_range().start(),
                    elements[i + 1].text_range().start(),
                ),
                String::new(),
            )),
            Some(k) if i == k + 1 => raw.push((
                TextRange::new(
                    elements[k].text_range().end(),
                    elements
                        .last()
                        .map_or(element.text_range().end(), |e| e.text_range().end()),
                ),
                String::new(),
            )),
            Some(_) => {}
            None => {}
        }
    }
    let missing_struct = |list: Option<SyntaxNode>| Missing {
        stmt: site.node.clone(),
        list,
        ports,
        removed: removed.clone(),
        order: order.clone(),
        formals: Vec::new(),
        required: Vec::new(),
        optional: Vec::new(),
    };
    match (last_kept, list.as_ref()) {
        (Some(_), _) => {
            if !new_pairs.is_empty() {
                // First: an association added before a positional one
                // goes before the name it is given at the same place.
                let added = crate::associate::layout(
                    text,
                    &missing_struct(list.clone()),
                    &new_pairs,
                    &ranks,
                    &config,
                );
                raw.splice(0..0, added);
            }
        }
        // Nothing kept, or no list: a new one, the old one going.
        (None, _) if call => {
            let joined: Vec<String> = new_pairs
                .iter()
                .map(|(f, a)| format!("{f} => {a}"))
                .collect();
            let new_list = if joined.is_empty() {
                String::new()
            } else {
                format!("({})", joined.join(", "))
            };
            match &list {
                Some(l) => raw.push((l.text_range(), new_list)),
                // `proc;`: after the name, which the site is.
                None => raw.push((TextRange::empty(site.node.text_range().end()), new_list)),
            }
        }
        (None, _) => {
            if let Some(aspect) = &aspect {
                // The aspect and the space before it.
                let start = aspect
                    .prev_sibling_or_token()
                    .filter(|e| e.kind().is_trivia())
                    .map_or(aspect.text_range().start(), |e| e.text_range().start());
                raw.push((
                    TextRange::new(start, aspect.text_range().end()),
                    String::new(),
                ));
            }
            if !new_pairs.is_empty() {
                raw.push(crate::associate::new_map(
                    text,
                    &missing_struct(None),
                    &new_pairs,
                    &config,
                ));
            }
        }
    }
    raw
}

/// `raw` applied to the site, as one edit, formatted when the site was.
fn merge(
    world: &mut World,
    site: &Site,
    mut raw: Vec<(TextRange, String)>,
) -> Option<(FileId, TextRange, String)> {
    if raw.is_empty() {
        return None;
    }
    // An insertion before a removal starting at the same place.
    raw.sort_by_key(|(r, _)| (r.start(), r.end()));
    let range = raw
        .iter()
        .fold(site.node.text_range(), |acc, (r, _)| acc.cover(*r));
    let text = world.doc(site.file).text;
    let mut new = String::new();
    let mut at = range.start();
    for (r, t) in &raw {
        if r.start() < at {
            return None;
        }
        new.push_str(&text[TextRange::new(at, r.start())]);
        new.push_str(t);
        at = r.end();
    }
    new.push_str(&text[TextRange::new(at, range.end())]);
    let path = world.analysis.files()[site.file as usize].path.clone();
    let config = world.config(&path).clone();
    let text = world.doc(site.file).text;
    let edit = crate::associate::formatted(&path, text, range, &[(range, new.clone())], &config)
        .and_then(|mut e| e.pop())
        // Formatting may reach the statements around (their alignment):
        // they are left alone, and so is the format.
        .filter(|(r, _)| range.contains_range(*r))
        .unwrap_or((range, new));
    Some((site.file, edit.0, edit.1))
}

/// The text of the `other` entity, component or subprogram with the
/// interface of `id`: the generic and port clauses, or the subprogram's
/// specification, indented as `other` is. `None` when it has it already.
///
/// shortcut: the types are copied as written, so a component in a place
/// that does not see the entity's packages may need a `use` clause.
fn copy_interface(world: &World, id: DeclId, other: DeclId) -> Option<(FileId, TextRange, String)> {
    let analysis = &world.analysis;
    let node_of = |id: DeclId| -> Option<(FileId, SyntaxNode)> {
        let d = analysis.decl(id)?;
        let root = analysis.files()[d.file as usize].syntax();
        let node = root
            .covering_element(d.range)
            .parent()?
            .ancestors()
            .find(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::ENTITY_DECL
                        | SyntaxKind::COMPONENT_DECL
                        | SyntaxKind::FUNCTION_SPEC
                        | SyntaxKind::PROCEDURE_SPEC
                )
            })?;
        Some((d.file, node))
    };
    let (from_file, from) = node_of(id)?;
    let (to_file, to) = node_of(other)?;
    let from_text = world.doc(from_file).text;
    let to_text = world.doc(to_file).text;
    // The part that is copied, and where it starts its line.
    let part = |node: &SyntaxNode| -> Option<TextRange> {
        if matches!(
            node.kind(),
            SyntaxKind::FUNCTION_SPEC | SyntaxKind::PROCEDURE_SPEC
        ) {
            return Some(node.text_range());
        }
        let clauses: Vec<_> = node
            .children()
            .filter(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::GENERIC_CLAUSE | SyntaxKind::PORT_CLAUSE
                )
            })
            .collect();
        Some(
            clauses
                .first()?
                .text_range()
                .cover(clauses.last()?.text_range()),
        )
    };
    let indent = |text: &str, at: TextSize| -> String {
        let start = usize::from(at);
        let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let prefix = &text[line..start];
        prefix[..prefix.len() - prefix.trim_start_matches([' ', '\t']).len()].to_owned()
    };
    let unit = |to: &SyntaxNode| -> String {
        let path = &analysis.files()[to_file as usize].path;
        let config = world.config_of(path);
        let unit = if config.format.use_tabs {
            "\t".to_owned()
        } else {
            " ".repeat(config.format.indent as usize)
        };
        format!("{}{unit}", indent(to_text, to.text_range().start()))
    };
    let normalized = |s: &str| -> String {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let source = part(&from);
    let target = part(&to);
    match (source, target) {
        (None, None) => None,
        // The entity has no clauses left: the component's go.
        (None, Some(target)) => {
            let start = to
                .children_with_tokens()
                .take_while(|e| e.text_range().start() < target.start())
                .filter(|e| !e.kind().is_trivia())
                .last()
                .map_or(target.start(), |e| e.text_range().end());
            Some((to_file, TextRange::new(start, target.end()), String::new()))
        }
        (Some(source), target) => {
            let from_indent = indent(from_text, source.start());
            let to_indent = match target {
                Some(t) => indent(to_text, t.start()),
                None => unit(&to),
            };
            let copied: String = from_text[source]
                .split('\n')
                .enumerate()
                .map(|(i, line)| match line.strip_prefix(from_indent.as_str()) {
                    Some(rest) if i > 0 => format!("{to_indent}{rest}"),
                    _ => line.to_owned(),
                })
                .collect::<Vec<_>>()
                .join("\n");
            match target {
                Some(t) if normalized(&to_text[t]) == normalized(&copied) => None,
                Some(t) => Some((to_file, t, copied)),
                None => {
                    // After `component c [is]`.
                    let after = to
                        .children_with_tokens()
                        .filter(|e| !e.kind().is_trivia())
                        .skip(1)
                        .take_while(|e| {
                            matches!(
                                e.kind(),
                                SyntaxKind::IDENT | SyntaxKind::EXT_IDENT | SyntaxKind::IS_KW
                            )
                        })
                        .last()?
                        .text_range()
                        .end();
                    Some((
                        to_file,
                        TextRange::empty(after),
                        format!("\n{to_indent}{copied}"),
                    ))
                }
            }
        }
    }
}

/// Signals wired to a port of the instance at `site` whose type changed:
/// each takes the port's subtype, the generics in it replaced by what the
/// instance maps them to (or their default). A port's type changed when a
/// copy not yet updated has another one, or when its actual is reported as
/// of another type or width. Only signals declared alone and wired to one
/// changed port; the others are left alone.
fn wired_signals(
    world: &World,
    site: &Site,
    generics: &Formals,
    ports: &Formals,
    old: Option<&Vec<Formals>>,
    retypes: &mut FxHashMap<DeclId, Option<(FileId, TextRange, String)>>,
) {
    let analysis = &world.analysis;
    let (_, Some(list)) = list_of(site, true, false) else {
        return;
    };
    let (_, generic_list) = list_of(site, false, false);
    let generic_elements: Vec<SyntaxNode> = generic_list
        .iter()
        .flat_map(|l| l.children())
        .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
        .collect();
    let text = world.doc(site.file).text;
    // What a generic is mapped to here.
    let generic_actual = |key: &str| -> Option<String> {
        for (i, element) in generic_elements.iter().enumerate() {
            let matches = if has_arrow(element) {
                formal_keys(element).iter().any(|k| k == key)
            } else {
                generics.keys.get(i).is_some_and(|k| k == key)
            };
            if matches {
                let actual = element.last_child()?;
                return Some(text[actual.text_range()].trim().to_owned());
            }
        }
        None
    };
    let mismatched = |range: TextRange| {
        analysis.diagnostics().iter().any(|d| {
            d.file == site.file
                && matches!(
                    d.code,
                    vfl_sema::codes::WIDTH_MISMATCH | vfl_sema::codes::TYPE_MISMATCH
                )
                && range.contains_range(d.range)
        })
    };
    for (i, element) in list
        .children()
        .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
        .enumerate()
    {
        let j = if has_arrow(&element) {
            let keys = formal_keys(&element);
            // `p => s` only: not `p(3) => s`.
            if element
                .first_child()
                .is_some_and(|f| f.kind() != SyntaxKind::NAME)
            {
                continue;
            }
            ports.keys.iter().position(|k| keys.first() == Some(k))
        } else {
            Some(i).filter(|&i| i < ports.keys.len())
        };
        let Some(j) = j else { continue };
        let Some(actual) = element
            .last_child()
            .filter(|a| a.kind() == SyntaxKind::NAME)
        else {
            continue;
        };
        let Some(signal) = crate::types::reference_at(analysis, site.file, actual.text_range())
            .and_then(|r| match r.targets.first() {
                Some(Target::Decl(d)) => Some(*d),
                _ => None,
            })
        else {
            continue;
        };
        let Some(signal_decl) = analysis.decl(signal).filter(|d| d.kind == DeclKind::Signal) else {
            continue;
        };
        let Some(port_subtype) = subtype_of(world, ports.ids[j]) else {
            continue;
        };
        let changed = old
            .and_then(|o| {
                let o = &o[1];
                let k = o.keys.iter().position(|k| *k == ports.keys[j])?;
                let before = subtype_of(world, o.ids[k])?;
                Some(normalize(&before.1) != normalize(&port_subtype.1))
            })
            .unwrap_or(false)
            || mismatched(element.text_range());
        if !changed {
            continue;
        }
        // The port's subtype as the instance sees it.
        let root = analysis.files()[port_subtype.0 as usize].syntax();
        let Some(node) = root
            .covering_element(port_subtype.2)
            .into_node()
            .or_else(|| root.covering_element(port_subtype.2).parent())
        else {
            continue;
        };
        let mut new = String::new();
        let mut ok = true;
        for t in node
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
        {
            let key = identifier_key(t.text());
            if matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT)
                && generics.keys.contains(&key)
            {
                let value = generic_actual(&key).or_else(|| {
                    let g = generics.ids[generics.keys.iter().position(|k| *k == key)?];
                    default_of(world, g)
                });
                match value {
                    Some(v) if v.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                        new.push_str(&v)
                    }
                    Some(v) => new.push_str(&format!("({v})")),
                    None => {
                        ok = false;
                        break;
                    }
                }
            } else {
                new.push_str(t.text());
            }
        }
        let Some(current) = subtype_of(world, signal) else {
            continue;
        };
        let alone = analysis
            .unit_decls(signal.unit)
            .iter()
            .filter(|d| d.full_range == signal_decl.full_range && d.file == signal_decl.file)
            .count()
            == 1;
        let edit = (ok && alone && normalize(&current.1) != normalize(&new))
            .then_some((current.0, current.2, new));
        match retypes.get(&signal) {
            // Wired to another changed port too: left alone unless both
            // want the same.
            Some(previous) if *previous != edit => {
                retypes.insert(signal, None);
            }
            Some(_) => {}
            None => {
                retypes.insert(signal, edit);
            }
        }
    }
}

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_lowercase()
}

/// The subtype indication of an object's declaration: its file, text and
/// range.
fn subtype_of(world: &World, id: DeclId) -> Option<(FileId, String, TextRange)> {
    let d = world.analysis.decl(id)?;
    let root = world.analysis.files()[d.file as usize].syntax();
    let decl = root
        .covering_element(d.range)
        .parent()?
        .ancestors()
        .find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::INTERFACE_OBJECT_DECL | SyntaxKind::SIGNAL_DECL
            )
        })?;
    let subtype = decl
        .children()
        .find(|n| n.kind() == SyntaxKind::SUBTYPE_INDICATION)?;
    let range = subtype.text_range();
    Some((d.file, world.doc(d.file).text[range].to_owned(), range))
}

/// The default value of a generic, as written.
fn default_of(world: &World, id: DeclId) -> Option<String> {
    let d = world.analysis.decl(id)?;
    let root = world.analysis.files()[d.file as usize].syntax();
    let decl = root
        .covering_element(d.range)
        .parent()?
        .ancestors()
        .find(|n| n.kind() == SyntaxKind::INTERFACE_OBJECT_DECL)?;
    let assign = decl
        .children_with_tokens()
        .find(|e| e.kind() == SyntaxKind::COLON_EQ)?;
    let start = assign.text_range().end();
    Some(
        world.doc(d.file).text[TextRange::new(start, decl.text_range().end())]
            .trim()
            .to_owned(),
    )
}

/// The body of a subprogram declared in a package, or the declaration of
/// one in a package body, when they no longer conform, so that the body's
/// name resolves to nothing else: the one subprogram of that name and kind
/// on the other side that is linked to nothing.
fn counterpart(world: &World, id: DeclId) -> Option<DeclId> {
    let analysis = &world.analysis;
    let decl = analysis.decl(id)?;
    let parent = analysis.decl(decl.parent?)?;
    let unit_of = |id: DeclId| &analysis.units()[id.unit as usize];
    let library = &unit_of(id).library;
    let other_unit = match parent.kind {
        DeclKind::Package => analysis.units().iter().position(|u| {
            u.kind == DeclKind::PackageBody
                && u.primary.as_deref() == Some(parent.name.as_str())
                && u.library == *library
        }),
        DeclKind::PackageBody => {
            let package = unit_of(id).primary.clone()?;
            analysis.units().iter().position(|u| {
                u.kind == DeclKind::Package && u.name == package && u.library == *library
            })
        }
        _ => None,
    }? as vfl_sema::UnitId;
    let mut found = analysis
        .unit_decls(other_unit)
        .iter()
        .enumerate()
        .filter(|(_, d)| d.kind == decl.kind && d.name == decl.name)
        .map(|(index, _)| DeclId {
            unit: other_unit,
            index: index as u32,
        })
        .filter(|&other| crate::refactor::linked(world, &[other], None).len() == 1);
    let one = found.next()?;
    found.next().is_none().then_some(one)
}
