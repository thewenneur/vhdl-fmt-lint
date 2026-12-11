//! Finding config files and merging them into one effective config.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{CONFIG_FILE_NAMES, Config, ConfigError};

/// Keys that control loading and are removed before the schema is applied.
const EXTENDS_KEY: &str = "extends";
const ROOT_KEY: &str = "root";

/// The config file directly in `dir`, if any.
pub fn find_config(dir: &Path) -> Option<PathBuf> {
    CONFIG_FILE_NAMES
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Every config file that applies to `dir`, outermost first.
///
/// Walks up from `dir` and stops after a file that sets `root = true`.
pub fn config_chain(dir: &Path) -> Result<Vec<PathBuf>, ConfigError> {
    let mut chain = Vec::new();
    for ancestor in dir.ancestors() {
        if let Some(path) = find_config(ancestor) {
            let is_root = read_table(&path)?
                .get(ROOT_KEY)
                .and_then(toml::Value::as_bool)
                .unwrap_or(false);
            chain.push(path);
            if is_root {
                break;
            }
        }
    }
    chain.reverse();
    Ok(chain)
}

/// The effective config for files in `dir`.
pub fn load_for_dir(dir: &Path) -> Result<Config, ConfigError> {
    load_layered(&config_chain(dir)?)
}

/// The effective config for files in `dir`, with the editor's settings
/// `editor` (`vfl.toml` keys, empty for none) over the config files: each
/// key the editor sets wins, the others come from the files.
pub fn load_for_dir_with(dir: &Path, editor: &toml::Table) -> Result<Config, ConfigError> {
    load_layered_with(&config_chain(dir)?, editor)
}

/// A problem with one config file, and where in its text it is when that
/// is known: for an editor to show it on the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileError {
    pub path: PathBuf,
    pub message: String,
    /// The byte range of the problem in the file's text.
    pub span: Option<std::ops::Range<usize>>,
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "invalid config {}: {}",
            self.path.display(),
            self.message
        )
    }
}

impl FileError {
    /// The error of loading a config, on the file it names, else on `path`.
    fn new(error: ConfigError, path: &Path) -> FileError {
        let (path, message, span) = match error {
            ConfigError::Parse { path, source } => {
                (path, source.message().trim().to_owned(), source.span())
            }
            ConfigError::Invalid(source) => {
                (path.to_owned(), source.message().trim().to_owned(), None)
            }
            ConfigError::Io { path, source } => (path, format!("cannot read: {source}"), None),
            ConfigError::ExtendsCycle { path } => (path, "extends itself".to_owned(), None),
        };
        FileError {
            path,
            message,
            span,
        }
    }
}

/// Checks one config file on its own: its syntax, and that it sets only
/// known keys, to valid values. Returns whether it sets `root = true`.
pub fn check_file(path: &Path) -> Result<bool, FileError> {
    let error = |message: String, span| FileError {
        path: path.to_owned(),
        message,
        span,
    };
    let text = fs::read_to_string(path).map_err(|e| error(format!("cannot read: {e}"), None))?;
    let file: crate::ConfigFile =
        toml::from_str(&text).map_err(|e| error(e.message().trim().to_owned(), e.span()))?;
    Ok(file.root)
}

/// Like [`load_for_dir_with`], but an invalid config file is left out rather
/// than failing: the config is that of the valid files that apply to `dir`,
/// under `editor`, and the errors say what was left out, nearest file
/// first. For an editor, which must go on with the closest config it can
/// get.
pub fn load_for_dir_checked(dir: &Path, editor: &toml::Table) -> (Config, Vec<FileError>) {
    let mut errors = Vec::new();
    let mut chain = Vec::new();
    for ancestor in dir.ancestors() {
        let Some(path) = find_config(ancestor) else {
            continue;
        };
        match check_file(&path) {
            Ok(root) => {
                chain.push(path);
                if root {
                    break;
                }
            }
            Err(error) => errors.push(error),
        }
    }
    chain.reverse();
    // A broken file of the editor's is left out like a broken config file.
    let editor = resolve_editor(editor).unwrap_or_else(|error| {
        errors.push(FileError::new(
            error,
            &editor_file(editor).unwrap_or_default(),
        ));
        toml::Table::new()
    });
    // Each file is valid on its own; what can still fail is a file one
    // of them extends.
    match load_layered_with(&chain, &editor) {
        Ok(config) => (config, errors),
        Err(error) => {
            if let Some(nearest) = chain.last() {
                errors.push(FileError::new(error, nearest));
            }
            (editor_only(&editor), errors)
        }
    }
}

