//! The user's own settings over `vfl.toml`: any `vfl.toml` key, kept in
//! `plugins\Config\vfl_npp.toml`, which **My settings (over vfl.toml)** opens
//! and **My format settings (over vfl.toml)...** edits key by key, with
//! `[verilog]` `mode` for **My Verilog mode (over vfl.toml)...**.

use std::path::Path;

use vfl_config::Config;

/// The name of the file, in Notepad++'s plugin config folder.
pub const FILE_NAME: &str = "vfl_npp.toml";

/// What the file holds when the user first opens it.
pub const TEMPLATE: &str = "\
# Your own vfl settings, over each project's vfl.toml: the keys here win,
# vfl.toml gives the others. Any vfl.toml key works, for example:
#
# # A vfl.toml of yours outside the projects, under the keys below
# # (relative to this folder, or absolute):
# extends = \"C:/Users/me/vfl.toml\"
#
# [lint]
# preset = \"strict\"
#
# [lint.rules]
# \"style/line-length\" = { level = \"warning\", max = 100 }
#
# [format]
# keyword_case = \"upper\"
# align.assignment = false
# blank_lines.before_begin = { min = 0, max = 1 }
#
# [verilog]
# mode = \"full\"
# include_dirs = [\"include\"]
# defines = [\"SYNTHESIS\"]
#
# Only Notepad++ uses them: the command line, CI and git hooks keep checking
# vfl.toml. Reference: https://github.com/thewenneur/vhdl-fmt-lint/blob/main/docs/configuration.md
";

/// One `[format]` key the window lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatKey {
    /// The key under `[format]`, dotted: `align.port_colon`.
    pub path: String,
    /// The values to pick from, as TOML: `"upper"`, `true`. Empty for
    /// numbers, which are typed.
    pub choices: Vec<String>,
    pub description: String,
}

/// Every `[format]` key, from the schema of `vfl.toml`, so the window
/// never misses one. Not `style`, which **My format style** picks, nor
/// `on_type`, which **Format on type** switches.
pub fn format_keys() -> Vec<FormatKey> {
    let mut keys = Vec::new();
    walk(&schema()["properties"]["format"], "", &mut keys);
    keys.retain(|k| k.path != "style" && k.path != "on_type");
    keys
}

/// The schema of `vfl.toml`.
fn schema() -> serde_json::Value {
    serde_json::from_str(include_str!("../../vscode/schemas/vfl.schema.json"))
        .expect("the schema is JSON")
}

/// The values of `[verilog]` `mode`, as TOML (`"full"`), from the schema.
pub fn verilog_modes() -> Vec<String> {
    let mut keys = Vec::new();
    walk(&schema()["properties"]["verilog"], "", &mut keys);
    let mode = keys.into_iter().find(|k| k.path == "mode");
    mode.map(|k| k.choices).unwrap_or_default()
}

/// `[verilog]` `mode` in `table`, as TOML text.
pub fn verilog_mode(table: &toml::Table) -> Option<String> {
    Some(table.get("verilog")?.as_table()?.get("mode")?.to_string())
}

/// `table` with `[verilog]` `mode` set to the window's value (TOML text,
/// `None` for not set), once checked.
pub fn with_verilog_mode(
    mut table: toml::Table,
    value: Option<&str>,
) -> Result<toml::Table, String> {
    let value = match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(text) => Some(parse_value(text)?),
        None => None,
    };
    set_in(&mut table, &["verilog", "mode"], value);
    check(&table).map_err(|e| format!("verilog mode: {e}"))?;
    Ok(table)
}

fn walk(node: &serde_json::Value, prefix: &str, keys: &mut Vec<FormatKey>) {
    let Some(props) = node["properties"].as_object() else {
        return;
    };
    for (name, value) in props {
        let path = format!("{prefix}{name}");
        if value["type"] == "object" && value["properties"].is_object() {
            walk(value, &format!("{path}."), keys);
            continue;
        }
        let choices = match (&value["enum"], &value["type"]) {
            (serde_json::Value::Array(values), _) => values.iter().map(|v| v.to_string()).collect(),
            (_, t) if t == "boolean" => vec!["true".into(), "false".into()],
            _ => Vec::new(),
        };
        let mut description = value["description"].as_str().unwrap_or("").to_owned();
        if let Some(default) = value.get("default") {
            description.push_str(&format!(" vfl's default: {default}."));
        }
        keys.push(FormatKey {
            path,
            choices,
            description: description.replace('`', ""),
        });
    }
}

/// The value of `[format]`'s `path` in `table`, as TOML text.
pub fn get(table: &toml::Table, path: &str) -> Option<String> {
    let mut node = table.get("format")?;
    for part in path.split('.') {
        node = node.as_table()?.get(part)?;
    }
    Some(node.to_string())
}

