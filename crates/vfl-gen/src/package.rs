//! Package chores: a package of component declarations for the entities
//! of a library, and stubs for what a package declares but no package
//! body completes.

use std::fmt::Write as _;

use vfl_config::Config;
use vfl_syntax::{SyntaxKind, SyntaxNode};

use super::{Entity, GenerateError, Source, component, entity_units, flat, format};

/// A package named `name` declaring a component for every entity with
/// ports of `library` in `sources`, sorted by name, after the library and
/// use clauses of those entities.
pub fn component_package(
    name: &str,
    library: &str,
    sources: &[Source],
    config: &Config,
) -> Result<String, GenerateError> {
    let key = vfl_syntax::identifier_key(library);
    let mut context: Vec<String> = Vec::new();
    let mut entities: Vec<Entity> = Vec::new();
    for source in sources {
        let in_library = if source.libraries.is_empty() {
            key == "work"
        } else {
            source
                .libraries
                .iter()
                .any(|l| vfl_syntax::identifier_key(l) == key)
        };
        if !in_library {
            continue;
        }
        for unit in entity_units(&source.root) {
            // A testbench has no ports, and nothing instantiates it.
            let Some(entity) = Entity::from_unit(&unit, library).filter(|e| !e.ports.is_empty())
            else {
                continue;
            };
            for item in unit
                .children()
                .filter(|n| n.kind() == SyntaxKind::CONTEXT_CLAUSE)
                .flat_map(|c| c.children())
            {
                let text = flat(&item);
                // `work` is the package's own library.
                let lower = text.to_ascii_lowercase();
                if lower == "library work;" || context.iter().any(|c| c.eq_ignore_ascii_case(&text))
                {
                    continue;
                }
                context.push(text);
            }
            entities.push(entity);
        }
    }
    if entities.is_empty() {
        return Err(GenerateError::Format(format!(
            "no entity with ports in library `{library}`"
        )));
    }
    entities.sort_by_key(|e| vfl_syntax::identifier_key(&e.name));
    entities.dedup_by_key(|e| vfl_syntax::identifier_key(&e.name));
    let mut text = String::new();
    for line in &context {
        let _ = writeln!(text, "{line}");
    }
    if !context.is_empty() {
        text.push('\n');
    }
    let _ = writeln!(text, "package {name} is");
    for entity in &entities {
        let _ = writeln!(text, "\n{}", component(entity, config)?);
    }
    let _ = writeln!(text, "end package {name};");
    format(&text, config)
}

/// What a package body must complete: a subprogram (`s:`), a deferred
/// constant (`c:`) or a protected type (`p:`), by name.
fn key(kind: char, name: &str) -> String {
    format!("{kind}:{}", vfl_syntax::identifier_key(name))
}

/// The name of a subprogram spec: an identifier, or an operator symbol.
fn subprogram_name(spec: &SyntaxNode) -> Option<String> {
    spec.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| {
            matches!(
                t.kind(),
                SyntaxKind::IDENT | SyntaxKind::EXT_IDENT | SyntaxKind::STRING_LITERAL
            )
        })
        .map(|t| t.text().to_owned())
}

fn spec_of(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::FUNCTION_SPEC | SyntaxKind::PROCEDURE_SPEC
        )
    })
}

fn is_deferred(constant: &SyntaxNode) -> bool {
    !constant
        .children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::COLON_EQ)
}

fn protected_def(ty: &SyntaxNode) -> Option<SyntaxNode> {
    ty.children()
        .find(|n| n.kind() == SyntaxKind::PROTECTED_TYPE_DEF)
}

fn type_name(ty: &SyntaxNode) -> Option<String> {
    ty.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), SyntaxKind::IDENT | SyntaxKind::EXT_IDENT))
        .map(|t| t.text().to_owned())
}

/// What the package body (or bodies) `bodies` complete, as [`key`]s.
pub fn body_defines<'a>(bodies: impl IntoIterator<Item = &'a SyntaxNode>) -> Vec<String> {
    let mut out = Vec::new();
    for body in bodies {
        for item in body.children() {
            match item.kind() {
                SyntaxKind::SUBPROGRAM_BODY => {
                    out.extend(
                        spec_of(&item)
                            .and_then(|s| subprogram_name(&s))
                            .map(|n| key('s', &n)),
                    );
                }
                SyntaxKind::CONSTANT_DECL => {
                    out.extend(super::names(&item).iter().map(|n| key('c', n)));
                }
                SyntaxKind::TYPE_DECL => out.extend(type_name(&item).map(|n| key('p', &n))),
                _ => {}
            }
        }
    }
    out
}