/// The config of the editor's settings alone, over the defaults.
pub fn editor_only(editor: &toml::Table) -> Config {
    resolve_editor(editor)
        .ok()
        .and_then(|table| Config::try_from(table).ok())
        .unwrap_or_default()
}

/// The config file the editor's settings point to with `extends`: an
/// absolute path, or one under the home directory (`~/`).
pub fn editor_file(editor: &toml::Table) -> Option<PathBuf> {
    let path = editor.get(EXTENDS_KEY)?.as_str()?;
    Some(match path.strip_prefix("~/").or(path.strip_prefix("~\\")) {
        Some(rest) => {
            PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?)
                .join(rest)
        }
        None => PathBuf::from(path),
    })
}

/// The editor's settings as plain `vfl.toml` keys: the keys of the file
/// their `extends` names (and of the files it extends), with the keys set
/// in the settings themselves over them. Read again at each call, so an
/// edit of the file applies at the next reload.
pub fn resolve_editor(editor: &toml::Table) -> Result<toml::Table, ConfigError> {
    if !editor.contains_key(EXTENDS_KEY) {
        return Ok(editor.clone());
    }
    let Some(path) = editor_file(editor) else {
        return Err(ConfigError::Invalid(Box::new(serde::de::Error::custom(
            "`extends` in the editor's settings must be a path string",
        ))));
    };
    let mut base = resolve_extends(&path, &mut Vec::new())?;
    base.remove(ROOT_KEY);
    let mut keys = editor.clone();
    keys.remove(EXTENDS_KEY);
    crate::merge_tables(&mut base, keys);
    Ok(base)
}

/// Merges `files` in order (later files override earlier ones) and applies
/// the schema to the result.
pub fn load_layered(files: &[PathBuf]) -> Result<Config, ConfigError> {
    load_layered_with(files, &toml::Table::new())
}

/// Like [`load_layered`], with the editor's settings `editor` merged last.
pub fn load_layered_with(files: &[PathBuf], editor: &toml::Table) -> Result<Config, ConfigError> {
    let mut merged = toml::Table::new();
    for path in files {
        let table = resolve_extends(path, &mut Vec::new())?;
        crate::merge_tables(&mut merged, table);
    }
    crate::merge_tables(&mut merged, resolve_editor(editor)?);
    merged.remove(ROOT_KEY);
    Config::try_from(merged).map_err(|e| ConfigError::Invalid(Box::new(e)))
}

/// Reads `path` with its `extends` base merged underneath it.
fn resolve_extends(path: &Path, stack: &mut Vec<PathBuf>) -> Result<toml::Table, ConfigError> {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    if stack.contains(&canonical) {
        return Err(ConfigError::ExtendsCycle { path: canonical });
    }
    stack.push(canonical);

    let mut table = read_table(path)?;
    let result = match table.remove(EXTENDS_KEY) {
        Some(toml::Value::String(base)) => {
            let base_path = path.parent().unwrap_or(Path::new(".")).join(base);
            let mut base = resolve_extends(&base_path, stack)?;
            base.remove(ROOT_KEY);
            crate::merge_tables(&mut base, table);
            base
        }
        Some(_) => {
            return Err(ConfigError::Invalid(Box::new(serde::de::Error::custom(
                format!("`extends` in {} must be a path string", path.display()),
            ))));
        }
        None => table,
    };

    stack.pop();
    Ok(result)
}

