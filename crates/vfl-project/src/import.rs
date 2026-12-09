//! Library lists of other tools found in the tree: VUnit `run.py` scripts,
//! FuseSoC `.core` files, Edalize EDAM files, Vivado projects (`.xpr`) and
//! Tcl scripts (`read_vhdl`, `read_verilog`), Quartus settings (`.qsf`,
//! `.qip`), `.f` file lists, hdlmake `Manifest.py` and Questa/ModelSim
//! projects (`.mpf`), with the include directories and macros they give
//! Verilog files. Each is read without running anything: only what can be
//! seen statically counts, and a file that cannot be understood
//! contributes nothing.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use vfl_vendor::eval::{Tcl, normalize_path};
use vfl_vendor::tcl::{self, Word, WordKind};
use yaml_rust2::{Yaml, YamlLoader};

/// Library name to path patterns, relative to the tool file's directory
/// unless absolute.
pub type Libraries = BTreeMap<String, Vec<String>>;

/// Whether `path` may be a tool file worth reading.
pub fn is_tool_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "run.py" || name == "Manifest.py" || is_edam(name) {
        return true;
    }
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("core" | "xpr" | "qsf" | "qip" | "tcl" | "f" | "mpf")
    )
}

/// An Edalize EDAM file, as FuseSoC writes it (`name.eda.yml`) or as it is
/// often saved by hand (`edam.json`).
fn is_edam(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".eda.yml", ".eda.yaml", ".eda.json"]
        .iter()
        .any(|e| lower.ends_with(e))
        || matches!(lower.as_str(), "edam.yml" | "edam.yaml" | "edam.json")
}

/// What a tool file says of the project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Imported {
    pub libraries: Libraries,
    /// Directories searched for the files Verilog sources include,
    /// relative to the tool file's directory unless absolute.
    pub include_dirs: Vec<String>,
    /// Verilog macros, as `NAME` or `NAME=value`.
    pub defines: Vec<String>,
    /// The files it lists, in a library or not, as patterns like those of
    /// `libraries`: the ones its include directories and macros are for.
    /// Kept only when it gives some.
    pub sources: Vec<String>,
}

/// The `[verilog]` settings, which say what the Verilog sources are
/// called; none when Verilog files are not read.
pub type Verilog<'a> = Option<&'a vfl_config::VerilogConfig>;

/// The [`Verilog`] of `config`.
pub fn verilog_of(config: &vfl_config::Config) -> Verilog<'_> {
    Some(&config.verilog).filter(|v| v.loaded())
}

impl Imported {
    fn is_empty(&self) -> bool {
        self.libraries.is_empty() && self.include_dirs.is_empty() && self.defines.is_empty()
    }

    fn include_dir(&mut self, dir: String) {
        if !self.include_dirs.contains(&dir) {
            self.include_dirs.push(dir);
        }
    }

    /// Defines `name` as `value`, written `NAME=value`, or as nothing.
    fn define(&mut self, name: &str, value: Option<&str>) {
        let define = match value {
            Some(value) => format!("{name}={value}"),
            None => name.to_owned(),
        };
        if !name.is_empty() && !self.defines.contains(&define) {
            self.defines.push(define);
        }
    }

    /// `+incdir+a+b` or `+define+A=1+B`, as simulators take them, with
    /// directories relative to `base`. Whether `word` is one of them.
    fn plus_argument(&mut self, word: &str, base: &str) -> bool {
        if let Some(dirs) = word.strip_prefix("+incdir+") {
            for dir in dirs.split('+').filter(|d| !d.is_empty()) {
                self.include_dir(join_path(base, dir));
            }
        } else if let Some(defines) = word.strip_prefix("+define+") {
            for define in defines.split('+') {
                self.define(define, None);
            }
        } else {
            return false;
        }
        true
    }
}

/// The library assignments a tool file makes, and the Verilog include
/// directories and macros it gives, if it is one.
pub fn import(path: &Path, verilog: Verilog) -> Option<Imported> {
    let mut imported = read(path, verilog)?;
    if imported.include_dirs.is_empty() && imported.defines.is_empty() {
        imported.sources.clear();
    }
    (!imported.is_empty()).then_some(imported)
}

fn read(path: &Path, verilog: Verilog) -> Option<Imported> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if extension.as_deref() == Some("f") {
        return Some(filelist(path));
    }
    let text = std::fs::read_to_string(path).ok()?;
    let imported = match extension.as_deref() {
        _ if is_edam(name) => edam(&text, verilog),
        Some("py") if name == "Manifest.py" => hdlmake(&text, path, verilog),
        Some("mpf") => questa_project(&text, verilog),
        Some("py") => vunit(&text),
        Some("core") => fusesoc(&text, verilog),
        Some("xpr") => vivado_project(&text, path, verilog),
        Some("tcl") => vivado_tcl(&text, path),
        Some("qsf" | "qip") => quartus(&text, path),
        _ => return None,
    };
    Some(imported)
}

/// Whether `path` is a Verilog or SystemVerilog source by its name: one
/// of the `[verilog]` extensions.
fn is_verilog_path(path: &str, verilog: Verilog) -> bool {
    let extension = path.rsplit_once('.').map_or("", |(_, e)| e);
    verilog.is_some_and(|v| v.standard_for_extension(extension).is_some())
}

/// Whether `path` is a VHDL, Verilog or SystemVerilog source by its name.
fn is_hdl_path(path: &str, verilog: Verilog) -> bool {
    is_vhdl_path(path) || is_verilog_path(path, verilog)
}

/// The directory of the file at `path`, `.` for a bare name.
fn directory(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.rsplit_once('/')
        .map_or(".".to_owned(), |(dir, _)| dir.to_owned())
}

fn is_vhdl_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".vhd", ".vhdl", ".vho", ".vht"]
        .iter()
        .any(|e| lower.ends_with(e))
}

/// A literal path as a glob pattern.
fn literal(path: &str) -> String {
    globset::escape(&path.replace('\\', "/"))
}

fn add(libraries: &mut Libraries, library: &str, pattern: String) {
    let patterns = libraries.entry(library.to_owned()).or_default();
    if !patterns.contains(&pattern) {
        patterns.push(pattern);
    }
}

// ---- VUnit -------------------------------------------------------------------

/// A Python token, as far as reading `run.py` needs.
#[derive(Debug, Clone, PartialEq)]
enum Py {
    Name(String),
    Str(String),
    Punct(char),
}

fn python_tokens(text: &str) -> Vec<Py> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '#' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            // String prefixes: r"", f"", rb"" ...
            if i < chars.len()
                && (chars[i] == '"' || chars[i] == '\'')
                && word.len() <= 2
                && word.chars().all(|c| "rRfFbBuU".contains(c))
            {
                continue;
            }
            tokens.push(Py::Name(word));
        } else if c == '"' || c == '\'' {
            let triple = chars.get(i + 1) == Some(&c) && chars.get(i + 2) == Some(&c);
            let quote_len = if triple { 3 } else { 1 };
            i += quote_len;
            let mut value = String::new();
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    value.push(chars[i + 1]);
                    i += 2;
                    continue;
                }
                if chars[i] == c
                    && (!triple || (chars.get(i + 1) == Some(&c) && chars.get(i + 2) == Some(&c)))
                {
                    i += quote_len;
                    break;
                }
                if !triple && chars[i] == '\n' {
                    break;
                }
                value.push(chars[i]);
                i += 1;
            }
            tokens.push(Py::Str(value));
        } else if c == '\\' && chars.get(i + 1) == Some(&'\n') {
            // A line continuation.
            i += 2;
        } else if c == '\n' {
            tokens.push(Py::Punct('\n'));
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else {
            tokens.push(Py::Punct(c));
            i += 1;
        }
    }
    tokens
}

