//! File headers from `[header]`: rendering the template with the file's
//! git history, and merging it into the header a file already has.
//!
//! Git runs only here, when a header is asked for (`vfl header`, the
//! editor action), never while typing.

use std::path::Path;
use std::process::Command;

use vfl_config::{HeaderConfig, HistoryOrder};

/// What fills the fields of a header.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderData {
    /// The file name.
    pub file: String,
    /// The path relative to the project root, with `/`.
    pub path: String,
    /// The author of the file's first commit, or the git user.
    pub author: String,
    /// Their email.
    pub email: String,
    /// The author of the last commit, or the git user when the file has
    /// changes since.
    pub editor: String,
    /// Their email.
    pub editor_email: String,
    /// The date of the first commit, or today.
    pub created: String,
    /// The date of the last commit, or today when the file has changes.
    pub modified: String,
    /// Today.
    pub date: String,
    /// This year.
    pub year: String,
    /// The history lines, rendered and in order.
    pub history: Vec<String>,
    /// Whether git knows commits of the file: when it does not, `{author}`,
    /// `{email}` and `{created}` keep the value the header has.
    pub tracked: bool,
}

/// Checks the template and the history format.
pub fn check(config: &HeaderConfig) -> Result<(), String> {
    if config.template.trim().is_empty() {
        return Err("no file header: set `[header] template`".into());
    }
    for line in config.template.lines() {
        if line.contains("{history}") && line.trim() != "{history}" {
            return Err("`{history}` must be alone on its line of `[header] template`".into());
        }
        if line.trim() != "{history}" && !line.trim_start().starts_with("--") {
            return Err(format!(
                "every line of `[header] template` must be a `--` comment: `{line}`"
            ));
        }
    }
    if !config.history.trim_start().starts_with("--") {
        return Err("`[header] history` must be a `--` comment".into());
    }
    Ok(())
}

/// Collects the fields of the header of `file` from git. `root` is the
/// project root; `dirty` tells that the text being edited differs from
/// the file on disk. Without git, or out of a repository, the fields
/// that need it are today and empty.
pub fn collect(config: &HeaderConfig, root: &Path, file: &Path, dirty: bool) -> HeaderData {
    let dir = file.parent().unwrap_or(Path::new("."));
    let mut data = HeaderData {
        file: file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: file
            .strip_prefix(root)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/"),
        ..HeaderData::default()
    };
    // `Name <email> 1733912345 +0100`: the git user and now, in local time.
    let ident = git(dir, &["var", "GIT_COMMITTER_IDENT"]).unwrap_or_default();
    let (now, offset) = parse_ident_time(&ident).unwrap_or_else(|| {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        (secs, 0)
    });
    data.date = format_date(&config.date_format, now + offset);
    data.year = format_date("%Y", now + offset);
    if let Some((name, rest)) = ident.split_once(" <") {
        data.author = name.to_owned();
        data.email = rest.split_once('>').map_or("", |(e, _)| e).to_owned();
    }
    data.created = data.date.clone();
    data.modified = data.date.clone();
    data.editor = data.author.clone();
    data.editor_email = data.email.clone();
    let name = data.file.clone();
    let log = git(
        dir,
        &[
            "log",
            "--follow",
            &format!("--date=format:{}", config.date_format),
            "--format=%ad%x1f%aN%x1f%aE%x1f%s%x1f%h",
            "--",
            &name,
        ],
    )
    .unwrap_or_default();
    // Newest first.
    let commits: Vec<[&str; 5]> = log
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\x1f').collect();
            f.try_into().ok()
        })
        .collect();
    if let (Some(first), Some(last)) = (commits.last(), commits.first()) {
        data.tracked = true;
        data.created = first[0].to_owned();
        data.author = first[1].to_owned();
        data.email = first[2].to_owned();
        let changed = dirty || git(dir, &["diff", "--quiet", "HEAD", "--", &name]).is_none();
        if !changed {
            data.modified = last[0].to_owned();
            data.editor = last[1].to_owned();
            data.editor_email = last[2].to_owned();
        }
    }
    let limit = match config.history_limit {
        0 => commits.len(),
        n => n as usize,
    };
    let mut history: Vec<String> = commits
        .iter()
        .take(limit)
        .map(|[date, author, email, subject, hash]| {
            fill(&config.history, |field| match field {
                "date" => Some(date),
                "author" => Some(author),
                "email" => Some(email),
                "subject" => Some(subject),
                "hash" => Some(hash),
                _ => None,
            })
        })
        .collect();
    if config.history_order == HistoryOrder::Oldest {
        history.reverse();
    }
    data.history = history;
    data
}