fn read_table(path: &Path) -> Result<toml::Table, ConfigError> {
    let text = fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.to_owned(),
        source,
    })?;
    text.parse().map_err(|e| ConfigError::Parse {
        path: path.to_owned(),
        source: Box::new(e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Case, Level};

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn nested_config_overrides_only_the_keys_it_sets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("vfl.toml"),
            "root = true\n[format]\nindent = 4\nkeyword_case = \"upper\"\n",
        );
        write(&root.join("sub/vfl.toml"), "[format]\nindent = 3\n");

        let config = load_for_dir(&root.join("sub")).unwrap();
        assert_eq!(config.format.indent, 3);
        assert_eq!(config.format.keyword_case, Case::Upper);

        let config = load_for_dir(root).unwrap();
        assert_eq!(config.format.indent, 4);
    }

    #[test]
    fn root_key_stops_the_upward_walk() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path();
        write(&outer.join("vfl.toml"), "[format]\nindent = 8\n");
        write(&outer.join("proj/.vfl.toml"), "root = true\n");

        let chain = config_chain(&outer.join("proj")).unwrap();
        assert_eq!(chain, vec![outer.join("proj/.vfl.toml")]);
        assert_eq!(load_for_dir(&outer.join("proj")).unwrap().format.indent, 4);
    }

    #[test]
    fn extends_is_merged_underneath() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("shared/team.toml"),
            "[lint.rules]\n\"a/b\" = \"error\"\n\"c/d\" = \"warn\"\n",
        );
        write(
            &root.join("vfl.toml"),
            "root = true\nextends = \"shared/team.toml\"\n[lint.rules]\n\"c/d\" = \"off\"\n",
        );

        let config = load_for_dir(root).unwrap();
        assert_eq!(config.lint.rules["a/b"].level(), Some(Level::Error));
        assert_eq!(config.lint.rules["c/d"].level(), Some(Level::Off));
    }

    #[test]
    fn extends_cycle_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("a.toml"), "extends = \"vfl.toml\"\n");
        write(
            &root.join("vfl.toml"),
            "root = true\nextends = \"a.toml\"\n",
        );

        assert!(matches!(
            load_for_dir(root),
            Err(ConfigError::ExtendsCycle { .. })
        ));
    }

    #[test]
    fn editor_settings_override_only_the_keys_they_set() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("proj/.git/HEAD"), "");
        let editor: toml::Table = "[lint]\npreset = \"strict\"\n".parse().unwrap();
        if config_chain(root).unwrap().is_empty() {
            let config = load_for_dir_with(&root.join("proj"), &editor).unwrap();
            assert_eq!(config, editor_only(&editor));
            assert_eq!(config.lint.preset, crate::Preset::Strict);
            let none = load_for_dir_with(&root.join("proj"), &toml::Table::new()).unwrap();
            assert_eq!(none, Config::default());
        }
        write(
            &root.join("proj/vfl.toml"),
            "[lint]\npreset = \"none\"\n[format]\nindent = 2\n",
        );
        let config = load_for_dir_with(&root.join("proj"), &editor).unwrap();
        assert_eq!(config.format.indent, 2);
        assert_eq!(config.lint.preset, crate::Preset::Strict);
        let (checked, errors) = load_for_dir_checked(&root.join("proj"), &editor);
        assert_eq!((checked, errors), (config, Vec::new()));
        // A style from the editor keeps the keys the file sets.
        let editor: toml::Table = "[format]\nstyle = \"compact\"\n".parse().unwrap();
        let config = load_for_dir_with(&root.join("proj"), &editor).unwrap();
        assert_eq!(config.format.style, crate::Style::Compact);
        assert_eq!(config.format.indent, 2);
        assert_eq!(config.lint.preset, crate::Preset::None);
    }

    #[test]
    fn editor_settings_can_point_to_a_file_outside_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("proj/vfl.toml"),
            "root = true\n[format]\nindent = 2\nkeyword_case = \"upper\"\n",
        );
        write(&root.join("base.toml"), "[format]\nmax_width = 90\n");
        let mine = root.join("mine/vfl.toml");
        write(
            &mine,
            "root = true\nextends = \"../base.toml\"\n[format]\nindent = 3\n[lint]\npreset = \"strict\"\n",
        );
        let editor: toml::Table = format!(
            "extends = {:?}\n[lint]\npreset = \"none\"\n",
            mine.display().to_string()
        )
        .parse()
        .unwrap();
        assert_eq!(editor_file(&editor), Some(mine.clone()));
        let config = load_for_dir_with(&root.join("proj"), &editor).unwrap();
        // The file's keys win over the project's, the settings' over the file's.
        assert_eq!(config.format.indent, 3);
        assert_eq!(config.format.max_width, 90);
        assert_eq!(config.format.keyword_case, Case::Upper);
        assert_eq!(config.lint.preset, crate::Preset::None);
        assert_eq!(editor_only(&editor).format.indent, 3);
        // Read again each time: an edit applies at the next load.
        write(&mine, "[format]\nindent = 5\n");
        assert_eq!(
            load_for_dir_with(&root.join("proj"), &editor)
                .unwrap()
                .format
                .indent,
            5
        );
        // A broken file is reported on itself and left out.
        write(&mine, "[format\n");
        let (config, errors) = load_for_dir_checked(&root.join("proj"), &editor);
        assert_eq!(config.format.indent, 2);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, mine);
    }

    #[test]
    fn no_config_anywhere_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        // The temp dir's ancestors could hold a stray vfl.toml, so only check
        // the chain is empty when it really is.
        if config_chain(dir.path()).unwrap().is_empty() {
            assert_eq!(load_for_dir(dir.path()).unwrap(), Config::default());
        }
    }
}
