//! Units written in another language: Verilog and SystemVerilog modules,
//! which VHDL instantiates like entities.
//!
//! Only what VHDL can see of a module is analyzed: its name, parameters
//! (as generics) and ports. Its declarations get no VHDL type, so the type
//! checker leaves the associations of its ports alone; the width of a port
//! whose width is a literal is still checked against what is mapped to it.

use std::path::PathBuf;
use std::sync::Arc;

use vfl_syntax::TextRange;

use crate::analysis::{Analysis, UnitResult};
use crate::decl::{Decl, DeclId, DeclKind, FileId, Mode, Region, UnitId};

/// A file of another language whose modules VHDL can instantiate.
#[derive(Debug, Clone)]
pub struct ForeignInput {
    pub path: PathBuf,
    pub text: Arc<str>,
    /// The libraries its modules belong to.
    pub libraries: Vec<String>,
    /// Its modules. A new version of the file comes with a new list: an
    /// analysis tells unchanged files by pointer.
    pub modules: Arc<[ForeignModule]>,
}

/// A module, seen as an entity.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ForeignModule {
    /// The name as written.
    pub name: String,
    pub name_range: TextRange,
    /// The module's header: from `module` to the `;` after its ports.
    pub range: TextRange,
    /// The parameters an instance can set, as generics.
    pub generics: Vec<ForeignObject>,
    pub ports: Vec<ForeignObject>,
    /// Whether it may have more ports and parameters than these: a macro
    /// that is not expanded stands where one goes.
    pub open: bool,
    /// What the module instantiates, for the analyses of the whole
    /// project: a Verilog instance of a VHDL entity counts among the
    /// entity's instances.
    pub instances: Vec<ForeignInstance>,
}

/// An instance in a module of another language.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ForeignInstance {
    /// The instantiated unit's name, as written.
    pub module: String,
    pub module_range: TextRange,
    /// `(port, value)` of each connection. The port is empty for a
    /// connection by position and `*` for `.*`. The value is the constant
    /// the port is tied to, as VHDL writes it when a bit (`'1'`), and
    /// `None` for anything else.
    pub connections: Vec<(String, Option<String>)>,
    /// The parameters it sets by name.
    pub parameters: Vec<String>,
}

impl ForeignInstance {
    /// The ports and parameters it names: `(whether a parameter, name)`.
    pub fn named(&self) -> impl Iterator<Item = (bool, &str)> {
        let ports = (self.connections.iter())
            .map(|(port, _)| port.as_str())
            .filter(|port| !matches!(*port, "" | "*"));
        let parameters = self.parameters.iter().map(String::as_str);
        parameters
            .map(|p| (true, p))
            .chain(ports.map(|p| (false, p)))
    }

    /// The constant a connected expression of Verilog is, if it is a
    /// literal: `1'b1` is `'1'`, as VHDL ties a port to it.
    pub fn constant(expression: &str) -> Option<String> {
        let text = expression.trim();
        let digits = text.split_once('\'').map_or(text, |(_, rest)| rest);
        let literal = !text.is_empty()
            && text.starts_with(|c: char| c.is_ascii_digit() || c == '\'')
            && digits
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '?');
        literal.then(|| match text.to_ascii_lowercase().as_str() {
            "1'b0" | "1'h0" | "1'd0" => "'0'".to_owned(),
            "1'b1" | "1'h1" | "1'd1" => "'1'".to_owned(),
            other => other.to_owned(),
        })
    }
}

/// A parameter or a port of a module.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ForeignObject {
    /// The name as written.
    pub name: String,
    pub name_range: TextRange,
    /// The declaration.
    pub range: TextRange,
    /// A port's mode; `None` for an interface port or one whose direction
    /// is unknown, which VHDL can leave unassociated.
    pub mode: Option<Mode>,
    pub has_default: bool,
    /// The number of bits of a vector port whose width is literal.
    pub width: Option<u32>,
    /// A parameter's default, when it is a literal integer.
    pub value: Option<i64>,
    /// The declaration, as it would be written in a port or parameter
    /// list: `input logic [7:0] d`, for hovers.
    pub declaration: String,
}

/// The lookup key of a name of another language: lower case, as VHDL
/// compares basic identifiers without case. An escaped identifier
/// (`\a+b `) keeps its text without the backslash.
pub fn foreign_key(name: &str) -> String {
    name.strip_prefix('\\')
        .unwrap_or(name)
        .trim_end()
        .to_ascii_lowercase()
}

