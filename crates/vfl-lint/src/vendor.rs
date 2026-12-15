//! Linting FPGA vendor files (`vendor/*` rules): Quartus settings, SDC
//! and XDC constraints, Tcl scripts. They are not part of the analysis:
//! each is linted on its own, from its text.

use std::path::Path;

use vfl_config::{Config, Level};
use vfl_sema::{Analysis, DeclKind, FileId};
use vfl_syntax::{LineIndex, TextRange};
use vfl_vendor::{Context, Kind, Ports};

use crate::suppress::Suppressions;
use crate::waiver::Waivers;
use crate::{Diagnostic, rules};

pub use vfl_vendor::{Kind as VendorKind, is_vendor_file};

/// The ports of every entity and Verilog module of `analysis`, for
/// `vendor/unknown-port`.
pub fn ports(analysis: &Analysis) -> Ports {
    let mut ports = Ports::default();
    for (unit, info) in analysis.units().iter().enumerate() {
        if info.kind != DeclKind::Entity {
            continue;
        }
        let names = analysis
            .unit_decls(unit as vfl_sema::UnitId)
            .iter()
            .filter(|d| matches!(d.kind, DeclKind::Port { .. }))
            .map(|d| d.name.as_str());
        ports.add(&info.name, names);
    }
    for file in 0..analysis.files().len() {
        for module in analysis.foreign_modules(file as FileId).unwrap_or(&[]) {
            ports.add(&module.name, module.ports.iter().map(|p| p.name.as_str()));
        }
    }
    ports
}

/// The diagnostics of the vendor file at `path`, with `text`, as file
/// `file` of the caller, and problems with the configuration, with the
/// `project/library-conflict` messages shown in it (see
/// [`crate::library_conflicts`]). Nothing else for a file that is not a
/// vendor file.
pub fn lint(
    path: &Path,
    text: &str,
    config: &Config,
    root: Option<&Path>,
    ports: Option<&Ports>,
    file: FileId,
    conflicts: &[(TextRange, String)],
) -> (Vec<Diagnostic>, Vec<String>) {
    let lint = &config.lint;
    let level = |id: &str| rules::level(lint, id);
    let conflicts: Vec<Diagnostic> = (conflicts.iter())
        .filter(|_| level(crate::LIBRARY_CONFLICT) != Level::Off)
        .map(|(range, message)| Diagnostic {
            rule: crate::LIBRARY_CONFLICT,
            level: level(crate::LIBRARY_CONFLICT),
            file,
            range: *range,
            message: message.clone(),
            fix: None,
            rename: None,
            also: Vec::new(),
        })
        .collect();
    let (mut diagnostics, errors) = lint_vendor(path, text, config, root, ports, file);
    diagnostics.splice(0..0, conflicts);
    (diagnostics, errors)
}

