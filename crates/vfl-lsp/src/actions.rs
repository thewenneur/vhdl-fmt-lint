//! The fixes offered for the problems in a range: each rule's own fix,
//! renaming a declaration to follow a naming convention, importing a name
//! that is declared in a package, associating the ports an instantiation
//! leaves out, and silencing the rule with a
//! `-- vfl-ignore` comment (`// vfl-ignore` in Verilog).

use vfl_sema::{DeclKind, FileId};
use vfl_syntax::{SyntaxKind, TextRange, TextSize};

use regex::Regex;

use crate::world::World;

/// Replacements, by file.
pub(crate) type Edits = Vec<(FileId, TextRange, String)>;

/// A fix for one problem.
pub(crate) struct Action {
    pub title: String,
    /// The problem's index in `world.lint`.
    pub problem: usize,
    /// Whether it keeps the design's behavior.
    pub safe: bool,
    /// The fix to apply without asking, when it is the only one.
    pub preferred: bool,
    /// A rename everywhere rather than a fix of the problem's file.
    pub rename: Option<String>,
    /// Silences the problem rather than fixing it.
    pub silences: bool,
    /// Associates the ports an instantiation leaves out, with edits worked
    /// out when it is chosen ([`crate::associate::edits`]).
    pub associate: Option<Associate>,
    pub edits: Edits,
}

/// Which associations a `sema/unassociated-port` fix adds.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Associate {
    /// A port map rather than a generic map.
    pub ports: bool,
    /// Every port left out, not only the ones that must be associated.
    pub all: bool,
}

/// The fixes for the problems of `file` that touch `start..end`, the
/// rules' own fixes first.
pub(crate) fn actions(world: &World, file: FileId, start: TextSize, end: TextSize) -> Vec<Action> {
    let mut fixes = Vec::new();
    let mut silencing = Vec::new();
    for (index, d) in world.lint.iter().enumerate() {
        if d.file != file || d.range.end() < start || d.range.start() > end {
            continue;
        }
        for fix in d.fix.iter().chain(&d.also) {
            let title = if fix.safe {
                fix.title.clone()
            } else {
                format!("{} (may change behavior)", fix.title)
            };
            let edits: Edits = fix
                .edits
                .iter()
                .map(|e| (file, e.range, e.text.clone()))
                .collect();
            // Findings on one line can share a fix (`sema/fsm-missing-state`).
            if fixes
                .iter()
                .any(|a: &Action| a.title == title && a.edits == edits)
            {
                continue;
            }
            fixes.push(Action {
                title,
                problem: index,
                safe: fix.safe,
                preferred: fix.safe,
                rename: None,
                silences: false,
                associate: None,
                edits,
            });
        }
        // Its edits, across the project, are worked out when it is chosen.
        if let Some(new_name) = &d.rename {
            let old = &world.doc(file).text[std::ops::Range::<usize>::from(d.range)];
            fixes.push(Action {
                title: format!("Rename `{old}` to `{new_name}` everywhere"),
                problem: index,
                safe: true,
                preferred: true,
                rename: Some(new_name.clone()),
                silences: false,
                associate: None,
                edits: Vec::new(),
            });
        }
        if d.rule == vfl_sema::codes::UNRESOLVED_NAME && world.is_vhdl(file) {
            fixes.extend(
                imports(world, file, d.range)
                    .into_iter()
                    .map(|(title, edits)| Action {
                        title,
                        problem: index,
                        safe: true,
                        preferred: false,
                        rename: None,
                        silences: false,
                        associate: None,
                        edits,
                    }),
            );
        }
        if d.rule == vfl_sema::codes::UNASSOCIATED_PORT && world.is_vhdl(file) {
            // "port `a` of entity `e` must be associated"
            let ports = d.message.starts_with("port");
            if let Some(missing) = crate::associate::missing(world, file, d.range.start(), ports)
                && !missing.required.is_empty()
            {
                for all in [false, true] {
                    if all && missing.optional.is_empty() {
                        continue;
                    }
                    fixes.push(Action {
                        title: crate::associate::title(world, &missing, all),
                        problem: index,
                        safe: true,
                        preferred: !all,
                        rename: None,
                        silences: false,
                        associate: Some(Associate { ports, all }),
                        edits: Vec::new(),
                    });
                }
            }
        }
        if d.rule == vfl_sema::extra_codes::UNSAFE_FSM && world.is_vhdl(file) {
            fixes.extend(safe_fsm(world, file, d.range).into_iter().map(
                |(title, preferred, edits)| Action {
                    title,
                    problem: index,
                    safe: true,
                    preferred,
                    rename: None,
                    silences: false,
                    associate: None,
                    edits,
                },
            ));
        }
        if d.rule != "syntax/error" && d.rule != crate::world::TOO_LARGE {
            for (title, edit) in silence(world, file, d.range, d.rule) {
                if silencing.iter().any(|a: &Action| a.title == title) {
                    continue;
                }
                silencing.push(Action {
                    title,
                    problem: index,
                    safe: true,
                    preferred: false,
                    rename: None,
                    silences: true,
                    associate: None,
                    edits: vec![edit],
                });
            }
        }
    }
    fixes.extend(silencing);
    fixes
}