/// `text` with its header inserted or brought up to date, or `None` when
/// it is already. Lines of the header the template does not know (text
/// written under a field, `vfl-ignore-file` comments) are kept; the
/// history and the lines with fields are rewritten. `verilog` writes `//`
/// comments instead of `--`.
pub fn apply(
    text: &str,
    config: &HeaderConfig,
    data: &HeaderData,
    verilog: bool,
) -> Option<String> {
    let (start, end, new) = header_edit(text, config, data, verilog);
    (text[start..end] != new).then(|| format!("{}{new}{}", &text[..start], &text[end..]))
}

/// The byte range of `text` to replace, and the new header text.
pub fn header_edit(
    text: &str,
    config: &HeaderConfig,
    data: &HeaderData,
    verilog: bool,
) -> (usize, usize, String) {
    let prefix = if verilog { "//" } else { "--" };
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let template = render(config, data, prefix);
    // The header: the comment lines from the first line that is not blank.
    let mut start = 0;
    let mut end = 0;
    let mut lines: Vec<&str> = Vec::new();
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        if lines.is_empty() && line.trim().is_empty() && start == offset {
            start = offset + raw.len();
        } else if line.trim_start().starts_with(prefix) {
            lines.push(line);
            end = offset + raw.len();
        } else {
            break;
        }
        offset += raw.len();
    }
    end = end.max(start);
    // The header is ours when a named line of the template is there, or a
    // line exactly as the template writes it (for templates without names).
    let known = template.iter().any(|t| {
        lines.iter().any(|l| {
            (t.keyed() && t.matches(l)) || t.lines.iter().any(|r| collapse(r) == collapse(l))
        })
    });
    let mut out: Vec<String> = Vec::new();
    if !known {
        // A new header, above the comments there, which are kept.
        out.extend(template.iter().flat_map(|t| t.lines.iter().cloned()));
        let mut new: String = out.iter().map(|l| format!("{l}{eol}")).collect();
        if start < text.len() {
            new.push_str(eol);
        }
        return (start, start, new);
    }
    let mut pos = 0;
    for (i, t) in template.iter().enumerate() {
        let later = &template[i + 1..];
        // Where the next line the template knows is.
        let limit = (pos..lines.len())
            .find(|&j| later.iter().any(|l| l.keyed() && l.matches(lines[j])))
            .unwrap_or(lines.len());
        match t.kind {
            Kind::History => {
                let end = (pos..lines.len())
                    .find(|&j| later.iter().any(|l| l.matches(lines[j])))
                    .unwrap_or(lines.len());
                out.extend(t.lines.iter().cloned());
                // Suppressions stay, whatever their place.
                out.extend(
                    lines[pos..end]
                        .iter()
                        .filter(|l| l.contains("vfl-ignore") || l.contains("vfl:"))
                        .map(|l| l.to_string()),
                );
                pos = end;
            }
            _ => {
                let to = if t.keyed() { lines.len() } else { limit };
                match (pos..to).find(|&j| t.matches(lines[j])) {
                    Some(j) => {
                        out.extend(lines[pos..j].iter().map(|l| l.to_string()));
                        let keep = t.kind == Kind::Fixed || (t.stable && !data.tracked);
                        out.push(if keep {
                            lines[j].to_owned()
                        } else {
                            t.lines[0].clone()
                        });
                        pos = j + 1;
                    }
                    None => out.push(t.lines[0].clone()),
                }
            }
        }
    }
    out.extend(lines[pos..].iter().map(|l| l.to_string()));
    let new = out.iter().map(|l| format!("{l}{eol}")).collect();
    (start, end, new)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// No field: kept as written, text after it included.
    Fixed,
    /// Fields: rewritten.
    Field,
    History,
}

/// One line of the template, rendered.
struct TemplateLine {
    kind: Kind,
    lines: Vec<String>,
    /// The line, or the text before its first field, whitespace collapsed.
    key: String,
    /// Its fields only change with the history (`{author}`, `{created}`...).
    stable: bool,
}

