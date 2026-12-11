//! Verilog and SystemVerilog in code generation.
//!
//! A module is a source like an entity is: [`find_modules`] reads it off
//! the summary of its file, as an [`Entity`] (what VHDL sees of it, for
//! the VHDL generators) and as a [`Module`] (what it declares, for the
//! Verilog ones). An entity has a Verilog view too
//! ([`Module::from_entity`]), so that a module can instantiate it.
//!
//! The types are mapped the way mixed-language tools do it: a bit is a
//! `std_logic`, a packed vector a `std_logic_vector`, a parameter an
//! `integer` generic. What has no equivalent is marked with a `TODO`.

use std::fmt::Write as _;
use std::path::Path;

use vfl_config::Config;
use vfl_syntax::identifier_key;
use vfl_verilog_syntax::summary::{self, Direction, collapsed};
use vfl_verilog_syntax::{Standard, SyntaxKind as K, SyntaxNode, SyntaxToken};

use crate::{
    Entity, Found, GenerateError, Generic, GenericKind, Mode, Port, base, expand, is_bit,
    is_logic_vector, unconstrained,
};

/// The language of a source unit, or of generated code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Vhdl,
    Verilog,
    SystemVerilog,
}

impl Language {
    /// The extension of a new file in this language.
    pub fn extension(self) -> &'static str {
        match self {
            Language::Vhdl => "vhd",
            Language::Verilog => "v",
            Language::SystemVerilog => "sv",
        }
    }
}

/// The type of a port of a [`Module`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortType {
    /// A net or a variable made of bits: its signing and packed
    /// dimensions (`signed [7:0]`), empty for one bit.
    Bits(String),
    /// Any other type, as written: `integer`, `state_t`, `pkg::bus_t`.
    Named(String),
    /// An interface port (`axi_if.master`), or a VHDL mode view.
    Interface(String),
}

/// A port of a [`Module`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePort {
    pub name: String,
    pub direction: Option<Direction>,
    pub ty: PortType,
    /// The unpacked dimensions after the name.
    pub unpacked: String,
    pub default: Option<String>,
    /// What is left to do by hand, for a VHDL type Verilog has no
    /// equivalent of.
    pub todo: Option<String>,
}

/// A parameter of a [`Module`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    /// The type as written; empty when none is, `type` for a type
    /// parameter.
    pub ty: String,
    pub default: Option<String>,
    /// A `localparam` of the parameter list, which an instance cannot
    /// set and the types of the ports may use.
    pub local: bool,
    /// What is left to do by hand, for a type or a value the language of
    /// the generated code has no equivalent of.
    pub todo: Option<String>,
}

/// What the Verilog generators write an instance and a testbench of: a
/// module, or the Verilog view of an entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub ports: Vec<ModulePort>,
    /// The `import p::*;` clauses the types of its header may need.
    pub imports: Vec<String>,
    /// What the language of the generated code cannot say, for a `TODO`.
    pub notes: Vec<String>,
}

/// A Verilog file to look for modules in.
#[derive(Clone)]
pub struct VerilogSource<'a> {
    pub path: &'a Path,
    pub modules: &'a [summary::Module],
    pub parse: &'a vfl_verilog_syntax::Parse,
    /// The libraries the file belongs to.
    pub libraries: Vec<String>,
    /// Whether the file is SystemVerilog ([`is_sv`]).
    pub sv: bool,
}

/// Whether `path` is a SystemVerilog file by its extension, as `config`
/// has it.
pub fn is_sv(config: &Config, path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| (config.verilog.sv_extensions.iter()).any(|sv| sv.eq_ignore_ascii_case(e)))
}

/// The modules of `sources` named `name` (`counter` or `lib.counter`, any
/// case, as VHDL names them), or all of them, each in every library of its
/// file. Those found by name have learned their clocks and reset levels
/// from their `always` blocks.
pub fn find_modules(sources: &[VerilogSource], name: Option<&str>) -> Vec<Found> {
    let wanted = name.map(|name| match name.rsplit_once('.') {
        Some((library, name)) => (Some(identifier_key(library)), name.to_ascii_lowercase()),
        None => (None, name.to_ascii_lowercase()),
    });
    let mut found = Vec::new();
    for source in sources {
        for summary in source.modules {
            if let Some((_, name)) = &wanted
                && plain(&summary.name).to_ascii_lowercase() != *name
            {
                continue;
            }
            // The tree is only needed for a module asked for by name.
            let node = wanted.as_ref().and_then(|_| {
                (source.parse.expanded_syntax().children())
                    .filter(|n| n.kind() == K::MODULE_DECL)
                    .find(|n| name_of(n).is_some_and(|t| t.text() == summary.name))
            });
            let work = ["work".to_owned()];
            let libraries = if source.libraries.is_empty() {
                &work[..]
            } else {
                &source.libraries[..]
            };
            for library in libraries {
                if let Some((Some(lib), _)) = &wanted
                    && *lib != identifier_key(library)
                {
                    continue;
                }
                let mut entity = Entity::from_module(summary, library);
                let mut module = Module::from_summary(summary);
                if let Some(node) = &node {
                    entity.learn_from_verilog(node, summary);
                    module.imports = imports(node);
                    with_locals(node, &mut module);
                }
                found.push(Found {
                    entity,
                    path: source.path.to_owned(),
                    range: summary.header,
                    language: if source.sv {
                        Language::SystemVerilog
                    } else {
                        Language::Verilog
                    },
                    module: Some(module),
                });
            }
        }
    }
    found
}

fn name_of(node: &SyntaxNode) -> Option<SyntaxToken> {
    let name = node.children().find(|n| n.kind() == K::NAME)?;
    name.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), K::IDENT | K::ESC_IDENT))
}