/// The safe-state attributes for the state register named at `range`
/// (`sema/unsafe-fsm`), with whether each is preferred: the one the
/// target vendor's synthesis reads, or one per attribute when the vendor
/// files do not tell the vendor. AMD Vivado reads `fsm_safe_state` on the
/// signal; Quartus, Synplify (Lattice, Microchip) and Gowin read
/// `syn_encoding` on the type, so that one goes after the type, in its
/// file.
fn safe_fsm(world: &World, file: FileId, range: TextRange) -> Vec<(String, bool, Edits)> {
    use vfl_lint::Vendor;
    let analysis = &world.analysis;
    let Some((signal, decl)) = analysis
        .decls()
        .find(|(_, d)| d.file == file && d.range == range && d.kind == DeclKind::Signal)
    else {
        return Vec::new();
    };
    let Some(ty) = analysis
        .base_type(decl.subtype.unwrap_or(signal))
        .and_then(|t| analysis.decl(t))
    else {
        return Vec::new();
    };
    // After the declaration, on lines of its indentation.
    let after = |file: FileId, full: TextRange, lines: [String; 2]| {
        let text = world.doc(file).text;
        let end = usize::from(full.end());
        let line = text[..end].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = text[line..]
            .chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .collect();
        let inserted: String = lines.iter().map(|l| format!("\n{indent}{l}")).collect();
        vec![(file, TextRange::empty(full.end()), inserted)]
    };
    let amd = || {
        after(
            file,
            decl.full_range,
            [
                "attribute fsm_safe_state : string;".to_string(),
                format!(
                    "attribute fsm_safe_state of {} : signal is \"reset_state\";",
                    decl.spelling
                ),
            ],
        )
    };
    let synplify = || {
        after(
            ty.file,
            ty.full_range,
            [
                "attribute syn_encoding : string;".to_string(),
                format!(
                    "attribute syn_encoding of {} : type is \"safe\";",
                    ty.spelling
                ),
            ],
        )
    };
    let amd_title = "Add the AMD Vivado safe-state attribute `fsm_safe_state`";
    let synplify_title =
        |who: &str| format!("Add the {who} safe-state attribute `syn_encoding = \"safe\"`");
    match world.target().and_then(|t| t.vendor) {
        Some(Vendor::Amd) => vec![(amd_title.to_string(), true, amd())],
        Some(vendor) => vec![(synplify_title(vendor.name()), true, synplify())],
        None => vec![
            (amd_title.to_string(), false, amd()),
            (
                synplify_title("Intel/Lattice/Microchip/Gowin"),
                false,
                synplify(),
            ),
        ],
    }
}