impl TemplateLine {
    /// A key with a letter or a digit names its line wherever it is;
    /// others (`--`, `-- ----`) are matched before the next named line.
    fn keyed(&self) -> bool {
        self.kind != Kind::History && self.key.chars().any(char::is_alphanumeric)
    }

    fn matches(&self, line: &str) -> bool {
        let line = collapse(line);
        match self.kind {
            Kind::History => false,
            Kind::Fixed if !self.keyed() => line == self.key,
            _ => line.starts_with(&self.key),
        }
    }
}

fn render(config: &HeaderConfig, data: &HeaderData, prefix: &str) -> Vec<TemplateLine> {
    config
        .template
        .lines()
        .map(|line| {
            if line.trim() == "{history}" {
                return TemplateLine {
                    kind: Kind::History,
                    lines: data.history.iter().map(|l| comment(l, prefix)).collect(),
                    key: String::new(),
                    stable: false,
                };
            }
            let line = comment(line, prefix);
            let mut fields = Vec::new();
            let rendered = fill(&line, |field| {
                let value = match field {
                    "file" => &data.file,
                    "path" => &data.path,
                    "author" => &data.author,
                    "email" => &data.email,
                    "editor" => &data.editor,
                    "editor_email" => &data.editor_email,
                    "created" => &data.created,
                    "modified" => &data.modified,
                    "date" => &data.date,
                    "year" => &data.year,
                    _ => return None,
                };
                fields.push(field.to_owned());
                Some(value)
            });
            let (kind, key) = match fields.is_empty() {
                true => (Kind::Fixed, collapse(&line)),
                false => (Kind::Field, collapse(&line[..line.find('{').unwrap_or(0)])),
            };
            TemplateLine {
                kind,
                lines: vec![rendered.trim_end().to_owned()],
                key,
                stable: fields
                    .iter()
                    .all(|f| matches!(f.as_str(), "author" | "email" | "created")),
            }
        })
        .collect()
}