/// Sets `[format]`'s `path` to a TOML value (`"upper"`, `2`,
/// `{ min = 0, max = 1 }`), or removes it for `None` or blank text.
/// Empty tables left behind go too.
pub fn set(table: &mut toml::Table, path: &str, value: Option<&str>) -> Result<(), String> {
    let value = match value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(text) => Some(parse_value(text)?),
        None => None,
    };
    let parts: Vec<&str> = std::iter::once("format").chain(path.split('.')).collect();
    set_in(table, &parts, value);
    Ok(())
}

/// A TOML value; a bare word is taken as a string, so `upper` works too.
fn parse_value(text: &str) -> Result<toml::Value, String> {
    let parse = |t: &str| {
        toml::from_str::<toml::Table>(&format!("v = {t}"))
            .ok()
            .and_then(|mut t| t.remove("v"))
    };
    parse(text)
        .or_else(|| {
            text.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                .then(|| toml::Value::String(text.to_owned()))
        })
        .ok_or_else(|| format!("`{text}` is not a value"))
}

fn set_in(table: &mut toml::Table, parts: &[&str], value: Option<toml::Value>) {
    let (first, rest) = (parts[0], &parts[1..]);
    if rest.is_empty() {
        match value {
            Some(v) => table.insert(first.into(), v),
            None => table.remove(first),
        };
        return;
    }
    if value.is_none() && !table.contains_key(first) {
        return;
    }
    let inner = table
        .entry(first)
        .or_insert_with(|| toml::Table::new().into());
    if !inner.is_table() {
        *inner = toml::Table::new().into();
    }
    let inner = inner.as_table_mut().expect("a table");
    set_in(inner, rest, value);
    if inner.is_empty() {
        table.remove(first);
    }
}

/// `mine` with the window's values (TOML text, `None` for not set) for
/// `keys`, once checked.
pub fn apply(
    mine: &toml::Table,
    keys: &[FormatKey],
    values: &[Option<String>],
) -> Result<toml::Table, String> {
    let mut table = mine.clone();
    for (key, value) in keys.iter().zip(values) {
        set(&mut table, &key.path, value.as_deref()).map_err(|e| format!("{}: {e}", key.path))?;
    }
    check(&table)?;
    Ok(table)
}

/// Reads the file's text: the table, once checked against the schema.
pub fn parse(text: &str) -> Result<toml::Table, String> {
    parse_in(Path::new(""), text)
}

/// Like [`parse`], for the file in the folder `dir`: a relative `extends`
/// is made absolute from it.
pub fn parse_in(dir: &Path, text: &str) -> Result<toml::Table, String> {
    let mut table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    if let Some(toml::Value::String(path)) = table.get_mut("extends")
        && !path.starts_with('~')
    {
        *path = dir.join(&*path).to_string_lossy().into_owned();
    }
    check(&table)?;
    Ok(table)
}

/// Whether `table` is a valid set of `vfl.toml` keys, the keys of the file
/// its `extends` names included.
pub fn check(table: &toml::Table) -> Result<(), String> {
    vfl_config::resolve_editor(table)
        .map_err(|e| e.to_string())
        .and_then(|keys| Config::try_from(keys).map_err(|e| e.to_string()))
        .map(drop)
        .map_err(|e| e.trim().to_owned())
}