fn lint_vendor(
    path: &Path,
    text: &str,
    config: &Config,
    root: Option<&Path>,
    ports: Option<&Ports>,
    file: FileId,
) -> (Vec<Diagnostic>, Vec<String>) {
    let Some(kind) = Kind::of(path) else {
        return (Vec::new(), Vec::new());
    };
    let lint = &config.lint;
    let mut errors = Vec::new();
    let level = |id: &str| rules::level(lint, id);
    if rules::RULES
        .iter()
        .filter(|r| r.id.starts_with("vendor/"))
        .all(|r| level(r.id) == Level::Off)
    {
        return (Vec::new(), errors);
    }
    let strict_commands =
        rules::bool_option(lint, vfl_vendor::rules::UNKNOWN_COMMAND, "strict", false)
            .unwrap_or_else(|error| {
                errors.push(error);
                false
            });
    let cx = Context {
        root,
        ports,
        strict_commands,
    };
    let findings = vfl_vendor::check(kind, path, text, &cx);
    if findings.is_empty() {
        return (Vec::new(), errors);
    }
    let index = LineIndex::new(text);
    let suppressions = Suppressions::hash_comments(&vfl_vendor::comments(kind, text), text, &index);
    let waivers = Waivers::new(&lint.waivers, path, root, &mut errors);
    let diagnostics = findings
        .into_iter()
        .filter_map(|f| {
            let rule = rules::find(f.rule)?.id;
            let level = level(rule);
            let line = index.line(f.range.start());
            if level == Level::Off
                || suppressions.suppressed(rule, line)
                || waivers.waived(rule, line, &f.message)
            {
                return None;
            }
            Some(Diagnostic {
                rule,
                level,
                file,
                range: f.range,
                message: f.message,
                fix: f.replacement.map(|(range, text)| vfl_sema::Fix {
                    title: if text.is_empty() {
                        "Remove the repeated command".into()
                    } else {
                        format!("Change to `{text}`")
                    },
                    // A repeated command does nothing; a corrected name
                    // makes the tool act on it.
                    safe: text.is_empty(),
                    edits: vec![vfl_sema::Edit { range, text }],
                }),
                rename: None,
                also: Vec::new(),
            })
        })
        .collect();
    (diagnostics, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_suppressions_and_waivers_apply() {
        let text = "set_global_assignment -name VHLD_FILE a.vhd\n\
                    set_location_assignment PIN_A1 -to a\n\
                    set_location_assignment PIN_A1 -to b ;# vfl-ignore vendor/pin-conflict\n\
                    set_instance_assignmnt -name X 1\n";
        let path = Path::new("/nowhere/top.qsf");
        let rules_of = |config: &Config| -> Vec<&'static str> {
            lint(path, text, config, None, None, 7, &[])
                .0
                .iter()
                .map(|d| d.rule)
                .collect()
        };
        let config = Config::default();
        assert_eq!(
            rules_of(&config),
            ["vendor/misspelled-name", "vendor/unknown-command"]
        );
        let config = Config::from_toml_str(
            "[lint.rules]\n\"vendor/misspelled-name\" = \"off\"\n\
             [[lint.waiver]]\nrules = [\"vendor/unknown-command\"]\n",
        )
        .unwrap();
        assert!(rules_of(&config).is_empty());
        assert!(
            lint(
                Path::new("a.vhd"),
                text,
                &Config::default(),
                None,
                None,
                0,
                &[]
            )
            .0
            .is_empty()
        );
    }

    #[test]
    fn misspellings_and_repeats_are_fixed() {
        let text = "set_global_assignment -name FAMILY \"Cyclone V\"\n\
                    set_global_assignmnt -name DEVICE 5CEBA4F23C7\n\
                    set_global_assignment -name FAMILY \"Cyclone V\"\n\
                    set_global_assignment -name VHLD_FILE a.vhd\n";
        let (diagnostics, _) = lint(
            Path::new("/nowhere/top.qsf"),
            text,
            &Config::default(),
            None,
            None,
            0,
            &[],
        );
        let fixes: Vec<(&str, String, bool)> = diagnostics
            .iter()
            .filter_map(|d| {
                let fix = d.fix.as_ref()?;
                Some((d.rule, crate::apply_fixes(text, [fix]).0, fix.safe))
            })
            .collect();
        assert_eq!(fixes.len(), 3, "{diagnostics:#?}");
        assert!(fixes.contains(&(
            "vendor/unknown-command",
            text.replace("assignmnt", "assignment"),
            false
        )));
        assert!(
            fixes.contains(&(
                "vendor/duplicate-assignment",
                text.replacen("set_global_assignment -name FAMILY \"Cyclone V\"\n", "", 2)
                    .replacen(
                        "set_global_assignmnt",
                        "set_global_assignment -name FAMILY \"Cyclone V\"\nset_global_assignmnt",
                        1
                    ),
                true
            ))
        );
        assert!(fixes.contains(&(
            "vendor/misspelled-name",
            text.replace("VHLD_FILE", "VHDL_FILE"),
            false
        )));
    }

    #[test]
    fn slash_comments_suppress_in_statement_files() {
        let text = "IO_LOC \"a\" 1;\nIO_LOC \"b\" 1; // vfl-ignore vendor/pin-conflict\n\
                    IO_LOC \"c\" 2;\nIO_LOC \"d\" 2;\n";
        let (diagnostics, _) = lint(
            Path::new("pins.cst"),
            text,
            &Config::default(),
            None,
            None,
            0,
            &[],
        );
        let lines: Vec<u32> = diagnostics
            .iter()
            .map(|d| LineIndex::new(text).line(d.range.start()))
            .collect();
        assert_eq!(lines, [3]);
    }
}