/// `use` clauses that would make the name at `range` visible: one per
/// package that declares it, in the project or the bundled libraries.
fn imports(world: &World, file: FileId, range: TextRange) -> Vec<(String, Edits)> {
    let analysis = &world.analysis;
    let doc = world.doc(file);
    let name = &doc.text[std::ops::Range::<usize>::from(range)];
    if name.contains('.') {
        return Vec::new();
    }
    let key = vfl_syntax::identifier_key(name);
    let root = analysis.files()[file as usize].syntax();
    let Some(design_unit) = root
        .children()
        .filter(|n| n.kind() == SyntaxKind::DESIGN_UNIT)
        .find(|n| n.text_range().contains_range(range))
    else {
        return Vec::new();
    };
    let here = analysis
        .file_units(file)
        .next()
        .map(|u| analysis.units()[u as usize].library.clone());
    let context = design_unit
        .children()
        .find(|n| n.kind() == SyntaxKind::CONTEXT_CLAUSE);
    // The clauses of the unit and of the units before it (an
    // architecture's entity, in the same file).
    let context_text: String = root
        .children()
        .filter(|n| n.kind() == SyntaxKind::DESIGN_UNIT && n.text_range().start() <= range.start())
        .filter_map(|u| {
            u.children()
                .find(|n| n.kind() == SyntaxKind::CONTEXT_CLAUSE)
        })
        .map(|c| c.text().to_string().to_ascii_lowercase())
        .collect();
    // After the last clause, or before the unit.
    let (at, before, after) = match context.as_ref().and_then(|c| c.last_child()) {
        Some(last) => (last.text_range().end(), "\n", ""),
        None => {
            let start = design_unit
                .first_token()
                .map(|t| {
                    let mut t = t;
                    while t.kind().is_trivia() {
                        match t.next_token() {
                            Some(next) => t = next,
                            None => break,
                        }
                    }
                    t.text_range().start()
                })
                .unwrap_or(design_unit.text_range().start());
            (start, "", "\n")
        }
    };
    let mut packages: Vec<(String, String)> = Vec::new();
    for unit in 0..analysis.units().len() as vfl_sema::UnitId {
        let Some(decl) = analysis.unit_decls(unit).first() else {
            continue;
        };
        if decl.kind != DeclKind::Package {
            continue;
        }
        let Some(members) = &decl.members else {
            continue;
        };
        if members.get(&key).is_empty() {
            continue;
        }
        let library = analysis.units()[unit as usize].library.clone();
        let library = if Some(&library) == here.as_ref() {
            "work".to_owned()
        } else {
            library
        };
        // The bundled sources are in upper case.
        let builtin = analysis.files()[decl.file as usize].builtin;
        let package = if builtin { &decl.name } else { &decl.spelling };
        let entry = (library, package.clone());
        if !packages.contains(&entry) {
            packages.push(entry);
        }
    }
    packages
        .sort_by_key(|(library, package)| (library != "work", library.clone(), package.clone()));
    packages
        .into_iter()
        .take(5)
        .map(|(library, package)| {
            let clause = format!("use {library}.{package}.all;");
            let declared = library == "work"
                || library == "std"
                || context_text
                    .split(';')
                    .any(|c| c.trim().starts_with("library") && c.contains(library.as_str()));
            let mut text = String::from(before);
            if !declared {
                text.push_str(&format!("library {library};\n"));
            }
            text.push_str(&clause);
            text.push_str(after);
            (
                format!("Add `{clause}`"),
                vec![(file, TextRange::empty(at), text)],
            )
        })
        .collect()
}

/// Comments that silence `rule` on the line of `range`, and in the whole
/// file.
fn silence(
    world: &World,
    file: FileId,
    range: TextRange,
    rule: &str,
) -> Vec<(String, (FileId, TextRange, String))> {
    let text = world.doc(file).text;
    let marker = if world.is_vhdl(file) { "--" } else { "//" };
    let path = &world.analysis.files()[file as usize].path;
    // An invalid pattern is reported by the lint.
    let zone = world.config_of(path).lint.ignore_file_zone.as_deref();
    let zone = zone.and_then(|z| Regex::new(z).ok());
    let zone = zone.as_ref();
    let start = usize::from(range.start());
    let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let line = text[line_start..line_end].trim_end_matches('\r');
    let mut out = Vec::new();
    let (at, len, comment) = line_ignore(line, marker, rule);
    let at = line_start + at;
    out.push((
        format!("Ignore `{rule}` on this line"),
        (
            file,
            TextRange::at(TextSize::from(at as u32), TextSize::from(len as u32)),
            comment,
        ),
    ));
    let (at, comment) = file_ignore(text, marker, rule, zone);
    out.push((
        format!("Ignore `{rule}` in this file"),
        (file, TextRange::empty(TextSize::from(at as u32)), comment),
    ));
    out
}

/// The edit, within `line`, that silences `rule` on it: start, length
/// replaced and text.
fn line_ignore(line: &str, marker: &str, rule: &str) -> (usize, usize, String) {
    let indent = &line[..line.len() - line.trim_start().len()];
    let comment = line.find(marker);
    match (ignore_comment(line, marker), comment) {
        // Add the rule to the comment that is there.
        (Some(after_rules), _) => (after_rules, 0, format!(", {rule}")),
        (None, None) => (
            line.trim_end().len(),
            0,
            format!("  {marker} vfl-ignore {rule}"),
        ),
        // A comment after code becomes the justification:
        // `-- vfl-ignore rule : comment`.
        (None, Some(c))
            if !line[..c].trim().is_empty()
                && !line[c + marker.len()..]
                    .trim_start()
                    .starts_with("vfl-ignore") =>
        {
            let body = &line[c + marker.len()..];
            let space = body.len() - body.trim_start().len();
            let text = if body.trim().is_empty() {
                format!(" vfl-ignore {rule}")
            } else {
                format!(" vfl-ignore {rule} : ")
            };
            (c + marker.len(), space, text)
        }
        // Silence the line from the line above.
        (None, Some(_)) => (0, 0, format!("{indent}{marker} vfl-ignore {rule}\n")),
    }
}