/// The package imports of a module header, and those of the file before
/// the module.
fn imports(module: &SyntaxNode) -> Vec<String> {
    let before = module
        .parent()
        .into_iter()
        .flat_map(|root| root.children())
        .take_while(|n| n != module);
    let mut out: Vec<String> = before
        .chain(module.children())
        .filter(|n| n.kind() == K::PACKAGE_IMPORT)
        .map(|n| collapsed(&n))
        .map(|text| match text.ends_with(';') {
            true => text,
            false => format!("{text};"),
        })
        .collect();
    out.dedup();
    out
}

/// The words of `text`: its names and keywords, and the digits of its
/// numbers.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .filter(|word| !word.is_empty())
}

/// Gives `module` its parameters with its `localparam`s among them, in
/// the order they are declared: those of its parameter list, and those of
/// its body that a parameter or the type of a port uses (a `parameter` of
/// the body is one of them when there is a parameter list).
fn with_locals(node: &SyntaxNode, module: &mut Module) {
    let child = |node: &SyntaxNode, kind: K| node.children().find(|n| n.kind() == kind);
    let list = child(node, K::PARAM_PORT_LIST);
    let header = list.iter().flat_map(|list| list.children());
    let decls = header
        .map(|decl| (decl, false))
        .chain(summary::body_items(node).map(|decl| (decl, true)))
        .filter(|(decl, _)| decl.kind() == K::PARAM_DECL);
    let mut settable = module.parameters.iter();
    // Each parameter, and whether the body declares it.
    let mut all: Vec<(Parameter, bool)> = Vec::new();
    let mut local = false;
    let mut ty = String::new();
    for (decl, body) in decls {
        // A declaration without a keyword goes on with the one before it.
        let keyword = decl
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia())
            .map(|t| t.kind());
        match keyword {
            Some(K::LOCALPARAM_KW) => local = true,
            Some(K::PARAMETER_KW) => local = body && list.is_some(),
            _ => {}
        }
        let is_type = decl.children_with_tokens().any(|e| e.kind() == K::TYPE_KW);
        if is_type {
            ty = "type".to_owned();
        } else if let Some(data_type) = child(&decl, K::DATA_TYPE) {
            ty = collapsed(&data_type);
        } else if keyword.is_some_and(|k| k.is_keyword()) {
            ty.clear();
        }
        for declarator in decl.children().filter(|n| n.kind() == K::DECLARATOR) {
            let Some(name) = name_of(&declarator).map(|t| verilog_name(t.text())) else {
                continue;
            };
            if !local {
                match settable.next().filter(|p| p.name == name) {
                    Some(parameter) => all.push((parameter.clone(), body)),
                    // Not the list the summary read: leave it alone.
                    None => return,
                }
                continue;
            }
            let default = declarator
                .children_with_tokens()
                .skip_while(|e| e.kind() != K::EQ)
                .find_map(|e| e.into_node())
                .map(|value| collapsed(&value));
            let parameter = Parameter {
                name,
                ty: ty.clone(),
                default,
                local: true,
                todo: None,
            };
            all.push((parameter, body));
        }
    }
    if settable.next().is_some() {
        return;
    }
    // From the last one back, so that what a kept one uses is kept too.
    let mut used = String::new();
    for port in &module.ports {
        let (PortType::Bits(ty) | PortType::Named(ty) | PortType::Interface(ty)) = &port.ty;
        let default = port.default.as_deref().unwrap_or_default();
        let _ = write!(used, " {ty} {} {default}", port.unpacked);
    }
    let mut parameters = Vec::new();
    for (parameter, body) in all.into_iter().rev() {
        if body && parameter.local && !words(&used).any(|word| word == plain(&parameter.name)) {
            continue;
        }
        let default = parameter.default.as_deref().unwrap_or_default();
        let _ = write!(used, " {} {default}", parameter.ty);
        parameters.push(parameter);
    }
    parameters.reverse();
    module.parameters = parameters;
}

/// A name without the backslashes of an escaped (Verilog) or extended
/// (VHDL) identifier.
fn plain(name: &str) -> &str {
    name.trim_end()
        .trim_start_matches('\\')
        .trim_end_matches('\\')
}

/// Whether `name` can be written as it is in VHDL.
fn is_vhdl_identifier(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.ends_with('_')
        && !name.contains("__")
        && vfl_syntax::SyntaxKind::keyword(
            &name.to_ascii_lowercase(),
            vfl_syntax::Standard::Vhdl2019,
        )
        .is_none()
}

/// `name` as VHDL writes it: an extended identifier (`\in\`) when it is a
/// reserved word or not a basic identifier.
pub(crate) fn vhdl_name(name: &str) -> String {
    if name.starts_with('\\') && name.ends_with('\\') && name.len() > 1 {
        return name.to_owned();
    }
    let name = plain(name);
    if is_vhdl_identifier(name) {
        name.to_owned()
    } else {
        format!("\\{name}\\")
    }
}

/// `name` as Verilog writes it: an escaped identifier (`\reg `) when it is
/// a keyword or not a simple identifier.
fn verilog_name(name: &str) -> String {
    let name = plain(name);
    let simple = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && (name.chars()).all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && K::keyword(name, Standard::Sv2023).is_none();
    if simple {
        name.to_owned()
    } else {
        format!("\\{name} ")
    }
}

/// Whether `text` is an expression that reads the same in VHDL and in
/// Verilog: decimal numbers, names, `+ - * /` and parentheses.
fn is_common_expression(text: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || " +-*/()".contains(c);
    !text.trim().is_empty()
        && text.chars().all(allowed)
        && text
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|word| !word.is_empty())
            .all(|word| {
                if word.starts_with(|c: char| c.is_ascii_digit()) {
                    word.chars().all(|c| c.is_ascii_digit())
                } else {
                    is_vhdl_identifier(word) && K::keyword(word, Standard::Sv2023).is_none()
                }
            })
}