/// Whether package declaration `package` declares anything a body must
/// complete.
pub fn needs_body(package: &SyntaxNode) -> bool {
    package.children().any(|item| match item.kind() {
        SyntaxKind::SUBPROGRAM_DECL => true,
        SyntaxKind::CONSTANT_DECL => is_deferred(&item),
        SyntaxKind::TYPE_DECL => protected_def(&item).is_some(),
        _ => false,
    })
}

/// The stub of a subprogram declaration, unformatted.
fn subprogram_stub(decl: &SyntaxNode, config: &Config) -> Option<String> {
    let spec = spec_of(decl)?;
    let name = subprogram_name(&spec)?;
    let function = spec.kind() == SyntaxKind::FUNCTION_SPEC;
    let mut out = format!("{} is\nbegin\n-- TODO: implement {name}\n", flat(&spec));
    if function {
        let ret = spec
            .children()
            .filter(|n| n.kind() == SyntaxKind::NAME)
            .last()
            .map(|n| flat(&n))
            .unwrap_or_default();
        let value = config
            .generate
            .placeholder()
            .map_or_else(|| super::placeholder(&ret), str::to_owned);
        let _ = writeln!(out, "return {value};");
    } else {
        // A statement, which the comment is indented with.
        out.push_str("null;\n");
    }
    let word = if function { "function" } else { "procedure" };
    let _ = writeln!(out, "end {word} {name};");
    Some(out)
}

/// Stubs, unformatted, for what `package` declares and `defined` (from
/// [`body_defines`]) leaves out.
fn stubs(package: &SyntaxNode, defined: &[String], config: &Config) -> Vec<String> {
    let mut out = Vec::new();
    for item in package.children() {
        match item.kind() {
            SyntaxKind::SUBPROGRAM_DECL => {
                // shortcut: overloads match by name like sema/missing-body,
                // so a second overload of a defined name gets no stub.
                let Some(name) = spec_of(&item).and_then(|s| subprogram_name(&s)) else {
                    continue;
                };
                if !defined.contains(&key('s', &name)) {
                    out.extend(subprogram_stub(&item, config));
                }
            }
            SyntaxKind::CONSTANT_DECL if is_deferred(&item) => {
                let names = super::names(&item);
                if names.iter().all(|n| defined.contains(&key('c', n))) {
                    continue;
                }
                let subtype = item
                    .children()
                    .find(|n| n.kind() == SyntaxKind::SUBTYPE_INDICATION)
                    .map(|n| flat(&n))
                    .unwrap_or_default();
                let value = config
                    .generate
                    .placeholder()
                    .map_or_else(|| super::placeholder(&subtype), str::to_owned);
                out.push(format!(
                    "constant {} : {subtype} := {value};\n",
                    names.join(", ")
                ));
            }
            SyntaxKind::TYPE_DECL => {
                let (Some(def), Some(name)) = (protected_def(&item), type_name(&item)) else {
                    continue;
                };
                if defined.contains(&key('p', &name)) {
                    continue;
                }
                let mut body = format!("type {name} is protected body\n");
                for method in def
                    .children()
                    .filter(|n| n.kind() == SyntaxKind::SUBPROGRAM_DECL)
                {
                    body.extend(subprogram_stub(&method, config));
                }
                let _ = writeln!(body, "end protected body {name};");
                out.push(body);
            }
            _ => {}
        }
    }
    out
}

/// The name of a package declaration or body.
pub fn package_name(node: &SyntaxNode) -> Option<String> {
    type_name(node)
}

/// Stubs for what `package` declares and `defined` (from
/// [`body_defines`]) leaves out, formatted as declarations of a package
/// body, one indentation level in; empty when the body completes all.
pub fn body_stubs(
    package: &SyntaxNode,
    defined: &[String],
    config: &Config,
) -> Result<String, GenerateError> {
    let stubs = stubs(package, defined, config);
    if stubs.is_empty() {
        return Ok(String::new());
    }
    // Formatted inside a package body, whose first and last lines go.
    let text = format(
        &format!("package body vfl_generated_ is\n{}end;\n", stubs.join("\n")),
        config,
    )?;
    let lines: Vec<&str> = text.lines().collect();
    let inner = &lines[1..lines.len().saturating_sub(1).max(1)];
    Ok(inner.iter().map(|l| format!("{l}\n")).collect())
}

/// A package body for `package` with a stub for everything it declares.
pub fn package_body(package: &SyntaxNode, config: &Config) -> Result<String, GenerateError> {
    let name = package_name(package)
        .ok_or_else(|| GenerateError::Format("the package has no name".into()))?;
    let text = format!(
        "package body {name} is\n\n{}\nend package body {name};\n",
        stubs(package, &[], config).join("\n")
    );
    format(&text, config)
}