/// The file's text for `table`.
pub fn text(table: &toml::Table) -> String {
    if table.is_empty() {
        return TEMPLATE.to_owned();
    }
    format!(
        "# Your own vfl settings, over each project's vfl.toml. Any vfl.toml key works.\n\n{}",
        toml::to_string(table).unwrap_or_default()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_format_key_but_on_type() {
        let keys = format_keys();
        let paths: Vec<&str> = keys.iter().map(|k| k.path.as_str()).collect();
        for path in [
            "max_width",
            "continuation_indent",
            "align.port_colon",
            "align.scope",
            "declaration_case.signal",
            "blank_lines.before_begin",
        ] {
            assert!(paths.contains(&path), "{path}");
        }
        assert!(!paths.contains(&"on_type") && !paths.contains(&"style"));
        let case = keys.iter().find(|k| k.path == "keyword_case").unwrap();
        assert_eq!(case.choices, ["\"lower\"", "\"upper\"", "\"preserve\""]);
        let tabs = keys.iter().find(|k| k.path == "use_tabs").unwrap();
        assert_eq!(tabs.choices, ["true", "false"]);
        assert!(
            keys.iter()
                .find(|k| k.path == "indent")
                .unwrap()
                .choices
                .is_empty()
        );
        // Every choice is a value the config accepts.
        for key in &keys {
            for choice in &key.choices {
                let mut table = toml::Table::new();
                set(&mut table, &key.path, Some(choice)).unwrap();
                check(&table).unwrap_or_else(|e| panic!("{} = {choice}: {e}", key.path));
            }
        }
    }

    #[test]
    fn sets_gets_and_removes_nested_keys() {
        let mut table = parse("[lint]\npreset = \"strict\"\n").unwrap();
        set(&mut table, "align.port_colon", Some("false")).unwrap();
        set(
            &mut table,
            "blank_lines.before_begin",
            Some("{ min = 0, max = 1 }"),
        )
        .unwrap();
        set(&mut table, "keyword_case", Some("upper")).unwrap();
        check(&table).unwrap();
        assert_eq!(get(&table, "align.port_colon").as_deref(), Some("false"));
        assert_eq!(get(&table, "keyword_case").as_deref(), Some("\"upper\""));
        assert_eq!(get(&table, "indent"), None);
        let config = Config::try_from(table.clone()).unwrap();
        assert!(!config.format.align.port_colon);
        assert_eq!(parse(&text(&table)).unwrap(), table);

        set(&mut table, "align.port_colon", None).unwrap();
        set(&mut table, "blank_lines.before_begin", Some("  ")).unwrap();
        set(&mut table, "keyword_case", None).unwrap();
        assert_eq!(table, parse("[lint]\npreset = \"strict\"\n").unwrap());
        assert!(set(&mut table, "indent", Some("{ broken")).is_err());
    }

    #[test]
    fn applies_the_window_values() {
        let keys = format_keys();
        let mine = parse("[format]\nindent = 3\nuse_tabs = true\n").unwrap();
        let mut values: Vec<Option<String>> = keys.iter().map(|k| get(&mine, &k.path)).collect();
        let at = |p: &str| keys.iter().position(|k| k.path == p).unwrap();
        assert_eq!(values[at("indent")].as_deref(), Some("3"));
        values[at("use_tabs")] = None;
        values[at("align.scope")] = Some("\"contiguous\"".into());
        let table = apply(&mine, &keys, &values).unwrap();
        assert_eq!(
            table,
            parse("[format]\nindent = 3\nalign.scope = \"contiguous\"\n").unwrap()
        );
        values[at("align.scope")] = Some("\"sideways\"".into());
        assert!(apply(&mine, &keys, &values).is_err());
        values[at("align.scope")] = Some("{".into());
        assert!(
            apply(&mine, &keys, &values)
                .unwrap_err()
                .starts_with("align.scope")
        );
    }

    #[test]
    fn sets_and_removes_the_verilog_mode() {
        assert_eq!(verilog_modes(), ["\"off\"", "\"names\"", "\"full\""]);
        let mine = parse("[verilog]\ndefines = [\"SYNTHESIS\"]\n").unwrap();
        assert_eq!(verilog_mode(&mine), None);
        // Every choice is a value the config accepts, typed bare too.
        for choice in verilog_modes() {
            let table = with_verilog_mode(mine.clone(), Some(&choice)).unwrap();
            assert_eq!(verilog_mode(&table), Some(choice));
        }
        let full = with_verilog_mode(mine.clone(), Some("full")).unwrap();
        let config = Config::try_from(full.clone()).unwrap();
        assert_eq!(config.verilog.mode, vfl_config::VerilogMode::Full);
        assert_eq!(config.verilog.defines, ["SYNTHESIS"]);
        // Not set: the other keys stay, and an empty section goes.
        assert_eq!(with_verilog_mode(full.clone(), None).unwrap(), mine);
        let only = with_verilog_mode(toml::Table::new(), Some("\"off\"")).unwrap();
        assert!(with_verilog_mode(only, Some(" ")).unwrap().is_empty());
        let err = with_verilog_mode(full, Some("\"some\"")).unwrap_err();
        assert!(err.starts_with("verilog mode: "), "{err}");
    }

    #[test]
    fn rejects_invalid_values_and_keeps_the_template_valid() {
        assert!(parse("[format]\nkeyword_case = \"sideways\"\n").is_err());
        assert!(parse("[format]\nno_such_key = 1\n").is_err());
        assert!(parse(TEMPLATE).unwrap().is_empty());
        // A file of the user's to extend, relative to the folder.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mine.toml"), "[format]\nindent = 3\n").unwrap();
        let table = parse_in(dir.path(), "extends = \"mine.toml\"\n").unwrap();
        let file = vfl_config::editor_file(&table).unwrap();
        assert_eq!(file, dir.path().join("mine.toml"));
        assert_eq!(vfl_config::editor_only(&table).format.indent, 3);
        assert!(parse_in(dir.path(), "extends = \"missing.toml\"\n").is_err());
        assert_eq!(text(&toml::Table::new()), TEMPLATE);
    }
}