/// The texts between the brackets of the dimensions in `text`:
/// `["7:0", "W-1:0"]` for `signed [7:0][W-1:0]`.
fn dimensions(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, c) in text.char_indices() {
        match c {
            '[' => {
                if depth == 0 {
                    start = i + 1;
                }
                depth += 1;
            }
            ']' => {
                depth -= 1;
                if depth == 0 {
                    out.push(&text[start..i]);
                }
            }
            _ => {}
        }
    }
    out
}

/// The type of a port of a module, off its summary.
fn port_type(port: &summary::Port) -> PortType {
    if port.interface {
        return PortType::Interface(port.ty.clone());
    }
    let ty = port.ty.strip_suffix(&port.unpacked).unwrap_or(&port.ty);
    let mut rest = ty.trim();
    let word = |rest: &mut &str, words: &[&str]| {
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let found = words.contains(&&rest[..end]);
        if found {
            *rest = rest[end..].trim_start();
        }
        found
    };
    const NETS: &[&str] = &[
        "wire", "tri", "tri0", "tri1", "wand", "wor", "triand", "trior", "trireg", "uwire",
        "supply0", "supply1", "var",
    ];
    word(&mut rest, NETS);
    let written = rest;
    word(&mut rest, &["reg", "logic", "bit"]);
    let mut dims = rest;
    word(&mut dims, &["signed", "unsigned"]);
    if dims.is_empty() || dims.starts_with('[') {
        PortType::Bits(rest.to_owned())
    } else {
        PortType::Named(written.to_owned())
    }
}

/// `'0'` or `'1'` for a Verilog value that is one bit.
fn vhdl_bit(value: &str) -> Option<&'static str> {
    match value.trim() {
        "0" | "1'b0" | "1'h0" | "1'd0" | "'0" => Some("'0'"),
        "1" | "1'b1" | "1'h1" | "1'd1" | "'1" => Some("'1'"),
        _ => None,
    }
}

/// Whether every name of the expression `text` is a parameter of `module`:
/// VHDL has no other name of a module to use.
fn names_parameters(text: &str, module: &summary::Module) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| word.starts_with(|c: char| c.is_ascii_alphabetic()))
        .all(|word| {
            // Of two that differ by their case only, VHDL means the first.
            let named = |p: &&summary::Parameter| p.name.eq_ignore_ascii_case(word);
            module
                .parameters
                .iter()
                .find(named)
                .is_some_and(|p| p.name == word)
        })
}

/// The VHDL subtype a port of `module` is mapped to.
fn vhdl_subtype(port: &summary::Port, module: &summary::Module) -> String {
    let ty = port_type(port);
    let by_width = || match port.width {
        Some(width) => format!("std_logic_vector({} downto 0)", width.saturating_sub(1)),
        None => "std_logic_vector".to_owned(),
    };
    if !port.unpacked.is_empty() {
        return "std_logic_vector".to_owned();
    }
    match &ty {
        PortType::Bits(rest) => {
            let dims = dimensions(rest);
            match dims.as_slice() {
                [] => "std_logic".to_owned(),
                [one] => match one.split_once(':') {
                    Some((left, right))
                        if is_common_expression(left)
                            && is_common_expression(right)
                            && names_parameters(one, module) =>
                    {
                        let (left, right) = (left.trim(), right.trim());
                        match (left.parse::<u64>(), right.parse::<u64>()) {
                            (Ok(l), Ok(r)) if l < r => {
                                format!("std_logic_vector({left} to {right})")
                            }
                            // An index below 0 (`[-1:-4]`) is not a `natural`.
                            _ if left.starts_with('-') || right.starts_with('-') => by_width(),
                            _ => format!("std_logic_vector({left} downto {right})"),
                        }
                    }
                    _ => by_width(),
                },
                _ => by_width(),
            }
        }
        PortType::Named(name) => match name.split([' ', '[']).next().unwrap_or_default() {
            "integer" | "int" => "integer".to_owned(),
            "real" | "shortreal" | "realtime" => "real".to_owned(),
            "time" => "time".to_owned(),
            "byte" => "std_logic_vector(7 downto 0)".to_owned(),
            "shortint" => "std_logic_vector(15 downto 0)".to_owned(),
            "longint" => "std_logic_vector(63 downto 0)".to_owned(),
            _ => "std_logic_vector".to_owned(),
        },
        PortType::Interface(_) => String::new(),
    }
}

/// The VHDL subtype and default value of the generic a parameter is
/// mapped to.
fn vhdl_generic(
    parameter: &summary::Parameter,
    module: &summary::Module,
) -> (String, Option<String>) {
    let default = parameter.default.as_deref().unwrap_or_default().trim();
    let is_string = default.starts_with('"');
    let is_real = default.contains('.') && default.parse::<f64>().is_ok();
    let ty = parameter.ty.as_str();
    let word = ty.split([' ', '[']).next().unwrap_or_default();
    let subtype = match word {
        "real" | "shortreal" | "realtime" => "real",
        "string" => "string",
        "time" => "time",
        "bit" | "logic" | "reg" if !ty.contains('[') => "std_logic",
        "int" | "integer" | "shortint" | "longint" | "byte" if ty.contains("unsigned") => "natural",
        "" | "signed" | "unsigned" if is_string => "string",
        "" | "signed" | "unsigned" if is_real => "real",
        _ => "integer",
    };
    let value = match subtype {
        "string" => is_string.then(|| default.to_owned()),
        "real" => is_real.then(|| default.to_owned()),
        "std_logic" => vhdl_bit(default).map(str::to_owned),
        "time" => None,
        _ => match parameter.value {
            // A VHDL `integer` has 32 bits: a wider value has no default.
            Some(value) => i32::try_from(value).ok().map(|value| value.to_string()),
            None => (is_common_expression(default) && names_parameters(default, module))
                .then(|| default.to_owned()),
        },
    };
    (subtype.to_owned(), value)
}