/// The key VHDL looks a port or parameter of a module up by: its name in
/// lower case, or the extended identifier (`\d-in\`, `\in\`) for a name
/// VHDL can only write as one.
fn object_key(name: &str) -> String {
    let name = name.strip_prefix('\\').unwrap_or(name).trim_end();
    let key = name.to_ascii_lowercase();
    let basic = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.ends_with('_')
        && !name.contains("__")
        && vfl_syntax::SyntaxKind::keyword(&key, vfl_syntax::Standard::Vhdl2019).is_none();
    if basic { key } else { format!("\\{name}\\") }
}

/// The declarations of a module: the module as an entity (index 0), its
/// generics, then its ports.
pub(crate) fn module_result(file: FileId, unit: UnitId, module: &ForeignModule) -> UnitResult {
    let entity = DeclId { unit, index: 0 };
    let decl = |name: &str, kind, range, full_range| Decl {
        name: foreign_key(name),
        spelling: name.to_owned(),
        kind,
        file,
        range,
        full_range,
        members: None,
        parent: None,
        subtype: None,
        type_def: None,
        params: None,
        width: None,
        value: None,
    };
    let mut decls = vec![decl(
        &module.name,
        DeclKind::Entity,
        module.name_range,
        module.range,
    )];
    // A name that is not found may be one a macro declares.
    let mut region = Region::default();
    region.opaque = module.open;
    let objects = module
        .generics
        .iter()
        .map(|g| (g, true))
        .chain(module.ports.iter().map(|p| (p, false)));
    for (object, generic) in objects {
        let kind = if generic {
            DeclKind::Generic {
                has_default: object.has_default,
            }
        } else {
            match object.mode {
                Some(mode) => DeclKind::Port {
                    mode,
                    has_default: object.has_default,
                },
                // Nothing VHDL could connect: never required.
                None => DeclKind::Port {
                    mode: Mode::InOut,
                    has_default: true,
                },
            }
        };
        let mut d = decl(&object.name, kind, object.name_range, object.range);
        d.name = object_key(&object.name);
        d.parent = Some(entity);
        d.width = object.width;
        d.value = object.value;
        let id = DeclId {
            unit,
            index: decls.len() as u32,
        };
        region.insert(&d.name, id);
        decls.push(d);
    }
    let region = Arc::new(region);
    decls[0].members = Some(region.clone());
    UnitResult {
        decls,
        region,
        ..UnitResult::default()
    }
}

impl Analysis {
    /// Whether an instance in another language that names these ports
    /// and parameters (`(whether a parameter, name)`) can be one of the
    /// entity `unit`: it names none, or one of them is the entity's. An
    /// entity that has none of them is another unit of the name, in a
    /// file the project does not have.
    pub fn entity_takes<'n>(
        &self,
        unit: UnitId,
        named: impl Iterator<Item = (bool, &'n str)>,
    ) -> bool {
        let entity = Some(DeclId { unit, index: 0 });
        let has = |(parameter, name): (bool, &str)| {
            let key = foreign_key(name);
            self.unit_decls(unit).iter().any(|d| {
                d.parent == entity
                    && d.name == key
                    && parameter != matches!(d.kind, DeclKind::Port { .. })
            })
        };
        let mut named = named.peekable();
        named.peek().is_none() || named.any(has)
    }

    /// The VHDL entity `unit` as a module of another language sees it:
    /// its generics and ports, in order. A scalar port of a bit type is
    /// one bit wide; the width of a vector is known when its bounds are
    /// literal.
    pub fn entity_as_module(&self, unit: UnitId) -> Option<ForeignModule> {
        let decls = self.unit_decls(unit);
        let entity = decls.first().filter(|d| d.kind == DeclKind::Entity)?;
        let own = |d: &&Decl| d.parent == Some(DeclId { unit, index: 0 });
        let object = |d: &Decl, mode, has_default| {
            let bit = || {
                let subtype = self.decl(d.subtype?)?;
                matches!(subtype.name.as_str(), "std_logic" | "std_ulogic" | "bit").then_some(1)
            };
            ForeignObject {
                name: d.spelling.clone(),
                name_range: d.range,
                range: d.full_range,
                mode,
                has_default,
                width: d.width.or_else(bit),
                value: d.value,
                declaration: String::new(),
            }
        };
        let mut module = ForeignModule {
            name: entity.spelling.clone(),
            name_range: entity.range,
            range: entity.full_range,
            generics: Vec::new(),
            ports: Vec::new(),
            open: false,
            instances: Vec::new(),
        };
        for d in decls.iter().filter(own) {
            match d.kind {
                DeclKind::Generic { has_default } => {
                    module.generics.push(object(d, None, has_default));
                }
                DeclKind::GenericType | DeclKind::GenericSubprogram | DeclKind::GenericPackage => {
                    module.generics.push(object(d, None, true));
                }
                DeclKind::Port { mode, has_default } => {
                    module.ports.push(object(d, Some(mode), has_default));
                }
                _ => {}
            }
        }
        Some(module)
    }
}