/// The path an expression builds from its string literals and known
/// variables, in order: `ROOT / "src" / "*.vhd"`, `join(root, "a.vhd")`,
/// `f"{root}/src/*.vhd"`. Leading parts that are not known are taken as
/// the script's directory.
fn python_path(tokens: &[Py], variables: &HashMap<String, String>) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for token in tokens {
        match token {
            Py::Str(s) => {
                // An f-string placeholder at the start: `{root}/src`.
                let s = match s.strip_prefix('{') {
                    Some(rest) => match rest.find('}') {
                        Some(end) => {
                            let name = &rest[..end];
                            let value = variables.get(name).cloned().unwrap_or_default();
                            format!("{value}/{}", &rest[end + 1..])
                        }
                        None => s.clone(),
                    },
                    None => s.clone(),
                };
                parts.push(s);
            }
            Py::Name(n) => {
                if let Some(value) = variables.get(n) {
                    parts.push(value.clone());
                }
            }
            Py::Punct(_) => {}
        }
    }
    let joined = parts
        .iter()
        .map(|p| p.trim_matches('/'))
        .filter(|p| !p.is_empty() && *p != ".")
        .collect::<Vec<_>>()
        .join("/");
    (!joined.is_empty()).then_some(joined)
}

/// Splits `tokens[start..]` (just after an opening parenthesis) at its
/// top-level commas, up to the closing parenthesis.
fn call_arguments(tokens: &[Py], start: usize) -> Vec<&[Py]> {
    let mut depth = 0;
    let mut args = Vec::new();
    let mut from = start;
    for (i, token) in tokens.iter().enumerate().skip(start) {
        match token {
            Py::Punct('(' | '[' | '{') => depth += 1,
            Py::Punct(')' | ']' | '}') if depth > 0 => depth -= 1,
            Py::Punct(')') => {
                if i > from {
                    args.push(&tokens[from..i]);
                }
                return args;
            }
            Py::Punct(',') if depth == 0 => {
                args.push(&tokens[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    args
}

/// The tokens of a statement starting at `start`: up to the end of the
/// logical line (balanced brackets).
fn statement_end(tokens: &[Py], start: usize) -> usize {
    let mut depth = 0i32;
    for (i, token) in tokens.iter().enumerate().skip(start) {
        match token {
            Py::Punct('(' | '[' | '{') => depth += 1,
            Py::Punct(')' | ']' | '}') => {
                depth -= 1;
                if depth < 0 {
                    return i;
                }
            }
            Py::Punct(';' | '\n') if depth == 0 => return i,
            Py::Name(n) if depth == 0 && i > start && is_statement_keyword(n) => return i,
            _ => {}
        }
    }
    tokens.len()
}

fn is_statement_keyword(name: &str) -> bool {
    matches!(
        name,
        "def" | "for" | "if" | "import" | "from" | "return" | "with" | "class"
    )
}

/// The items of the first `[...]` list in `tokens`.
fn list_items(tokens: &[Py]) -> Vec<&[Py]> {
    let mut items = Vec::new();
    let Some(open) = tokens.iter().position(|t| *t == Py::Punct('[')) else {
        return items;
    };
    let mut depth = 0;
    let mut from = open + 1;
    for (i, token) in tokens.iter().enumerate().skip(open + 1) {
        match token {
            Py::Punct('(' | '[' | '{') => depth += 1,
            Py::Punct(']') if depth == 0 => {
                if i > from {
                    items.push(&tokens[from..i]);
                }
                break;
            }
            Py::Punct(')' | ']' | '}') => depth -= 1,
            Py::Punct(',') if depth == 0 => {
                items.push(&tokens[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    items
}

/// `lib = vu.add_library("lib")` and `lib.add_source_files("src/*.vhd")`,
/// with its `include_dirs=[...]` and `defines={"NAME": "value"}`.
fn vunit(text: &str) -> Imported {
    let tokens = python_tokens(text);
    let mut imported = Imported::default();
    let libraries = &mut imported.libraries;
    // Variables holding a library, and variables holding a path.
    let mut library_vars: HashMap<String, String> = HashMap::new();
    let mut path_vars: HashMap<String, String> = HashMap::new();
    let mut keyword_dirs: Vec<String> = Vec::new();
    let mut keyword_defines: Vec<(String, String)> = Vec::new();
    let mut sources: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        // `NAME = ...`
        if let (Some(Py::Name(var)), Some(Py::Punct('=')), next) =
            (tokens.get(i), tokens.get(i + 1), tokens.get(i + 2))
            && next != Some(&Py::Punct('='))
        {
            let end = statement_end(&tokens, i + 2);
            let value = &tokens[i + 2..end];
            if let Some(library) = library_in(value) {
                library_vars.insert(var.clone(), library);
            } else if value
                .iter()
                .any(|t| matches!(t, Py::Name(n) if n == "__file__") || matches!(t, Py::Str(_)))
                && !value
                    .iter()
                    .any(|t| matches!(t, Py::Name(n) if n.starts_with("add_")))
            {
                let value = python_path(value, &path_vars).unwrap_or_default();
                path_vars.insert(var.clone(), value);
            }
        }
        // `X.add_source_files(...)` or `X.add_source_file(...)`.
        if let Some(Py::Name(method)) = tokens.get(i)
            && (method == "add_source_files" || method == "add_source_file")
            && tokens.get(i + 1) == Some(&Py::Punct('('))
            && i >= 2
            && tokens[i - 1] == Py::Punct('.')
        {
            let library = match &tokens[i - 2] {
                Py::Name(var) => library_vars.get(var).cloned(),
                // `vu.add_library("lib").add_source_files(...)`.
                Py::Punct(')') => {
                    let open = (0..i - 2).rev().find(|&j| tokens[j] == Py::Punct('('));
                    open.and_then(|j| library_in(&tokens[j.saturating_sub(1)..i - 1]))
                }
                _ => None,
            };
            let args = call_arguments(&tokens, i + 2);
            if let Some(first) = args.first()
                && let Some(pattern) = python_path(first, &path_vars)
            {
                if let Some(library) = library {
                    add(libraries, &library, pattern.clone());
                }
                sources.push(pattern);
            }
            for arg in &args {
                let arg: Vec<Py> =
                    (arg.iter().filter(|t| **t != Py::Punct('\n')).cloned()).collect();
                match arg.as_slice() {
                    [Py::Name(name), Py::Punct('='), value @ ..] if name == "include_dirs" => {
                        for dir in list_items(value) {
                            if let Some(dir) = python_path(dir, &path_vars) {
                                keyword_dirs.push(dir);
                            }
                        }
                    }
                    [Py::Name(name), Py::Punct('='), value @ ..] if name == "defines" => {
                        for pair in value.windows(3) {
                            if let [Py::Str(name), Py::Punct(':'), Py::Str(value)] = pair {
                                keyword_defines.push((name.clone(), value.clone()));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        i += 1;
    }
    imported.sources = sources;
    for dir in keyword_dirs {
        imported.include_dir(dir);
    }
    for (name, value) in keyword_defines {
        imported.define(
            &name,
            Some(&value).filter(|v| !v.is_empty()).map(String::as_str),
        );
    }
    let libraries = &mut imported.libraries;
    // OSVVM comes with VUnit: adding a file to it must not make the few
    // files in the tree look like the whole library. (`vunit_lib` is kept:
    // only VUnit's own tests add to it, next to its sources.)
    let builtins = tokens.iter().any(|t| {
        matches!(t, Py::Name(n) if matches!(
            n.as_str(),
            "add_vhdl_builtins" | "add_osvvm" | "add_builtins" | "add_verification_components"
                | "add_random" | "add_com" | "add_json4vhdl" | "add_array_util"
        ))
    });
    if builtins {
        libraries.retain(|name, _| !name.eq_ignore_ascii_case("osvvm"));
    }
    imported
}

/// The library named by `add_library("name")` or `library("name")` in
/// `tokens`.
fn library_in(tokens: &[Py]) -> Option<String> {
    let tokens: Vec<&Py> = tokens.iter().filter(|t| **t != Py::Punct('\n')).collect();
    tokens.windows(3).find_map(|w| match w {
        [Py::Name(m), Py::Punct('('), Py::Str(name)] if m == "add_library" || m == "library" => {
            Some(name.clone())
        }
        _ => None,
    })
}

// ---- FuseSoC -----------------------------------------------------------------

/// Whether a FuseSoC or EDAM file type is one of the sources vfl reads;
/// by the name of the file when it has no type.
fn is_hdl_type(file_type: Option<&str>, path: &str, verilog: Verilog) -> bool {
    match file_type {
        Some(t) => t.starts_with("vhdlSource") || is_verilog_type(file_type, path, verilog),
        None => is_hdl_path(path, verilog),
    }
}

/// Whether a FuseSoC or EDAM file type is Verilog or SystemVerilog; by
/// the name of the file when it has no type. An include file is one by
/// its type or its name: a C header is an include file too.
fn is_verilog_type(file_type: Option<&str>, path: &str, verilog: Verilog) -> bool {
    match file_type {
        Some(t) => {
            verilog.is_some()
                && (t.starts_with("verilogSource") || t.starts_with("systemVerilogSource"))
        }
        None => is_verilog_path(path, verilog),
    }
}

/// `parameters: { NAME: { paramtype: vlogdefine, default: value } }`: the
/// macros that have a value without anything said on the command line.
fn vlogdefine_parameters(document: &Yaml, imported: &mut Imported) {
    let Yaml::Hash(parameters) = &document["parameters"] else {
        return;
    };
    for (name, parameter) in parameters {
        let Some(name) = name.as_str() else {
            continue;
        };
        if parameter["paramtype"].as_str() != Some("vlogdefine") {
            continue;
        }
        match &parameter["default"] {
            Yaml::Boolean(true) => imported.define(name, None),
            Yaml::Integer(value) => imported.define(name, Some(&value.to_string())),
            Yaml::Real(value) | Yaml::String(value) => imported.define(name, Some(value)),
            _ => {}
        }
    }
}

/// `filesets: { name: { files: [...], file_type: ..., logical_name: lib } }`.
/// A Verilog file with `is_include_file` gives its directory, or its
/// `include_path`, as an include directory. The `vlogdefine` parameters
/// are not read: they are those of a target, for every core it builds,
/// and given to the files of this core alone they would leave the cores
/// it depends on without them.
fn fusesoc(text: &str, verilog: Verilog) -> Imported {
    let mut imported = Imported::default();
    let Ok(documents) = YamlLoader::load_from_str(text) else {
        return imported;
    };
    let Some(document) = documents.first() else {
        return imported;
    };
    let Yaml::Hash(filesets) = &document["filesets"] else {
        return imported;
    };
    for fileset in filesets.values() {
        let fileset_library = fileset["logical_name"].as_str();
        let fileset_type = fileset["file_type"].as_str();
        let Yaml::Array(files) = &fileset["files"] else {
            continue;
        };
        for file in files {
            let (path, library, file_type) = match file {
                Yaml::String(path) => (path.as_str(), fileset_library, fileset_type),
                Yaml::Hash(entry) => {
                    let Some((Yaml::String(path), options)) = entry.iter().next() else {
                        continue;
                    };
                    let file_type = options["file_type"].as_str().or(fileset_type);
                    if options["is_include_file"].as_bool() == Some(true) {
                        if is_verilog_type(file_type, path, verilog)
                            || is_verilog_path(path, verilog)
                        {
                            let dir = options["include_path"].as_str();
                            imported
                                .include_dir(dir.map_or_else(|| directory(path), str::to_owned));
                            imported.sources.push(literal(path));
                        }
                        continue;
                    }
                    (
                        path.as_str(),
                        options["logical_name"].as_str().or(fileset_library),
                        file_type,
                    )
                }
                _ => continue,
            };
            if !is_hdl_type(file_type, path, verilog) {
                continue;
            }
            imported.sources.push(literal(path));
            if let Some(library) = library {
                add(&mut imported.libraries, library, literal(path));
            }
        }
    }
    imported
}

// ---- Vivado ------------------------------------------------------------------

/// The value of attribute `name` in an XML start tag.
fn xml_attribute<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
    let end = tag[at..].find('"')?;
    Some(&tag[at..at + end])
}

fn xml_unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// `<File Path="$PSRCDIR/sources_1/new/top.vhd"> ... <Attr Name="Library"
/// Val="lib"/> ... </File>`. Files without a library go to
/// `xil_defaultlib`, as in Vivado. `<Option Name="IncludeDirs" Val="a;b"/>`
/// and `<Option Name="VerilogDefine" Val="A=1;B"/>` of a file set give
/// include directories and macros.
fn vivado_project(text: &str, path: &Path, verilog: Verilog) -> Imported {
    let mut imported = Imported::default();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let in_project = |file: &str| {
        file.replace("$PSRCDIR", &format!("{stem}.srcs"))
            .replace("$PPRDIR/", "")
            .replace("$PPRDIR", ".")
    };
    for option in text.split("<Option ").skip(1) {
        let option = &option[..option.find('>').unwrap_or(option.len())];
        let (Some(name), Some(value)) = (
            xml_attribute(option, "Name"),
            xml_attribute(option, "Val").map(xml_unescape),
        ) else {
            continue;
        };
        let values = value.split(';').map(str::trim).filter(|v| !v.is_empty());
        match name.to_ascii_lowercase().as_str() {
            "includedirs" | "include_dirs" | "verilogdir" => {
                for dir in values {
                    imported.include_dir(join_path("", &in_project(dir)));
                }
            }
            "verilogdefine" | "verilog_define" => {
                for define in values.flat_map(str::split_whitespace) {
                    imported.define(define, None);
                }
            }
            _ => {}
        }
    }
    let mut rest = text;
    while let Some(start) = rest.find("<File ") {
        rest = &rest[start..];
        let tag_end = rest.find('>').unwrap_or(rest.len());
        let tag = &rest[..tag_end];
        let self_closing = tag.ends_with('/');
        let body_end = if self_closing {
            tag_end
        } else {
            rest.find("</File>").unwrap_or(rest.len())
        };
        let body = &rest[tag_end.min(body_end)..body_end];
        if let Some(file) = xml_attribute(tag, "Path").map(xml_unescape)
            && is_hdl_path(&file, verilog)
        {
            let library = body
                .split("<Attr ")
                .skip(1)
                .find(|a| xml_attribute(a, "Name") == Some("Library"))
                .and_then(|a| xml_attribute(a, "Val"))
                .map(xml_unescape)
                .unwrap_or_else(|| "xil_defaultlib".to_owned());
            let pattern = literal(&in_project(&file));
            imported.sources.push(pattern.clone());
            add(&mut imported.libraries, &library, pattern);
        }
        rest = &rest[body_end.max(1)..];
    }
    imported
}

/// A file word of a Tcl script as a pattern relative to the script's
/// directory (or absolute): a whole `[glob ...]` stays a pattern, anything
/// else is a literal path.
fn tcl_path(tcl: &Tcl, text: &str, word: &Word) -> Option<String> {
    let (path, is_glob) = tcl.path(text, word)?;
    Some(if is_glob { path } else { literal(&path) })
}

/// The items of a Tcl word that is a list (`{a b}`, `[list $a b]`), or the
/// word itself.
fn tcl_items(text: &str, word: &Word) -> Vec<Word> {
    let written = word.text(text);
    let (kind, inner) = if word.kind == WordKind::Braced {
        (WordKind::Braced, word.inner)
    } else if written.starts_with("[list ") && written.ends_with(']') {
        let (start, end) = (word.inner.start(), word.inner.end());
        let inner = vfl_syntax::TextRange::new(
            start + vfl_syntax::TextSize::from(6),
            end - vfl_syntax::TextSize::from(1),
        );
        (WordKind::Bare, inner)
    } else {
        return vec![word.clone()];
    };
    tcl::list_items(text, inner)
        .into_iter()
        .map(|range| Word {
            kind,
            range,
            inner: range,
        })
        .collect()
}

/// The include directories or macros a Vivado property or option gives:
/// `include_dirs {a b}`, `verilog_define {A=1 B}`.
fn vivado_verilog_option(tcl: &Tcl, text: &str, name: &str, value: &Word, imported: &mut Imported) {
    match name.trim_start_matches('-').to_ascii_lowercase().as_str() {
        "include_dirs" => {
            for dir in tcl_items(text, value) {
                if let Some((dir, false)) = tcl.path(text, &dir) {
                    imported.include_dir(dir);
                }
            }
        }
        "verilog_define" => {
            for define in tcl_items(text, value) {
                if let Some(define) = tcl.word(text, &define) {
                    imported.define(&define, None);
                }
            }
        }
        _ => {}
    }
}

/// `read_vhdl [-library lib] [-vhdl2008] files` and `read_verilog
/// [-library lib] [-sv] files`; files without a library go to
/// `xil_defaultlib`. `set_property include_dirs {a b} [current_fileset]`,
/// `set_property verilog_define {A=1 B} ...` and the same options of
/// `synth_design` give include directories and macros.
fn vivado_tcl(text: &str, script: &Path) -> Imported {
    let mut tcl = Tcl::new(script);
    let mut imported = Imported::default();
    for command in tcl::parse(text).commands {
        let words = &command.words;
        match command.name(text) {
            "read_vhdl" | "read_verilog" => {}
            "set_property" => {
                if let [_, name, value, ..] = words.as_slice() {
                    vivado_verilog_option(&tcl, text, name.text(text), value, &mut imported);
                }
                continue;
            }
            "synth_design" => {
                for pair in words.windows(2) {
                    vivado_verilog_option(&tcl, text, pair[0].text(text), &pair[1], &mut imported);
                }
                continue;
            }
            _ => {
                tcl.run(text, words);
                continue;
            }
        }
        let mut library = "xil_defaultlib".to_owned();
        let mut files: Vec<Word> = Vec::new();
        let mut i = 1;
        while i < words.len() {
            let word = &words[i];
            match word.text(text) {
                "-library" | "-lib" => {
                    if let Some(name) = words.get(i + 1).and_then(|w| tcl.word(text, w)) {
                        library = name;
                    }
                    i += 1;
                }
                w if w.starts_with('-') && word.kind == WordKind::Bare => {}
                // `{a.vhd b.vhd}`: a list.
                _ => files.extend(tcl_items(text, word)),
            }
            i += 1;
        }
        for file in files {
            if let Some(pattern) = tcl_path(&tcl, text, &file) {
                imported.sources.push(pattern.clone());
                add(&mut imported.libraries, &library, pattern);
            }
        }
    }
    imported
}

// ---- Quartus -----------------------------------------------------------------

/// `set_global_assignment -name VHDL_FILE path [-library lib]`, and the
/// same for `VERILOG_FILE` and `SYSTEMVERILOG_FILE`; files without a
/// library are left to inference. `-name SEARCH_PATH dir` gives an include
/// directory and `-name VERILOG_MACRO "NAME=value"` a macro.
fn quartus(text: &str, script: &Path) -> Imported {
    let mut tcl = Tcl::new(script);
    let mut imported = Imported::default();
    for command in tcl::parse(text).commands {
        let words = &command.words;
        if command.name(text) != "set_global_assignment" {
            tcl.run(text, words);
            continue;
        }
        let mut name = None;
        let mut library = None;
        let mut value = None;
        let mut i = 1;
        while i < words.len() {
            match words[i].text(text).to_ascii_lowercase().as_str() {
                "-name" => {
                    name = words.get(i + 1).map(|w| w.text(text));
                    i += 1;
                }
                "-library" => {
                    library = words.get(i + 1).and_then(|w| tcl.word(text, w));
                    i += 1;
                }
                w if w.starts_with('-') && words[i].kind == WordKind::Bare => i += 1,
                _ => value = value.or(Some(&words[i])),
            }
            i += 1;
        }
        let (Some(name), Some(value)) = (name, value) else {
            continue;
        };
        match name.to_ascii_uppercase().as_str() {
            "VHDL_FILE" | "VERILOG_FILE" | "SYSTEMVERILOG_FILE" => {
                if let Some(pattern) = tcl_path(&tcl, text, value) {
                    if let Some(library) = library {
                        add(&mut imported.libraries, &library, pattern.clone());
                    }
                    imported.sources.push(pattern);
                }
            }
            "SEARCH_PATH" => {
                if let Some((dir, false)) = tcl.path(text, value) {
                    imported.include_dir(dir);
                }
            }
            "VERILOG_MACRO" => {
                if let Some(define) = tcl.word(text, value) {
                    imported.define(&define, None);
                }
            }
            _ => {}
        }
    }
    imported
}

// ---- Edalize -----------------------------------------------------------------

/// `files: [{name: path, file_type: vhdlSource-2008, logical_name: lib}]`,
/// paths relative to the EDAM file (its work root). JSON is read as YAML.
/// A Verilog file with `is_include_file` gives its directory, or its
/// `include_path`, as an include directory; `vlogdefine: {NAME: value}`
/// and the `vlogdefine` parameters with a default give macros.
fn edam(text: &str, verilog: Verilog) -> Imported {
    let mut imported = Imported::default();
    let Ok(documents) = YamlLoader::load_from_str(text) else {
        return imported;
    };
    let Some(document) = documents.first() else {
        return imported;
    };
    vlogdefine_parameters(document, &mut imported);
    if let Yaml::Hash(defines) = &document["vlogdefine"] {
        for (name, value) in defines {
            let value = match value {
                Yaml::Integer(value) => Some(value.to_string()),
                Yaml::Real(value) | Yaml::String(value) => Some(value.clone()),
                _ => None,
            };
            if let Some(name) = name.as_str() {
                imported.define(name, value.as_deref());
            }
        }
    }
    let Yaml::Array(files) = &document["files"] else {
        return imported;
    };
    for file in files {
        let Some(path) = file["name"].as_str() else {
            continue;
        };
        let file_type = file["file_type"].as_str();
        if file["is_include_file"].as_bool() == Some(true) {
            if is_verilog_type(file_type, path, verilog) || is_verilog_path(path, verilog) {
                let dir = file["include_path"].as_str();
                imported.include_dir(dir.map_or_else(|| directory(path), str::to_owned));
                imported.sources.push(literal(path));
            }
            continue;
        }
        if !is_hdl_type(file_type, path, verilog) {
            continue;
        }
        imported.sources.push(literal(path));
        if let Some(library) = file["logical_name"].as_str()
            && !library.is_empty()
        {
            add(&mut imported.libraries, library, literal(path));
        }
    }
    imported
}

// ---- File lists ----------------------------------------------------------------

/// How deep `-f` files may nest.
const FILELIST_DEPTH: usize = 8;

/// A `.f` file list, as simulators, Verible or Slang read it: paths after
/// `-makelib lib` (up to `-endlib`) or `-work lib` go to that library;
/// `-f file` (relative to the top list's directory, taken as the one the
/// tool runs in) and `-F file` (relative to the list naming it) are read
/// in turn. `+incdir+a+b` and `-incdir dir` (or `-I dir`) give include
/// directories, `+define+A=1+B` and `-define A=1` (or `-DA=1`) macros;
/// options are read in either case (`-INCDIR`), and `-v`, `-y` and other
/// options are skipped. Files in no library are left
/// to inference.
fn filelist(path: &Path) -> Imported {
    let mut imported = Imported::default();
    let mut list = FileList {
        top: path.parent().unwrap_or(Path::new(".")).to_owned(),
        library: None,
        seen: Vec::new(),
        imported: &mut imported,
    };
    list.read(path, "", "", 0);
    imported
}

struct FileList<'a> {
    /// The top list's directory.
    top: PathBuf,
    /// The library of the paths read now.
    library: Option<String>,
    seen: Vec<PathBuf>,
    imported: &'a mut Imported,
}

impl FileList<'_> {
    /// Reads the list at `path`, in `dir` (relative to the top list's
    /// directory), whose plain paths are relative to `base`: `dir` for a
    /// list named by `-F`, the top list's directory otherwise.
    fn read(&mut self, path: &Path, dir: &str, base: &str, depth: usize) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        if depth > FILELIST_DEPTH || self.seen.contains(&canonical) {
            return;
        }
        self.seen.push(canonical);
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let words = filelist_words(&text);
        let mut i = 0;
        while i < words.len() {
            let arg = words.get(i + 1).and_then(|w| expand_env(w));
            let Some(word) = expand_env(&words[i]) else {
                i += 1;
                continue;
            };
            // The simulators take their options in either case; `-f` and
            // `-F` differ, and `-I` and `-D` are also prefixes.
            match (word.as_str(), word.to_ascii_lowercase().as_str()) {
                ("-f" | "-F", _) => {
                    if let Some(file) = arg {
                        let relative_to_file = word == "-F";
                        let relative = join_path(if relative_to_file { dir } else { "" }, &file);
                        let nested = self.top.join(&relative);
                        let nested_dir = relative.rsplit_once('/').map_or("", |(d, _)| d);
                        let nested_base = if relative_to_file { nested_dir } else { "" };
                        self.read(&nested, nested_dir, nested_base, depth + 1);
                    }
                    i += 1;
                }
                (_, "-makelib") => {
                    self.library =
                        arg.map(|l| l.rsplit(['/', '\\']).next().unwrap_or("").to_owned());
                    i += 1;
                }
                (_, "-work") => {
                    self.library = arg;
                    i += 1;
                }
                (_, "-endlib") => self.library = None,
                ("-I", _) | (_, "-incdir") => {
                    if let Some(dir) = arg {
                        self.imported.include_dir(join_path(base, &dir));
                    }
                    i += 1;
                }
                ("-D", _) | (_, "-define") => {
                    if let Some(define) = arg {
                        self.imported.define(&define, None);
                    }
                    i += 1;
                }
                (
                    _,
                    "-v" | "-y" | "-l" | "-top" | "-o" | "-timescale" | "-reflib" | "-libmap"
                    | "-sv_lib" | "-sv_root" | "-cuname",
                ) => i += 1,
                (w, _) if self.imported.plus_argument(w, base) => {}
                (w, _) if w.starts_with("-I") => {
                    self.imported.include_dir(join_path(base, &w[2..]))
                }
                (w, _) if w.starts_with("-D") => self.imported.define(&w[2..], None),
                (w, _) if w.starts_with('-') || w.starts_with('+') => {}
                // Every other word is a source, VHDL or Verilog.
                (file, _) => {
                    let pattern = literal(&join_path(base, file));
                    if let Some(library) = self.library.as_deref().filter(|l| !l.is_empty()) {
                        add(&mut self.imported.libraries, library, pattern.clone());
                    }
                    self.imported.sources.push(pattern);
                }
            }
            i += 1;
        }
    }
}

/// `file` relative to `base`, unless absolute.
fn join_path(base: &str, file: &str) -> String {
    let file = file.replace('\\', "/");
    let absolute = file.starts_with('/') || file.as_bytes().get(1) == Some(&b':');
    if absolute || base.is_empty() {
        normalize_path(&file)
    } else {
        normalize_path(&format!("{base}/{file}"))
    }
}

/// The words of a file list: `/* */`, `//` and `#` comments dropped, quoted
/// words kept whole.
fn filelist_words(text: &str) -> Vec<String> {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        clean.push_str(&rest[..start]);
        clean.push(' ');
        let after = &rest[start + 2..];
        rest = after.find("*/").map_or("", |end| &after[end + 2..]);
    }
    clean.push_str(rest);
    let mut words = Vec::new();
    for line in clean.lines() {
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let line = line.find("//").map_or(line, |at| &line[..at]);
        let mut word = String::new();
        let mut quote = None;
        for c in line.chars() {
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => word.push(c),
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c.is_whitespace() => {
                    if !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                }
                None => word.push(c),
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
    }
    words
}

/// `$VAR`, `${VAR}` and `$(VAR)` replaced by their values in the
/// environment; `None` if one is not set.
fn expand_env(word: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = word;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let (name, after) = match rest.chars().next() {
            Some(open @ ('{' | '(')) => {
                let close = if open == '{' { '}' } else { ')' };
                let end = rest.find(close)?;
                (&rest[1..end], &rest[end + 1..])
            }
            _ => {
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                (&rest[..end], &rest[end..])
            }
        };
        if name.is_empty() {
            return None;
        }
        out.push_str(&std::env::var(name).ok()?);
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

// ---- hdlmake -------------------------------------------------------------------

/// `library = "lib"` and `files = ["a.vhd", "dir"]` in the `Manifest.py`
/// at `path`, read without running it; a directory stands for the VHDL
/// files in it, and for the Verilog files it has (when Verilog files are
/// read: it takes listing the directory). Without `library`, the
/// files are left to inference. `include_dirs = ["inc"]` gives include
/// directories. `modules` need no following: each module's own
/// `Manifest.py` is found by the walk.
fn hdlmake(text: &str, path: &Path, verilog: Verilog) -> Imported {
    let tokens = python_tokens(text);
    let mut imported = Imported::default();
    let mut library = None;
    let mut files = Vec::new();
    let mut i = 0;
    while i + 1 < tokens.len() {
        if let (Py::Name(var), Py::Punct('=')) = (&tokens[i], &tokens[i + 1])
            && tokens.get(i + 2) != Some(&Py::Punct('='))
        {
            let end = statement_end(&tokens, i + 2);
            let mut strings = tokens[i + 2..end].iter().filter_map(|t| match t {
                Py::Str(s) => Some(s.clone()),
                _ => None,
            });
            match var.as_str() {
                "library" => library = strings.next_back(),
                "files" => files.extend(strings),
                "include_dirs" => {
                    for dir in strings {
                        imported.include_dir(join_path("", &dir));
                    }
                }
                _ => {}
            }
            i = end;
            continue;
        }
        // `files += [...]`.
        if let (Py::Name(var), Py::Punct('+'), Some(Py::Punct('='))) =
            (&tokens[i], &tokens[i + 1], tokens.get(i + 2))
            && var == "files"
        {
            let end = statement_end(&tokens, i + 3);
            files.extend(tokens[i + 3..end].iter().filter_map(|t| match t {
                Py::Str(s) => Some(s.clone()),
                _ => None,
            }));
            i = end;
            continue;
        }
        i += 1;
    }
    let is_dir = |file: &str| {
        let last = file.rsplit('/').next().unwrap_or(file);
        !last.contains('.') && !file.is_empty()
    };
    if !imported.include_dirs.is_empty() {
        imported.sources = (files.iter())
            .map(|file| file.trim_end_matches('/'))
            .map(|file| match is_dir(file) {
                true => format!("{}/*", literal(file)),
                false => literal(file),
            })
            .collect();
    }
    let Some(library) = library.filter(|l| !l.is_empty()) else {
        return imported;
    };
    let libraries = &mut imported.libraries;
    for file in files {
        let file = file.trim_end_matches('/');
        if is_hdl_path(file, verilog) {
            add(libraries, &library, literal(file));
        } else if is_dir(file) {
            // The Verilog files only where there are some: a pattern that
            // matches nothing is reported.
            let mut extensions = vec!["vhd", "vhdl"];
            if let Some(verilog) = verilog {
                let dir = path.parent().unwrap_or(Path::new(".")).join(file);
                let names: Vec<PathBuf> = std::fs::read_dir(&dir)
                    .map(|entries| entries.flatten().map(|e| e.path()).collect())
                    .unwrap_or_default();
                let holds = |extension: &str| {
                    (names.iter()).any(|p| p.extension().is_some_and(|x| x == extension))
                };
                let configured = verilog.extensions.iter().chain(&verilog.sv_extensions);
                extensions.extend(configured.map(String::as_str).filter(|e| holds(e)));
            }
            for extension in extensions {
                add(
                    libraries,
                    &library,
                    format!("{}/*.{extension}", literal(file)),
                );
            }
        }
    }
    imported
}

// ---- Questa / ModelSim ---------------------------------------------------------

/// `Project_File_N = path` with `Project_File_P_N = ... compile_to lib ...`
/// in a Questa or ModelSim project (`.mpf`). The `+incdir+` and `+define+`
/// of a file's `vlog_options {...}` give include directories and macros.
fn questa_project(text: &str, verilog: Verilog) -> Imported {
    let mut paths: HashMap<&str, &str> = HashMap::new();
    let mut properties: Vec<(&str, &str)> = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if let Some(n) = key.strip_prefix("Project_File_P_") {
            properties.push((n, value));
        } else if let Some(n) = key.strip_prefix("Project_File_") {
            paths.insert(n, value);
        }
    }
    let mut imported = Imported::default();
    for (n, value) in properties {
        let words: Vec<&str> = value.split_whitespace().collect();
        if let Some(at) = words.iter().position(|w| *w == "vlog_options") {
            for word in &words[at + 1..] {
                imported.plus_argument(word.trim_matches(['{', '}', '"']), "");
                if word.ends_with('}') || !words[at + 1].starts_with('{') {
                    break;
                }
            }
        }
        let property = |name: &str| {
            words
                .iter()
                .position(|w| *w == name)
                .and_then(|i| words.get(i + 1).copied())
        };
        let (Some(path), Some(library)) = (paths.get(n), property("compile_to")) else {
            continue;
        };
        let Some(path) = expand_env(path.trim_matches('"')) else {
            continue;
        };
        let hdl = match property("file_type") {
            Some(t) if t.eq_ignore_ascii_case("vhdl") => true,
            Some(t) => {
                verilog.is_some()
                    && ["verilog", "systemverilog"]
                        .iter()
                        .any(|hdl| t.eq_ignore_ascii_case(hdl))
            }
            None => is_hdl_path(&path, verilog),
        };
        if hdl {
            let pattern = literal(&join_path("", &path));
            imported.sources.push(pattern.clone());
            add(&mut imported.libraries, library, pattern);
        }
    }
    imported
}

/// What every tool file says, in path order.
pub fn import_all(files: &[PathBuf], verilog: Verilog) -> Vec<(PathBuf, Imported)> {
    files
        .iter()
        .filter_map(|f| import(f, verilog).map(|imported| (f.clone(), imported)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn libs(pairs: &[(&str, &[&str])]) -> Libraries {
        pairs
            .iter()
            .map(|(l, p)| (l.to_string(), p.iter().map(|s| s.to_string()).collect()))
            .collect()
    }

    #[test]
    fn vunit_run_py() {
        let text = r#"
from pathlib import Path
from vunit import VUnit

ROOT = Path(__file__).parent
SRC = ROOT / "src"
vu = VUnit.from_argv()
vu.add_vhdl_builtins()  # not a library of the project
lib = vu.add_library("lib")
lib.add_source_files(SRC / "*.vhd")
lib.add_source_files(ROOT / "test" / "tb_*.vhd")
vu.add_library("common").add_source_files(str(ROOT / "common" / "**" / "*.vhd"))
other = vu.add_library('other')
other.add_source_file(join(root, "other", "pkg.vhd"))
osvvm = vu.add_library("osvvm")
osvvm.add_source_files(ROOT / "my_osvvm_log.vhd")
tb = vu.library("lib")
tb.add_source_files(f"{ROOT}/more/*.vhd")
tb.add_source_files(
    ROOT / "sv" / "*.sv",
    include_dirs=[ROOT / "sv" / "include", "common"],
    defines={"SIM": "1", "FAST": ""},
)
vu.main()
"#;
        let imported = vunit(text);
        assert_eq!(imported.include_dirs, ["sv/include", "common"]);
        assert_eq!(imported.defines, ["SIM=1", "FAST"]);
        assert_eq!(
            vunit(text).libraries,
            libs(&[
                ("common", &["common/**/*.vhd"]),
                (
                    "lib",
                    &["src/*.vhd", "test/tb_*.vhd", "more/*.vhd", "sv/*.sv"]
                ),
                ("other", &["other/pkg.vhd"]),
            ])
        );
    }

    #[test]
    fn fusesoc_core() {
        let text = "CAPI=2:
name: ::uart:1.0
filesets:
  rtl:
    files:
      - rtl/uart_pkg.vhd
      - rtl/uart.vhd
      - rtl/fifo.v: {file_type: verilogSource}
      - rtl/uart.xdc: {file_type: xdc}
      - cpp/dpi.h: {file_type: cppSource, is_include_file: true}
      - include/uart_defs.vh: {is_include_file: true}
      - rtl/shared/cfg.svh: {is_include_file: true, include_path: rtl}
    file_type: vhdlSource-2008
    logical_name: uart_lib
  tb:
    files:
      - tb/tb_uart.vhd: {logical_name: tb_lib}
      - tb/helpers.vhd
    file_type: vhdlSource
targets:
  default:
    filesets: [rtl]
parameters:
  WIDTH: {datatype: int, default: 8, paramtype: vlogdefine}
  SYNTHESIS: {datatype: bool, default: true, paramtype: vlogdefine}
  RVFI: {datatype: bool, paramtype: vlogdefine}
  DEPTH: {datatype: int, default: 4, paramtype: vlogparam}
";
        let imported = fusesoc(text, Some(&Default::default()));
        assert_eq!(
            imported.libraries,
            libs(&[
                ("tb_lib", &["tb/tb_uart.vhd"]),
                (
                    "uart_lib",
                    &["rtl/uart_pkg.vhd", "rtl/uart.vhd", "rtl/fifo.v"]
                ),
            ])
        );
        assert_eq!(imported.include_dirs, ["include", "rtl"]);
        // The parameters of a target are not macros of these files.
        assert!(imported.defines.is_empty());
        assert_eq!(
            imported.sources,
            [
                "rtl/uart_pkg.vhd",
                "rtl/uart.vhd",
                "rtl/fifo.v",
                "include/uart_defs.vh",
                "rtl/shared/cfg.svh",
                "tb/tb_uart.vhd",
                "tb/helpers.vhd"
            ]
        );
        // A file without a type is Verilog by the `[verilog]` extensions;
        // none is when Verilog files are not read.
        let text = "filesets:\n  rtl:\n    files: [a.vp, b.v, c.vhd]\n    logical_name: l\n";
        let verilog = vfl_config::VerilogConfig {
            extensions: vec!["vp".into()],
            ..Default::default()
        };
        let default = vfl_config::VerilogConfig::default();
        let patterns = |verilog: Verilog| fusesoc(text, verilog).libraries["l"].clone();
        assert_eq!(patterns(Some(&verilog)), ["a.vp", "c.vhd"]);
        assert_eq!(patterns(Some(&default)), ["b.v", "c.vhd"]);
        assert_eq!(patterns(None), ["c.vhd"]);
    }

    #[test]
    fn vivado_xpr() {
        let text = r#"<?xml version="1.0" encoding="UTF-8"?>
<Project Version="7">
  <FileSets>
    <FileSet Name="sources_1" Type="DesignSrcs">
      <File Path="$PSRCDIR/sources_1/new/top.vhd">
        <FileInfo>
          <Attr Name="UsedIn" Val="synthesis"/>
        </FileInfo>
      </File>
      <File Path="$PPRDIR/../rtl/pkg.vhd">
        <FileInfo>
          <Attr Name="Library" Val="common"/>
        </FileInfo>
      </File>
      <File Path="$PPRDIR/../rtl/ip.v"/>
      <File Path="$PPRDIR/../constraints/pins.xdc"/>
      <Config>
        <Option Name="TopModule" Val="top"/>
        <Option Name="IncludeDirs" Val="$PPRDIR/../include;$PSRCDIR/sources_1/inc"/>
        <Option Name="VerilogDefine" Val="SYNTH=1;FAST"/>
      </Config>
    </FileSet>
  </FileSets>
</Project>
"#;
        let imported = vivado_project(
            text,
            Path::new("/p/proj/design.xpr"),
            Some(&Default::default()),
        );
        assert_eq!(
            imported.libraries,
            libs(&[
                ("common", &["../rtl/pkg.vhd"]),
                (
                    "xil_defaultlib",
                    &["design.srcs/sources_1/new/top.vhd", "../rtl/ip.v"]
                ),
            ])
        );
        assert_eq!(
            imported.include_dirs,
            ["../include", "design.srcs/sources_1/inc"]
        );
        assert_eq!(imported.defines, ["SYNTH=1", "FAST"]);
    }

    #[test]
    fn vivado_tcl_script() {
        let text = "# build
set origin_dir [file dirname [info script]]
read_vhdl -library common $origin_dir/rtl/pkg.vhd
read_vhdl -vhdl2008 {rtl/a.vhd rtl/b.vhd}
read_vhdl -library tb \\
    [glob tb/*.vhd]
read_verilog rtl/c.v
read_verilog -library ip -sv [glob ip/*.sv]
set_property include_dirs [list $origin_dir/include ip/inc] [current_fileset]
set_property verilog_define {SYNTH=1 FAST} [get_filesets sources_1]
set_property PACKAGE_PIN A1 [get_ports clk]
synth_design -top top -include_dirs {more/inc} -verilog_define DEPTH=4
";
        let imported = vivado_tcl(text, Path::new("/p/build.tcl"));
        assert_eq!(
            imported.libraries,
            libs(&[
                ("common", &["rtl/pkg.vhd"]),
                ("ip", &["ip/*.sv"]),
                ("tb", &["tb/*.vhd"]),
                ("xil_defaultlib", &["rtl/a.vhd", "rtl/b.vhd", "rtl/c.v"]),
            ])
        );
        assert_eq!(imported.include_dirs, ["include", "ip/inc", "more/inc"]);
        assert_eq!(imported.defines, ["SYNTH=1", "FAST", "DEPTH=4"]);
    }

    #[test]
    fn quartus_settings() {
        let text = r#"set_global_assignment -name FAMILY "Cyclone V"
set_global_assignment -name VHDL_FILE rtl/top.vhd
set_global_assignment -name VHDL_FILE ../common/pkg.vhd -library common
set_global_assignment -name VHDL_FILE "my dir/x.vhd" -library "lib_x" -hdl_version VHDL_2008
set_global_assignment -library ip -name VHDL_FILE [file join $::quartus(qip_path) "pll.vhd"]
set_global_assignment -name VERILOG_FILE rtl/glue.v
set_global_assignment -name SYSTEMVERILOG_FILE rtl/core.sv -library common
set_global_assignment -name SEARCH_PATH rtl/include
set_global_assignment -name SEARCH_PATH "../common/inc"
set_global_assignment -name VERILOG_MACRO "SYNTHESIS=1"
set_global_assignment -name VERILOG_MACRO FAST
"#;
        let imported = quartus(text, Path::new("/p/top.qsf"));
        assert_eq!(
            imported.libraries,
            libs(&[
                ("common", &["../common/pkg.vhd", "rtl/core.sv"]),
                ("ip", &["pll.vhd"]),
                ("lib_x", &["my dir/x.vhd"]),
            ])
        );
        assert_eq!(imported.include_dirs, ["rtl/include", "../common/inc"]);
        assert_eq!(imported.defines, ["SYNTHESIS=1", "FAST"]);
    }

    /// What the shared Tcl reader adds: `;` between commands, comments
    /// after `;#`, commands and lists over several lines, and braced
    /// words taken as they are.
    #[test]
    fn tcl_syntax() {
        let text = "set lib a; set_global_assignment -name VHDL_FILE x.vhd -library $lib ;# x\n\
                    set_global_assignment \\\n  -name VHDL_FILE y.vhd -library b\n\
                    if {0} {\n  set_global_assignment -name VHDL_FILE z.vhd -library c\n}\n\
                    set_global_assignment -name VHDL_FILE {$odd.vhd} -library d\n";
        assert_eq!(
            quartus(text, Path::new("/p/top.qsf")).libraries,
            libs(&[("a", &["x.vhd"]), ("b", &["y.vhd"]), ("d", &["$odd.vhd"])])
        );
        let text = "read_vhdl -library l {\n  a.vhd\n  b.vhd\n}\n";
        assert_eq!(
            vivado_tcl(text, Path::new("/p/build.tcl")).libraries,
            libs(&[("l", &["a.vhd", "b.vhd"])])
        );
    }

    #[test]
    fn tcl_variables() {
        let text = r#"set path [file dirname [info script]]
set rtl "$path/rtl"
set common [file join [file dirname $path] common]
set lib my_lib
set_global_assignment -name VHDL_FILE $path/top.vhd -library $lib
set_global_assignment -name VHDL_FILE ${rtl}/core.vhd -library $lib
set_global_assignment -name VHDL_FILE [file join $rtl sub fifo.vhd] -library $lib
set_global_assignment -name VHDL_FILE $common/pkg.vhd -library common
set_global_assignment -name VHDL_FILE [file normalize $path/../ip/pll.vhd] -library ip
set_global_assignment -name VHDL_FILE $missing_var -library lost
"#;
        assert_eq!(
            quartus(text, Path::new("/p/fpga/sub.qip")).libraries,
            libs(&[
                ("common", &["/p/common/pkg.vhd"]),
                ("ip", &["/p/ip/pll.vhd"]),
                ("my_lib", &["top.vhd", "rtl/core.vhd", "rtl/sub/fifo.vhd"]),
            ])
        );
        let text = "set src [file dirname [info script]]/src
read_vhdl -library work_lib [glob -directory $src *.vhd]
";
        assert_eq!(
            vivado_tcl(text, Path::new("/p/build.tcl")).libraries,
            libs(&[("work_lib", &["src/*.vhd"])])
        );
    }

    #[test]
    fn tool_files_are_recognized() {
        assert!(is_tool_file(Path::new("a/run.py")));
        assert!(is_tool_file(Path::new("a/x.core")));
        assert!(is_tool_file(Path::new("a/x.XPR")));
        assert!(is_tool_file(Path::new("a/Manifest.py")));
        assert!(is_tool_file(Path::new("a/files.f")));
        assert!(is_tool_file(Path::new("a/sim.mpf")));
        assert!(is_tool_file(Path::new("build/uart_0.eda.yml")));
        assert!(is_tool_file(Path::new("edam.json")));
        assert!(!is_tool_file(Path::new("a/setup.py")));
        assert!(!is_tool_file(Path::new("a/x.vhd")));
        assert!(!is_tool_file(Path::new("a/config.json")));
    }

    #[test]
    fn edam_files() {
        let text = r#"{
  "name": "uart_0",
  "files": [
    {"name": "../src/uart_pkg.vhd", "file_type": "vhdlSource-2008", "logical_name": "uart_lib"},
    {"name": "../src/uart.vhd", "file_type": "vhdlSource", "logical_name": "uart_lib"},
    {"name": "../src/glue.vhd", "file_type": "vhdlSource"},
    {"name": "../src/fifo.sv", "file_type": "systemVerilogSource", "logical_name": "uart_lib"},
    {"name": "../src/pins.xdc", "file_type": "xdc", "logical_name": "uart_lib"},
    {"name": "../src/inc/defs.svh", "file_type": "systemVerilogSource", "is_include_file": true},
    {"name": "../src/x/y.vh", "is_include_file": true, "include_path": "../src"}
  ],
  "parameters": {
    "WIDTH": {"datatype": "int", "default": 8, "paramtype": "vlogdefine"},
    "DEPTH": {"datatype": "int", "default": 4, "paramtype": "vlogparam"}
  },
  "vlogdefine": {"SIM": 1, "MODE": "fast"},
  "toplevel": "uart"
}"#;
        let imported = edam(text, Some(&Default::default()));
        assert_eq!(
            imported.libraries,
            libs(&[(
                "uart_lib",
                &["../src/uart_pkg.vhd", "../src/uart.vhd", "../src/fifo.sv"]
            )])
        );
        assert_eq!(imported.include_dirs, ["../src/inc", "../src"]);
        assert_eq!(imported.defines, ["WIDTH=8", "SIM=1", "MODE=fast"]);
        let yaml = "files:\n- {name: a.vhd, file_type: vhdlSource, logical_name: lib}\n";
        assert_eq!(
            edam(yaml, Some(&Default::default())).libraries,
            libs(&[("lib", &["a.vhd"])])
        );
    }

    #[test]
    fn file_lists() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("ip/sub")).unwrap();
        std::fs::write(
            root.join("top.f"),
            "// comment\n\
             # another\n\
             +incdir+include+../shared/inc\n\
             +define+SIM=1+FAST\n\
             -incdir more -Iverilator/inc -define DEPTH=4 -DWIDTH=8\n\
             -INCDIR upper -DEFINE UP=1 -TOP top\n\
             -v cells.v -y lib_dir\n\
             untouched.vhd\n\
             -work common\n\
             // Cargo sets CARGO_PKG_NAME when it runs tests.\n\
             $CARGO_PKG_NAME/pkg.vhd ${CARGO_PKG_NAME}/b.vhd /* x.vhd */\n\
             $UNSET_VFL_VARIABLE/lost.vhd\n\
             -makelib xcelium_lib/ip_lib\n\
             -F ip/ip.f\n\
             -endlib\n\
             -f ip/sub/plain.f\n\
             \"my dir/x.vhd\"\n",
        )
        .unwrap();
        // `-F`: relative to this list; `-f`: to the top list's directory.
        std::fs::write(
            root.join("ip/ip.f"),
            "core.vhd\n-F sub/deep.f\n+incdir+inc\n",
        )
        .unwrap();
        std::fs::write(root.join("ip/sub/deep.f"), "deep.vhd\n-F ../ip.f\n").unwrap();
        std::fs::write(
            root.join("ip/sub/plain.f"),
            "-work plain\nrtl/p.vhd rtl/m.v\n",
        )
        .unwrap();
        let imported = filelist(&root.join("top.f"));
        assert_eq!(
            imported.libraries,
            libs(&[
                ("common", &["vfl-project/pkg.vhd", "vfl-project/b.vhd"]),
                ("ip_lib", &["ip/core.vhd", "ip/sub/deep.vhd"]),
                ("plain", &["rtl/p.vhd", "rtl/m.v", "my dir/x.vhd"]),
            ])
        );
        // Those of a list named by `-F` are relative to it.
        assert_eq!(
            imported.include_dirs,
            [
                "include",
                "../shared/inc",
                "more",
                "verilator/inc",
                "upper",
                "ip/inc"
            ]
        );
        assert_eq!(
            imported.defines,
            ["SIM=1", "FAST", "DEPTH=4", "WIDTH=8", "UP=1"]
        );
        // Every file it lists, in a library or not.
        assert_eq!(imported.sources[0], "untouched.vhd");
        assert_eq!(imported.sources.len(), 8);
        // They are kept for the include directories and macros alone.
        std::fs::write(root.join("plain.f"), "-work l\na.vhd\n").unwrap();
        let imported = import(&root.join("plain.f"), None).unwrap();
        assert!(imported.sources.is_empty());
    }

    #[test]
    fn hdlmake_manifest() {
        let text = r#"
# hdlmake manifest
library = "wb_lib"
files = [
    "wb_pkg.vhd",
    "rtl/",  # a directory
    "wb_crossbar.v",
]
if action == "simulation":
    files += ["sim/wb_tb.vhd"]
modules = {"local": ["../common"]}
"#;
        assert_eq!(
            hdlmake(text, Path::new("/p/Manifest.py"), Some(&Default::default())).libraries,
            libs(&[(
                "wb_lib",
                &[
                    "wb_pkg.vhd",
                    "rtl/*.vhd",
                    "rtl/*.vhdl",
                    "wb_crossbar.v",
                    "sim/wb_tb.vhd"
                ]
            )])
        );
        // Without a library: left to inference.
        assert!(
            hdlmake(
                "files = ['a.vhd']\n",
                Path::new("Manifest.py"),
                Some(&Default::default())
            )
            .is_empty()
        );
        // A directory stands for the Verilog files it has, and
        // `include_dirs` are kept.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("rtl")).unwrap();
        std::fs::write(dir.path().join("rtl/a.sv"), "").unwrap();
        let text = "library = 'l'\nfiles = ['rtl']\ninclude_dirs = ['inc', '../common/inc']\n";
        let imported = hdlmake(
            text,
            &dir.path().join("Manifest.py"),
            Some(&Default::default()),
        );
        assert_eq!(
            imported.libraries,
            libs(&[("l", &["rtl/*.vhd", "rtl/*.vhdl", "rtl/*.sv"])])
        );
        assert_eq!(imported.include_dirs, ["inc", "../common/inc"]);
    }

    #[test]
    fn questa_mpf() {
        let text = r#"[Library]
others = $MODEL_TECH/../modelsim.ini
my_lib = my_lib

[Project]
Project_Version = 6
Project_Files_Count = 3
Project_File_0 = ../rtl/pkg.vhd
Project_File_P_0 = vhdl_novitalcheck 0 file_type vhdl group_id 0 cover_nofec 0 compile_to my_lib compile_order 0 vhdl_2008 1
Project_File_1 = C:/work/rtl/top.vhd
Project_File_P_1 = file_type vhdl group_id 0 compile_to work compile_order 1
Project_File_2 = ../rtl/core.sv
Project_File_P_2 = file_type systemverilog vlog_options {+incdir+../include +define+SIM=1+FAST} compile_to my_lib compile_order 2
"#;
        let imported = questa_project(text, Some(&Default::default()));
        assert_eq!(
            imported.libraries,
            libs(&[
                ("my_lib", &["../rtl/pkg.vhd", "../rtl/core.sv"]),
                ("work", &["C:/work/rtl/top.vhd"]),
            ])
        );
        assert_eq!(imported.include_dirs, ["../include"]);
        assert_eq!(imported.defines, ["SIM=1", "FAST"]);
    }
}