impl Entity {
    /// A module as VHDL sees it, in `library`: its parameters as generics
    /// and its ports with VHDL subtypes. An interface port has no VHDL
    /// equivalent and is left out, with a `TODO` in what is generated.
    pub fn from_module(module: &summary::Module, library: &str) -> Entity {
        let mut notes = Vec::new();
        // VHDL does not tell `W` from `w`: the second of two such names
        // is an extended identifier.
        let mut seen: Vec<String> = Vec::new();
        let mut unique = |name: &str, notes: &mut Vec<String>| {
            let mut name = vhdl_name(name);
            if seen.contains(&name.to_ascii_lowercase()) && !name.starts_with('\\') {
                notes.push(format!(
                    "{name} differs from another name by its case only: it is the \
                     extended identifier \\{name}\\ here"
                ));
                name = format!("\\{name}\\");
            }
            seen.push(name.to_ascii_lowercase());
            name
        };
        let generics = module
            .parameters
            .iter()
            .map(|p| {
                let name = unique(&p.name, &mut notes);
                if p.ty == "type" {
                    return Generic {
                        text: format!("type {name}"),
                        name,
                        kind: GenericKind::Type,
                        default: None,
                    };
                }
                let (subtype, default) = vhdl_generic(p, module);
                Generic {
                    text: format!("{name} : {subtype}"),
                    name,
                    kind: GenericKind::Constant { subtype },
                    default,
                }
            })
            .collect::<Vec<_>>();
        let mut ports = Vec::new();
        for p in &module.ports {
            if p.interface {
                notes.push(format!(
                    "the interface port {} ({}) cannot be connected in VHDL",
                    plain(&p.name),
                    p.ty
                ));
                continue;
            }
            let subtype = vhdl_subtype(p, module);
            ports.push(Port {
                name: unique(&p.name, &mut notes),
                mode: match p.direction {
                    Some(Direction::Output) => Mode::Out,
                    Some(Direction::Inout | Direction::Ref) => Mode::Inout,
                    Some(Direction::Input) | None => Mode::In,
                },
                default: (p.default.as_deref())
                    .filter(|_| is_bit(&subtype))
                    .and_then(vhdl_bit)
                    .map(str::to_owned),
                subtype,
                view: None,
            });
        }
        Entity {
            name: vhdl_name(&module.name),
            library: library.to_owned(),
            generics,
            ports,
            context: Vec::new(),
            clocks: Vec::new(),
            levels: Vec::new(),
            notes,
        }
    }

    /// Learns from the tree of the module the entity was read from: the
    /// ports of its `posedge` and `negedge` events are clocks, unless an
    /// `if` tests them first, which makes them asynchronous resets; and
    /// the level a reset is tested for (`if (!rst_n)`, `if (rst)`).
    pub fn learn_from_verilog(&mut self, node: &SyntaxNode, module: &summary::Module) {
        // The name the entity gives the port: see `from_module`.
        let key = |name: &str| {
            let ports = module.ports.iter().filter(|p| !p.interface);
            match ports.zip(&self.ports).find(|(p, _)| p.name == name) {
                Some((_, port)) => identifier_key(&port.name),
                None => identifier_key(&vhdl_name(name)),
            }
        };
        let port = |t: &SyntaxToken| {
            matches!(t.kind(), K::IDENT | K::ESC_IDENT)
                && module.ports.iter().any(|p| p.name == t.text())
        };
        let tokens: Vec<SyntaxToken> = node
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| !t.kind().is_trivia())
            .collect();
        let mut edges: Vec<(String, bool)> = Vec::new();
        // The ports an `if` tests, and whether it tests them for 0.
        let mut tested: Vec<(String, bool)> = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            let at = |j: usize| tokens.get(j);
            match t.kind() {
                K::POSEDGE_KW | K::NEGEDGE_KW => {
                    if let Some(name) = at(i + 1).filter(|t| port(t)) {
                        edges.push((key(name.text()), t.kind() == K::NEGEDGE_KW));
                    }
                }
                K::IF_KW if at(i + 1).is_some_and(|t| t.kind() == K::LPAREN) => {
                    let negated = at(i + 2).is_some_and(|t| matches!(t.kind(), K::BANG | K::TILDE));
                    let name = i + 2 + usize::from(negated);
                    let Some(name_token) = at(name).filter(|t| port(t)) else {
                        continue;
                    };
                    // `if (rst == 1'b0)`.
                    let compared = at(name + 1)
                        .filter(|t| t.text() == "==")
                        .and_then(|_| at(name + 2))
                        .and_then(|t| vhdl_bit(t.text()));
                    let low = match compared {
                        Some(level) => (level == "'0'") != negated,
                        None => negated,
                    };
                    tested.push((key(name_token.text()), low));
                }
                _ => {}
            }
        }
        for (name, negedge) in edges {
            if tested.iter().any(|(n, _)| *n == name) {
                // An asynchronous reset: its edge says its level.
                if !self.levels.iter().any(|(n, _)| *n == name) {
                    self.levels.push((name, negedge));
                }
            } else if !self.clocks.contains(&name) {
                self.clocks.push(name);
            }
        }
        for level in tested {
            if !self.levels.iter().any(|(n, _)| *n == level.0) {
                self.levels.push(level);
            }
        }
    }
}