/// A template line with `prefix` instead of its leading `--`.
fn comment(line: &str, prefix: &str) -> String {
    let indent = line.len() - line.trim_start().len();
    match line[indent..].strip_prefix("--") {
        Some(rest) => format!("{}{prefix}{rest}", &line[..indent]),
        None => line.to_owned(),
    }
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` with each `{name}` that `value` knows replaced.
fn fill<'a>(text: &str, mut value: impl FnMut(&str) -> Option<&'a str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after
            .find('}')
            .and_then(|close| Some((close, value(&after[..close])?)))
        {
            Some((close, v)) => {
                out.push_str(v);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Seconds since the epoch and the zone offset in seconds of an ident.
fn parse_ident_time(ident: &str) -> Option<(i64, i64)> {
    let mut words = ident.trim().rsplit(' ');
    let zone = words.next()?;
    let secs: i64 = words.next()?.parse().ok()?;
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let digits = zone.trim_start_matches(['+', '-']);
    let hours: i64 = digits.get(..2)?.parse().ok()?;
    let minutes: i64 = digits.get(2..4)?.parse().ok()?;
    Some((secs, sign * (hours * 3600 + minutes * 60)))
}

/// `strftime` for the specifiers dates use: `%Y %y %m %d %e %H %M %S %b
/// %B %j %%`; others are written as is. Git formats the commit dates
/// itself, with every specifier.
fn format_date(format: &str, secs: i64) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let before = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][month as usize - 1];
    let yday = before + day + i64::from(leap && month > 2);
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('Y') => out.push_str(&year.to_string()),
            Some('y') => out.push_str(&format!("{:02}", year % 100)),
            Some('m') => out.push_str(&format!("{month:02}")),
            Some('d') => out.push_str(&format!("{day:02}")),
            Some('e') => out.push_str(&format!("{day:2}")),
            Some('H') => out.push_str(&format!("{:02}", tod / 3600)),
            Some('M') => out.push_str(&format!("{:02}", tod / 60 % 60)),
            Some('S') => out.push_str(&format!("{:02}", tod % 60)),
            Some('b') => out.push_str(&MONTHS[month as usize - 1][..3]),
            Some('B') => out.push_str(MONTHS[month as usize - 1]),
            Some('j') => out.push_str(&format!("{yday:03}")),
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> HeaderConfig {
        HeaderConfig {
            template: "\
-- File        : {file}
-- Author      : {author} <{email}>
-- Created     : {created}
-- Description :
--
-- Waivers:
-- History:
{history}
-- ----------------------------------------"
                .into(),
            ..HeaderConfig::default()
        }
    }

    fn data(history: &[&str]) -> HeaderData {
        HeaderData {
            file: "uart.vhd".into(),
            path: "rtl/uart.vhd".into(),
            author: "Ada".into(),
            email: "ada@example.com".into(),
            editor: "Bob".into(),
            editor_email: "bob@example.com".into(),
            created: "2026-01-02".into(),
            modified: "2026-12-11".into(),
            date: "2026-12-11".into(),
            year: "2026".into(),
            history: history.iter().map(|s| s.to_string()).collect(),
            tracked: true,
        }
    }

    #[test]
    fn inserts_then_updates_in_place() {
        let code = "library ieee;\nuse ieee.std_logic_1164.all;\n";
        let c = config();
        let first = apply(code, &c, &data(&["--   2026-01-02  Ada  first"]), false).unwrap();
        assert_eq!(
            first,
            "-- File        : uart.vhd\n\
             -- Author      : Ada <ada@example.com>\n\
             -- Created     : 2026-01-02\n\
             -- Description :\n\
             --\n\
             -- Waivers:\n\
             -- History:\n\
             --   2026-01-02  Ada  first\n\
             -- ----------------------------------------\n\
             \n\
             library ieee;\nuse ieee.std_logic_1164.all;\n"
        );
        // The user fills in the description and waives a rule.
        let edited = first
            .replace(
                "-- Description :\n",
                "-- Description : UART\n--   with a FIFO\n",
            )
            .replace(
                "-- Waivers:\n",
                "-- Waivers:\n-- vfl-ignore-file: style/line-length\n",
            );
        let history = [
            "--   2026-03-04  Bob  second",
            "--   2026-01-02  Ada  first",
        ];
        let second = apply(&edited, &c, &data(&history), false).unwrap();
        assert_eq!(
            second,
            edited.replace(
                "--   2026-01-02  Ada  first\n",
                "--   2026-03-04  Bob  second\n--   2026-01-02  Ada  first\n"
            )
        );
        // Idempotent.
        assert_eq!(apply(&second, &c, &data(&history), false), None);
    }

    #[test]
    fn keeps_values_of_untracked_files_and_other_comments() {
        let c = config();
        let mut d = data(&[]);
        let text = apply("-- some note\nentity e is end;\n", &c, &d, false).unwrap();
        assert!(
            text.ends_with("\n-- some note\nentity e is end;\n"),
            "{text}"
        );
        d.tracked = false;
        d.author = "Someone".into();
        d.created = "2027-01-01".into();
        assert_eq!(apply(&text, &c, &d, false), None);
    }

    #[test]
    fn verilog_comments_and_crlf() {
        let c = config();
        let text = apply("module m;\r\nendmodule\r\n", &c, &data(&["-- x"]), true).unwrap();
        assert!(text.starts_with("// File        : uart.vhd\r\n"), "{text}");
        assert!(text.contains("\r\n// x\r\n"), "{text}");
        assert_eq!(apply(&text, &c, &data(&["-- x"]), true), None);
    }

    #[test]
    fn last_editor() {
        let c = HeaderConfig {
            template: "-- Last edited by: {editor} <{editor_email}> on {modified}".into(),
            ..HeaderConfig::default()
        };
        let text = apply("entity e is end;\n", &c, &data(&[]), false).unwrap();
        assert!(
            text.starts_with("-- Last edited by: Bob <bob@example.com> on 2026-12-11\n"),
            "{text}"
        );
    }

    #[test]
    fn checks_the_template() {
        assert!(check(&HeaderConfig::default()).is_err());
        assert!(check(&config()).is_ok());
        let mut c = config();
        c.template.push_str("\nnot a comment");
        assert!(check(&c).is_err());
    }

    #[test]
    fn dates() {
        // 2024-02-29 13:05:09 UTC.
        let t = 1_709_211_909;
        assert_eq!(format_date("%Y-%m-%d %H:%M:%S", t), "2024-02-29 13:05:09");
        assert_eq!(
            format_date("%d %b %y, day %j %%", t),
            "29 Feb 24, day 060 %"
        );
        assert_eq!(
            parse_ident_time("A <a@b> 1709211909 -0130"),
            Some((t, -5400))
        );
    }
}