/// Where a `vfl-ignore-file rule` comment goes, and its text. In the file
/// header (the comments before the first line of code): on a line of its
/// own below the first `--` comment that matches `zone` (`[lint]
/// ignore_file_zone`) and the `vfl-ignore-file` comments right under it,
/// else added to a `vfl-ignore-file` comment that names rules, else on a
/// line of its own after the header.
fn file_ignore(text: &str, marker: &str, rule: &str, zone: Option<&Regex>) -> (usize, String) {
    let mut offset = 0;
    let mut end = 0;
    let mut in_block = false;
    let mut extend = None;
    // The end of the zone so far, its comment prefix, and whether it can
    // still grow.
    let mut in_zone: Option<(usize, &str, bool)> = None;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let trimmed = line.trim();
        let mut ignore_line = false;
        if in_block {
            in_block = !trimmed.contains("*/");
        } else if let Some(block) = trimmed.strip_prefix("/*") {
            in_block = !block.contains("*/");
        } else if let Some(body) = trimmed.strip_prefix(marker) {
            if let Some(rest) = body.trim_start().strip_prefix("vfl-ignore-file")
                && rest.starts_with([' ', '\t', ':'])
            {
                ignore_line = true;
                let rules = rest.find(marker).map_or(rest, |i| &rest[..i]).trim_end();
                if extend.is_none() && !rules.trim_start_matches(':').trim().is_empty() {
                    // `rest` and `line` end together.
                    let rules_end = line.trim_end().len() - rest.trim_end().len() + rules.len();
                    extend = Some(start + rules_end);
                }
            } else if in_zone.is_none() && zone.is_some_and(|z| z.is_match(trimmed)) {
                let prefix = line.len() - line.trim_start().len() + marker.len();
                let prefix = &line[..prefix + body.len() - body.trim_start().len()];
                in_zone = Some((offset, prefix, true));
            }
        } else if trimmed.is_empty() {
            continue;
        } else {
            break;
        }
        if let Some((zone_end, _, open)) = &mut in_zone
            && *open
            && *zone_end != offset
        {
            if ignore_line {
                *zone_end = offset;
            } else {
                *open = false;
            }
        }
        end = offset;
    }
    if let Some((at, prefix, _)) = in_zone {
        let newline = if text[..at].ends_with('\n') { "" } else { "\n" };
        return (at, format!("{newline}{prefix}vfl-ignore-file {rule}\n"));
    }
    if let Some(at) = extend {
        return (at, format!(", {rule}"));
    }
    // A header without a line break after it ends the file.
    let newline = if text[..end].ends_with('\n') || end == 0 {
        ""
    } else {
        "\n"
    };
    (end, format!("{newline}{marker} vfl-ignore-file {rule}\n"))
}