/// The bounds of a constrained VHDL array subtype, as a Verilog
/// dimension: `[W - 1:0]` for `unsigned(W - 1 downto 0)`.
fn verilog_dimension(subtype: &str) -> Option<String> {
    let inner = &subtype[subtype.find('(')? + 1..subtype.rfind(')')?];
    let lower = inner.to_ascii_lowercase();
    let (at, len) = match lower.find(" downto ") {
        Some(at) => (at, " downto ".len()),
        None => (lower.find(" to ")?, " to ".len()),
    };
    let (left, right) = (inner[..at].trim(), inner[at + len..].trim());
    (is_common_expression(left) && is_common_expression(right)).then(|| format!("[{left}:{right}]"))
}

/// A VHDL value in Verilog, when it reads the same or is a bit or a
/// boolean.
fn verilog_value(value: &str, subtype: &str) -> Option<String> {
    let value = value.trim();
    match value.to_ascii_lowercase().as_str() {
        "false" | "'0'" => return Some("1'b0".into()),
        "true" | "'1'" => return Some("1'b1".into()),
        _ => {}
    }
    let kept = match base(subtype).as_str() {
        "string" => value.starts_with('"'),
        "real" => value.parse::<f64>().is_ok(),
        _ => is_common_expression(value),
    };
    kept.then(|| value.to_owned())
}

impl Module {
    /// A module as it is declared.
    pub fn from_summary(module: &summary::Module) -> Module {
        Module {
            name: verilog_name(&module.name),
            parameters: module
                .parameters
                .iter()
                .map(|p| Parameter {
                    name: verilog_name(&p.name),
                    ty: p.ty.clone(),
                    default: p.default.clone(),
                    local: false,
                    todo: None,
                })
                .collect(),
            ports: module
                .ports
                .iter()
                .map(|p| ModulePort {
                    name: verilog_name(&p.name),
                    direction: p.direction,
                    ty: port_type(p),
                    unpacked: p.unpacked.clone(),
                    default: p.default.clone(),
                    todo: None,
                })
                .collect(),
            imports: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// An entity as Verilog sees it: its constant generics as parameters
    /// (typed with `sv`) and its ports as bits and vectors. A port of a
    /// type Verilog has no equivalent of is one bit, with a `TODO`.
    pub fn from_entity(entity: &Entity, sv: bool) -> Module {
        let parameters = entity
            .generics
            .iter()
            .filter_map(|g| {
                let name = verilog_name(&g.name);
                let subtype = match &g.kind {
                    GenericKind::Constant { subtype } => subtype,
                    GenericKind::Type => {
                        return Some(Parameter {
                            name,
                            ty: "type".into(),
                            default: None,
                            local: false,
                            todo: None,
                        });
                    }
                    GenericKind::Subprogram | GenericKind::Package => return None,
                };
                let ty = match base(subtype).as_str() {
                    "real" => "real",
                    "time" | "delay_length" => "time",
                    "integer" | "natural" | "positive" if sv => "int",
                    "string" if sv => "string",
                    "boolean" | "bit" if sv => "bit",
                    "std_logic" | "std_ulogic" if sv => "logic",
                    _ => "",
                };
                Some(Parameter {
                    name,
                    ty: ty.to_owned(),
                    default: (g.default.as_deref())
                        .filter(|_| ty != "time")
                        .and_then(|d| verilog_value(d, subtype)),
                    local: false,
                    todo: None,
                })
            })
            .collect();
        let ports = entity
            .ports
            .iter()
            .map(|p| {
                let mut todo = None;
                let kind = base(&p.subtype);
                let ty = if p.mode == Mode::View {
                    PortType::Interface(p.view.clone().unwrap_or_else(|| p.subtype.clone()))
                } else if is_bit(&p.subtype) || kind == "boolean" {
                    PortType::Bits(String::new())
                } else if matches!(kind.as_str(), "integer" | "natural" | "positive") {
                    PortType::Bits("[31:0]".into())
                } else if kind == "real" {
                    PortType::Named("real".into())
                } else if is_logic_vector(&p.subtype)
                    || matches!(kind.as_str(), "u_unsigned" | "u_signed")
                {
                    let dimension = verilog_dimension(&p.subtype).unwrap_or_else(|| {
                        todo = Some(if unconstrained(&p.subtype) {
                            "the width".to_owned()
                        } else {
                            format!("the width (VHDL `{}`)", p.subtype)
                        });
                        "[7:0]".to_owned()
                    });
                    match kind.ends_with("signed") && !kind.ends_with("unsigned") {
                        true => PortType::Bits(format!("signed {dimension}")),
                        false => PortType::Bits(dimension),
                    }
                } else {
                    todo = Some(format!("the type (VHDL `{}`)", p.subtype));
                    PortType::Bits(String::new())
                };
                ModulePort {
                    name: verilog_name(&p.name),
                    direction: match p.mode {
                        Mode::In => Some(Direction::Input),
                        Mode::Out | Mode::Buffer => Some(Direction::Output),
                        Mode::Inout | Mode::Linkage => Some(Direction::Inout),
                        Mode::View => None,
                    },
                    default: (p.default.as_deref())
                        .filter(|_| matches!(&ty, PortType::Bits(bits) if bits.is_empty()))
                        .and_then(|d| verilog_value(d, &p.subtype)),
                    ty,
                    unpacked: String::new(),
                    todo,
                }
            })
            .collect();
        Module {
            name: verilog_name(&entity.name),
            parameters,
            ports,
            imports: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// The module as a Verilog file can use it. What only SystemVerilog
    /// can say is left out or replaced, with a `TODO`: a type parameter
    /// is left out, a parameter of another type is
    /// untyped, a port of another type is one bit, and a width or a value
    /// written with a scope, a cast or an unsized literal is `[7:0]` or 0.
    fn in_verilog(&self, standard: Standard) -> Module {
        let is_verilog = |text: &str| is_verilog(text, standard);
        let sv = |what: &str, text: &str| format!("the {what} (SystemVerilog `{text}`)");
        let join = |todos: Vec<String>| (!todos.is_empty()).then(|| todos.join("; "));
        let mut notes = self.notes.clone();
        let mut parameters = Vec::new();
        for p in &self.parameters {
            if p.ty == "type" {
                let name = p.name.trim_end();
                notes.push(format!("the type parameter {name} has no Verilog form"));
                continue;
            }
            let mut todos: Vec<String> = p.todo.iter().cloned().collect();
            let ty = verilog_parameter_type(&p.ty, standard).unwrap_or_else(|| {
                todos.push(sv("type", &p.ty));
                String::new()
            });
            let default = p.default.clone().filter(|default| {
                let kept = is_verilog(default);
                if !kept {
                    todos.push(sv("value", default));
                }
                kept
            });
            parameters.push(Parameter {
                name: p.name.clone(),
                ty,
                default,
                local: p.local,
                todo: join(todos),
            });
        }
        let ports = (self.ports.iter())
            .map(|p| {
                let mut todos: Vec<String> = p.todo.iter().cloned().collect();
                let ty = match &p.ty {
                    PortType::Interface(_) => p.ty.clone(),
                    PortType::Bits(bits) => {
                        let bits = bits.strip_prefix("unsigned").unwrap_or(bits).trim();
                        // One range: Verilog has no vector of vectors.
                        if is_verilog(bits) && dimensions(bits).len() <= 1 {
                            PortType::Bits(bits.to_owned())
                        } else {
                            todos.push(sv("width", bits));
                            PortType::Bits("[7:0]".into())
                        }
                    }
                    PortType::Named(named) => match named.as_str() {
                        "integer" | "real" | "time" | "realtime" => p.ty.clone(),
                        "shortreal" => PortType::Named("real".into()),
                        "byte" => PortType::Bits("signed [7:0]".into()),
                        "shortint" => PortType::Bits("signed [15:0]".into()),
                        "int" => PortType::Bits("signed [31:0]".into()),
                        "longint" => PortType::Bits("signed [63:0]".into()),
                        _ => {
                            todos.push(sv("type", named));
                            PortType::Bits(String::new())
                        }
                    },
                };
                // An array of Verilog has both bounds: `[0:3]`.
                let ranges = dimensions(&p.unpacked).iter().all(|d| d.contains(':'));
                let unpacked = if ranges && is_verilog(&p.unpacked) {
                    p.unpacked.clone()
                } else {
                    todos.push(sv("dimensions", &p.unpacked));
                    String::new()
                };
                ModulePort {
                    name: p.name.clone(),
                    direction: p.direction,
                    ty,
                    unpacked,
                    default: p.default.clone().filter(|default| is_verilog(default)),
                    todo: join(todos),
                }
            })
            .collect();
        Module {
            name: self.name.clone(),
            parameters,
            ports,
            imports: self.imports.clone(),
            notes,
        }
    }
}

/// Whether `text` (a value, or the dimensions of a type) reads the same
/// in Verilog: it has no scope (`p::x`), cast, assignment pattern or
/// unsized literal (`'0`), no `$bits` and no keyword of SystemVerilog.
fn is_verilog(text: &str, standard: Standard) -> bool {
    let text = text.trim();
    if text.matches('"').count() == 2 && text.starts_with('"') && text.ends_with('"') {
        return true;
    }
    // After `'`, the base of a number: `8'hFF`, `'sd3`.
    let based = |rest: &str| {
        let rest = rest.strip_prefix(['s', 'S']).unwrap_or(rest);
        rest.starts_with(['b', 'B', 'o', 'O', 'd', 'D', 'h', 'H'])
    };
    !text.contains("::")
        && !text.contains('"')
        && text.split('\'').skip(1).all(based)
        && words(text).all(|word| {
            word != "$bits"
                && (K::keyword(word, Standard::Sv2023).is_none()
                    || K::keyword(word, standard).is_some())
        })
}

/// The type of a parameter in Verilog, which has a range, `integer`,
/// `real`, `realtime` and `time`; `None` for a type it cannot say.
fn verilog_parameter_type(ty: &str, standard: Standard) -> Option<String> {
    let ty = ty.trim();
    let end = ty
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(ty.len());
    let (first, rest) = (&ty[..end], ty[end..].trim());
    let range = (rest.is_empty() || rest.starts_with('['))
        && dimensions(rest).len() <= 1
        && is_verilog(rest, standard);
    let sign = matches!(rest, "" | "signed" | "unsigned");
    match first {
        "" | "signed" if range => Some(ty.to_owned()),
        "unsigned" if range => Some(rest.to_owned()),
        "logic" | "bit" | "reg" => verilog_parameter_type(rest, standard),
        "int" | "integer" | "shortint" | "longint" | "byte" if sign => Some("integer".into()),
        "real" | "realtime" | "time" if rest.is_empty() => Some(first.to_owned()),
        "shortreal" if rest.is_empty() => Some("real".into()),
        "string" if rest.is_empty() => Some(String::new()),
        _ => None,
    }
}

/// The standard generated Verilog is formatted as.
fn standard(config: &Config, sv: bool) -> Standard {
    let standard = if sv {
        config.verilog.sv_standard
    } else {
        config.verilog.standard
    };
    standard
        .as_str()
        .parse()
        .expect("config standards are parser standards")
}

/// Formats a whole Verilog file.
fn format(text: &str, config: &Config, sv: bool) -> Result<String, GenerateError> {
    let options = vfl_verilog_syntax::Options {
        standard: standard(config, sv),
        ..Default::default()
    };
    vfl_fmt::format_verilog(text, &config.format, &options)
        .map_err(|e| GenerateError::Format(e.to_string()))
}

/// Formats `inner` as the items of a module, and returns it without the
/// module and with one indentation level less.
fn format_fragment(inner: &str, config: &Config, sv: bool) -> Result<String, GenerateError> {
    let wrapped = format!("module vfl_generated_;\n{inner}\nendmodule\n");
    let out = format(&wrapped, config, sv)?;
    let lines: Vec<&str> = out.lines().collect();
    let body = lines
        .get(1..lines.len().saturating_sub(1))
        .unwrap_or_default();
    let unit = if config.format.use_tabs {
        "\t".to_owned()
    } else {
        " ".repeat(config.format.indent as usize)
    };
    let mut result = String::new();
    for line in body {
        result.push_str(line.strip_prefix(unit.as_str()).unwrap_or(line));
        result.push('\n');
    }
    Ok(result)
}

/// A `TODO` comment line for each thing of `module` that the generated
/// code cannot say.
fn todo_notes(module: &Module, indent: &str) -> String {
    (module.notes.iter())
        .map(|note| format!("{indent}// TODO: {note}.\n"))
        .collect()
}

/// `module #(.P(P)) label (.a(a));`, each parameter and port connected to
/// the same name, or to `placeholder`, one per line.
fn instantiation(module: &Module, label: &str, placeholder: Option<&str>) -> String {
    let list = |names: Vec<&str>| {
        names
            .iter()
            .map(|n| format!("    .{n}({})", placeholder.unwrap_or(n)))
            .collect::<Vec<_>>()
            .join(",\n")
    };
    let mut out = module.name.clone();
    let parameters: Vec<&str> = (module.parameters.iter())
        .filter(|p| !p.local)
        .map(|p| p.name.as_str())
        .collect();
    if !parameters.is_empty() {
        let _ = write!(out, " #(\n{}\n  )", list(parameters));
    }
    let _ = write!(out, " {label} (");
    if !module.ports.is_empty() {
        let names = module.ports.iter().map(|p| p.name.as_str()).collect();
        let _ = write!(out, "\n{}\n  ", list(names));
    }
    out.push_str(");");
    out
}

/// A module instantiation: `e #(.G(G)) u_e (.clk(clk), ...);`.
pub fn verilog_instance(
    module: &Module,
    config: &Config,
    sv: bool,
) -> Result<String, GenerateError> {
    let module = &match sv {
        true => module.clone(),
        false => module.in_verilog(standard(config, sv)),
    };
    let label = verilog_name(&expand(
        &config.generate.instance_label,
        plain(&module.name),
    ));
    let text =
        todo_notes(module, "") + &instantiation(module, &label, config.generate.placeholder());
    format_fragment(&text, config, sv)
}

/// A VHDL time (`10 ns`, `500 ps`) in nanoseconds.
fn nanoseconds(time: &str) -> Option<f64> {
    let time = time.trim();
    let unit = time.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '_');
    let value: f64 = time[..time.len() - unit.len()]
        .replace('_', "")
        .parse()
        .ok()?;
    let factor = match unit.trim().to_ascii_lowercase().as_str() {
        "fs" => 1e-6,
        "ps" => 1e-3,
        "ns" => 1.0,
        "us" => 1e3,
        "ms" => 1e6,
        "sec" => 1e9,
        _ => return None,
    };
    Some(value * factor)
}

/// A testbench in Verilog (`reg` and `wire`) or, with `sv`, SystemVerilog
/// (`logic`): a module without ports, a `localparam` for every parameter,
/// a signal for every port, the design under test, a clock for every
/// clock input, and `initial` blocks that hold the resets for
/// `reset_cycles` clock cycles and run the stimulus, which ends with
/// `$stop`.
///
/// `entity` is the VHDL side of `module` (the entity it was made from, or
/// the one made from it), which knows the clocks and the resets.
pub fn verilog_testbench(
    module: &Module,
    entity: &Entity,
    config: &Config,
    sv: bool,
) -> Result<String, GenerateError> {
    let module = &match sv {
        true => module.clone(),
        false => module.in_verilog(standard(config, sv)),
    };
    let generate = &config.generate;
    let name = verilog_name(&expand(&generate.testbench_name, plain(&module.name)));
    // The ports of both sides are the same ones in the same order, but
    // for the interface ports, which only this side has (or views).
    let signals = || (module.ports.iter()).filter(|p| !matches!(p.ty, PortType::Interface(_)));
    let sides = || signals().zip(entity.ports.iter().filter(|p| p.mode != Mode::View));
    let role = |names: Vec<&str>| -> Vec<&ModulePort> {
        sides()
            .filter(|(_, e)| names.contains(&e.name.as_str()))
            .map(|(p, _)| p)
            .collect()
    };
    let clocks = role(entity.clocks(generate)?.iter().map(|p| &*p.name).collect());
    let entity_resets = entity.resets(generate)?;
    // Each reset with the level that asserts it.
    let resets: Vec<(&ModulePort, &str)> = sides()
        .filter_map(|(p, e)| {
            let reset = entity_resets.iter().find(|r| r.name == e.name)?;
            Some((p, if reset.active_low { "1'b0" } else { "1'b1" }))
        })
        .collect();
    let released = |asserted: &str| if asserted == "1'b0" { "1'b1" } else { "1'b0" };
    let (period, period_todo) = match nanoseconds(&generate.clock_period) {
        Some(period) => (period, String::new()),
        None => (
            10.0,
            format!(
                "  // TODO: generate.clock_period is {}",
                generate.clock_period
            ),
        ),
    };

    let mut out = String::from("`timescale 1ns / 1ps\n\n");
    let _ = writeln!(out, "module {name};\n");
    out.push_str(&todo_notes(module, "  "));
    for import in &module.imports {
        let _ = match sv {
            true => writeln!(out, "  {import}"),
            false => writeln!(out, "  // TODO: `{import}` has no Verilog form."),
        };
    }
    if !(module.imports.is_empty() && module.notes.is_empty()) {
        out.push('\n');
    }
    // Parameters become constants, so the port types that use them stay valid.
    for p in &module.parameters {
        let ty = if p.ty.is_empty() {
            String::new()
        } else {
            format!("{} ", p.ty)
        };
        let chosen = generate.placeholder();
        let (value, choose) = match (&p.default, p.ty.as_str()) {
            (Some(default), _) => (default.as_str(), None),
            (None, "type") => ("logic", Some("the type to test with")),
            (None, _) if chosen.is_some() => (chosen.unwrap_or_default(), Some("choose a value")),
            (None, "string") => ("\"\"", Some("choose a value")),
            (None, _) => ("0", Some("choose a value")),
        };
        let todo = match p.todo.as_deref().or(choose) {
            Some(todo) => format!("  // TODO: {todo}"),
            None => String::new(),
        };
        let _ = writeln!(out, "  localparam {ty}{} = {value};{todo}", p.name);
    }
    if !module.parameters.is_empty() {
        out.push('\n');
    }
    if !clocks.is_empty() {
        let _ = writeln!(
            out,
            "  localparam real CLK_PERIOD = {period:?};{period_todo}\n"
        );
    }

    // One assignment per data input, for the stimulus to start from.
    let mut stimuli = String::new();
    for p in &module.ports {
        let ty = match &p.ty {
            PortType::Interface(interface) => {
                let _ = writeln!(
                    out,
                    "  // TODO: declare {} ({interface}), an interface of the design under test.",
                    p.name.trim_end()
                );
                continue;
            }
            // A variable cannot be driven by an `inout` port.
            PortType::Bits(bits) => {
                let keyword = match (p.direction, sv) {
                    (Some(Direction::Inout | Direction::Ref), _) => "wire",
                    (_, true) => "logic",
                    (Some(Direction::Input), false) => "reg",
                    (_, false) => "wire",
                };
                format!("{keyword} {bits}")
            }
            PortType::Named(named) => named.clone(),
        };
        let is_clock = clocks.iter().any(|c| c.name == p.name);
        let reset = resets.iter().find(|(r, _)| r.name == p.name);
        let single = matches!(&p.ty, PortType::Bits(bits) if !bits.contains('['));
        let initial = if is_clock {
            Some("1'b0".to_owned())
        } else if let Some((_, asserted)) = reset {
            Some((*asserted).to_owned())
        } else if p.direction != Some(Direction::Input) || !p.unpacked.is_empty() {
            None
        } else if let Some(default) = &p.default {
            Some(default.clone())
        } else {
            match &p.ty {
                PortType::Bits(_) if single => Some("1'b0".to_owned()),
                PortType::Bits(_) if sv => Some("'0".to_owned()),
                PortType::Bits(_) => Some("0".to_owned()),
                _ => None,
            }
        };
        if p.direction == Some(Direction::Input)
            && !is_clock
            && reset.is_none()
            && let Some(value) = generate.placeholder().or(initial.as_deref())
        {
            let _ = writeln!(stimuli, "    {} = {value};", p.name);
        }
        let todo = match &p.todo {
            Some(todo) => format!("  // TODO: {todo}"),
            None => String::new(),
        };
        let unpacked = match p.unpacked.is_empty() {
            true => String::new(),
            false => format!(" {}", p.unpacked),
        };
        let _ = match initial {
            Some(value) => writeln!(out, "  {ty} {}{unpacked} = {value};{todo}", p.name),
            None => writeln!(out, "  {ty} {}{unpacked};{todo}", p.name),
        };
    }

    // The design under test.
    out.push('\n');
    let label = verilog_name(&generate.testbench_instance);
    out.push_str("  ");
    out.push_str(&instantiation(module, &label, None));
    out.push('\n');

    for clock in &clocks {
        let _ = writeln!(
            out,
            "\n  always #(CLK_PERIOD / 2.0) {name} = ~{name};",
            name = clock.name
        );
    }

    let wait_cycles = |out: &mut String, cycles: u32| match clocks.first() {
        Some(clock) => {
            let _ = writeln!(out, "    repeat ({cycles}) @(posedge {});", clock.name);
        }
        None => {
            let _ = writeln!(out, "    #({cycles} * {period:?});");
        }
    };
    // Reset: held for `reset_cycles`, then released for good.
    if !resets.is_empty() {
        out.push_str("\n  initial begin : reset_gen\n");
        for (r, asserted) in &resets {
            let _ = writeln!(out, "    {} = {asserted};", r.name);
        }
        wait_cycles(&mut out, generate.reset_cycles);
        for (r, asserted) in &resets {
            let _ = writeln!(out, "    {} = {};", r.name, released(asserted));
        }
        out.push_str("  end\n");
    }

    // Stimulus.
    out.push_str("\n  initial begin : stimulus\n");
    if !resets.is_empty() {
        let all: Vec<String> = resets
            .iter()
            .map(|(r, asserted)| format!("{} == {}", r.name.trim_end(), released(asserted)))
            .collect();
        let _ = writeln!(out, "    wait ({});\n", all.join(" && "));
    }
    out.push_str("    // TODO: drive the inputs and check the outputs.\n");
    out.push_str(&stimuli);
    wait_cycles(&mut out, 100);
    out.push('\n');
    let _ = writeln!(out, "    $display(\"{}: done\");", plain(&name));
    // As `std.env.stop` in VHDL: the simulator stops without quitting.
    out.push_str("    $stop;\n  end\n\nendmodule\n");
    format(&out, config, sv)
}

#[cfg(test)]
mod tests;