/// Where the rule list of a trailing `-- vfl-ignore rules` comment ends in
/// `line`, if it has one that names rules. `marker` starts a comment.
fn ignore_comment(line: &str, marker: &str) -> Option<usize> {
    let start = format!("{marker} vfl-ignore ");
    let comment = line.find(&start)?;
    if line[comment..].starts_with(&format!("{marker} vfl-ignore-file")) {
        return None;
    }
    let rules_start = comment + start.len();
    let rest = &line[rules_start..];
    // The rules end at a nested comment or at the `:` of a justification.
    let end = [rest.find(marker), rest.find(':')]
        .into_iter()
        .flatten()
        .min();
    let rules = end.map_or(rest, |i| &rest[..i]).trim_end();
    (!rules.is_empty()).then_some(rules_start + rules.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_ignores_go_after_the_header() {
        let fix = |text: &str, marker| {
            let (at, comment) = file_ignore(text, marker, "a/b", None);
            format!("{}{comment}{}", &text[..at], &text[at..])
        };
        assert_eq!(
            fix("library ieee;\n", "--"),
            "-- vfl-ignore-file a/b\nlibrary ieee;\n"
        );
        assert_eq!(
            fix("-- File: x.vhd\n-- Author: me\n\nlibrary ieee;\n", "--"),
            "-- File: x.vhd\n-- Author: me\n-- vfl-ignore-file a/b\n\nlibrary ieee;\n"
        );
        // The header's own `vfl-ignore-file` comment is extended.
        assert_eq!(
            fix(
                "-- File: x.vhd\n--   vfl-ignore-file c/d -- legacy\n-- end\nentity e is end;\n",
                "--"
            ),
            "-- File: x.vhd\n--   vfl-ignore-file c/d, a/b -- legacy\n-- end\nentity e is end;\n"
        );
        // One that silences everything or comes after the code is not.
        assert_eq!(
            fix(
                "// vfl-ignore-file\nmodule m; endmodule // vfl-ignore-file c/d\n",
                "//"
            ),
            "// vfl-ignore-file\n// vfl-ignore-file a/b\nmodule m; endmodule // vfl-ignore-file c/d\n"
        );
        assert_eq!(
            fix("/* header\n * text */\nmodule m; endmodule\n", "//"),
            "/* header\n * text */\n// vfl-ignore-file a/b\nmodule m; endmodule\n"
        );
        assert_eq!(
            fix("-- only a comment", "--"),
            "-- only a comment\n-- vfl-ignore-file a/b\n"
        );
    }

    #[test]
    fn file_ignores_go_in_the_configured_zone() {
        let zone = Regex::new("(?i)waivers:").unwrap();
        let fix = |text: &str| {
            let (at, comment) = file_ignore(text, "--", "a/b", Some(&zone));
            format!("{}{comment}{}", &text[..at], &text[at..])
        };
        assert_eq!(
            fix(
                "-- File: x.vhd\n--   Waivers:\n--   vfl-ignore-file c/d\n-- Author: me\nlibrary ieee;\n"
            ),
            "-- File: x.vhd\n--   Waivers:\n--   vfl-ignore-file c/d\n--   vfl-ignore-file a/b\n-- Author: me\nlibrary ieee;\n"
        );
        assert_eq!(
            fix("-- WAIVERS:\n\nlibrary ieee;\n"),
            "-- WAIVERS:\n-- vfl-ignore-file a/b\n\nlibrary ieee;\n"
        );
        // A header without the zone, and a match after the code.
        assert_eq!(
            fix("-- File: x.vhd\nlibrary ieee; -- waivers:\n"),
            "-- File: x.vhd\n-- vfl-ignore-file a/b\nlibrary ieee; -- waivers:\n"
        );
    }

    #[test]
    fn trailing_ignore_comments_are_extended() {
        let line = "  signal x : bit;  -- vfl-ignore sema/unused-signal -- legacy";
        let at = ignore_comment(line, "--").unwrap();
        assert_eq!(
            &line[..at],
            "  signal x : bit;  -- vfl-ignore sema/unused-signal"
        );
        assert_eq!(ignore_comment("  x <= y; -- note", "--"), None);
        let line = "  wire x;  // vfl-ignore sema/unused-signal // legacy";
        let at = ignore_comment(line, "//").unwrap();
        assert_eq!(&line[..at], "  wire x;  // vfl-ignore sema/unused-signal");
        let line = "  x <= y; -- vfl-ignore a/b : legacy, see c/d";
        assert_eq!(
            &line[..ignore_comment(line, "--").unwrap()],
            "  x <= y; -- vfl-ignore a/b"
        );
    }

    #[test]
    fn line_comments_become_justifications() {
        let fix = |line: &str, marker| {
            let (at, len, text) = line_ignore(line, marker, "a/b");
            format!("{}{text}{}", &line[..at], &line[at + len..])
        };
        assert_eq!(fix("  x <= y;", "--"), "  x <= y;  -- vfl-ignore a/b");
        assert_eq!(
            fix("  x <= y; --   kept on purpose", "--"),
            "  x <= y; -- vfl-ignore a/b : kept on purpose"
        );
        assert_eq!(fix("  x <= y; --", "--"), "  x <= y; -- vfl-ignore a/b");
        assert_eq!(
            fix("  wire x; // spare", "//"),
            "  wire x; // vfl-ignore a/b : spare"
        );
        assert_eq!(
            fix("  x <= y; -- vfl-ignore c/d : why", "--"),
            "  x <= y; -- vfl-ignore c/d, a/b : why"
        );
        // A comment alone on its line, or a whole-file one, stays as it is.
        assert_eq!(fix("  -- note", "--"), "  -- vfl-ignore a/b\n  -- note");
        assert_eq!(
            fix("  x <= y; -- vfl-ignore-file c/d", "--"),
            "  -- vfl-ignore a/b\n  x <= y; -- vfl-ignore-file c/d"
        );
    }
}
