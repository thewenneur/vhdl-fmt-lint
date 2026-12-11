//! Which commands of the plugin give each feature of the language server,
//! so that the plugin keeps up with it: the tests fail when the server
//! answers a request, or offers a kind of code action, that is not listed
//! here, or when a listed command is not documented.

/// Each language server request, code action kind and published
/// notification, with the plugin commands that give the same feature.
pub const FEATURES: &[(&str, &[&str])] = &[
    (
        "textDocument/formatting",
        &["Format document", "Format on save"],
    ),
    ("textDocument/rangeFormatting", &["Format selection"]),
    ("textDocument/onTypeFormatting", &["Format on type"]),
    ("textDocument/definition", &["Go to definition"]),
    // Go to definition on a body's name opens what the body completes.
    ("textDocument/declaration", &["Go to definition"]),
    ("textDocument/implementation", &["Go to implementation"]),
    ("textDocument/typeDefinition", &["Go to type definition"]),
    (
        "textDocument/prepareCallHierarchy",
        &["Show call hierarchy"],
    ),
    ("callHierarchy/incomingCalls", &["Show call hierarchy"]),
    ("callHierarchy/outgoingCalls", &["Show call hierarchy"]),
    // The instances a code lens counts are listed with the callers.
    ("textDocument/codeLens", &["Show call hierarchy"]),
    ("codeLens/resolve", &["Show call hierarchy"]),
    ("textDocument/selectionRange", &["Expand selection"]),
    // Rename symbol renames a name and its `end` name together.
    ("textDocument/linkedEditingRange", &["Rename symbol"]),
    // Scintilla has no inline hints: the formal names are in the
    // parameter hints.
    ("textDocument/inlayHint", &["Show parameters"]),
    ("textDocument/references", &["Find references"]),
    ("textDocument/documentHighlight", &["Highlight uses"]),
    ("textDocument/hover", &["Show type", "Code assistance"]),
    ("textDocument/documentSymbol", &["Go to symbol in file"]),
    ("textDocument/foldingRange", &["Fold code"]),
    ("workspace/symbol", &["Go to symbol in project"]),
    ("textDocument/prepareRename", &["Rename symbol"]),
    ("textDocument/rename", &["Rename symbol"]),
    (
        "textDocument/completion",
        &["Complete word", "Code assistance"],
    ),
    (
        "textDocument/signatureHelp",
        &["Show parameters", "Code assistance"],
    ),
    (
        "textDocument/semanticTokens/full",
        &["Color names by meaning"],
    ),
    (
        "textDocument/semanticTokens/full/delta",
        &["Color names by meaning"],
    ),
    (
        "textDocument/semanticTokens/range",
        &["Color names by meaning"],
    ),
    (
        "textDocument/codeAction",
        &["Fix problem at caret", "Fix all problems"],
    ),
    (
        "codeAction/resolve",
        &[
            "Fix problem at caret",
            "Generate testbench",
            "Generate project config (vfl.toml)",
            "Generate fixture values",
            "Refactor at caret",
            "Insert or update file header",
        ],
    ),
    ("quickfix", &["Fix problem at caret"]),
    ("source.fixAll.vfl", &["Fix all problems"]),
    (
        vfl_lsp::header::HEADER_KIND,
        &["Insert or update file header"],
    ),
    (
        "textDocument/willSaveWaitUntil",
        &["Insert or update file header"],
    ),
    (vfl_lsp::generate::TESTBENCH_KIND, &["Generate testbench"]),
    (
        vfl_lsp::generate::FIXTURE_KIND,
        &["Generate fixture values"],
    ),
    (vfl_lsp::interface::KIND, &["Refactor at caret"]),
    (
        vfl_lsp::settings::GENERATE_CONFIG_KIND,
        &["Generate project config (vfl.toml)"],
    ),
    ("vfl/projectConfig", &["Generate project config (vfl.toml)"]),
    ("vfl/hierarchy", &["Show design hierarchy"]),
    (
        "vfl/entities",
        &[
            "Insert entity instantiation",
            "Insert component instantiation",
            "Insert component declaration",
            "Generate testbench",
        ],
    ),
    (
        "vfl/generate",
        &[
            "Insert entity instantiation",
            "Insert component instantiation",
            "Insert component declaration",
            "Generate testbench",
        ],
    ),
    (
        "textDocument/publishDiagnostics",
        &[
            "Lint automatically",
            "Lint document",
            "List problems in project",
            "Show messages under lines",
        ],
    ),
    ("window/showMessage", &["Lint automatically"]),
    ("workspace/didChangeWatchedFiles", &["Reload project"]),
    (
        "workspace/didChangeConfiguration",
        &[
            "My lint preset (over vfl.toml)...",
            "My format style (over vfl.toml)...",
            "My format settings (over vfl.toml)...",
            "My settings file (over vfl.toml)",
            "My Verilog mode (over vfl.toml)...",
        ],
    ),
];

/// The commands that know VHDL only, with why. Every other command of
/// [`FEATURES`] works in a Verilog or SystemVerilog buffer as in a VHDL one
/// (with `[verilog]` `mode = "full"`), and what the plugin asks the engine
/// by itself (the type on hover, the uses of the name at the caret,
/// parameter hints and completions while typing) it asks for a buffer that
/// `is_hdl`. The README says which these are, and a test of the engine
/// fails when a command not listed here finds nothing in a Verilog file.
pub const VHDL_ONLY: &[(&str, &str)] = &[
    (
        "Insert component instantiation",
        "writes VHDL, for an architecture",
    ),
    (
        "Insert component declaration",
        "writes VHDL, for an architecture",
    ),
    ("Generate fixture values", "reads VHDL declarations"),
    ("Refactor at caret", "reads VHDL interfaces and signals"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str) -> bool {
        FEATURES.iter().any(|(feature, _)| *feature == name)
    }

    /// The methods `handlers::request` answers, from its source.
    fn requests() -> Vec<&'static str> {
        let source = include_str!("../../../crates/vfl-lsp/src/handlers.rs");
        // Line by line: a Windows checkout may have CRLF line ends.
        source
            .lines()
            .skip_while(|line| !line.starts_with("pub fn request("))
            .take_while(|line| *line != "}")
            .filter_map(|line| {
                let rest = line.trim().strip_prefix('"')?;
                let (method, after) = rest.split_once('"')?;
                after.trim_start().starts_with("=>").then_some(method)
            })
            .collect()
    }

    #[test]
    fn every_request_of_the_server_has_a_command() {
        let requests = requests();
        assert!(requests.len() > 15, "{requests:?}");
        let missing: Vec<&str> = requests.into_iter().filter(|m| !listed(m)).collect();
        assert!(
            missing.is_empty(),
            "the language server answers {missing:?}, which the Notepad++ plugin does not offer"
        );
    }

    #[test]
    fn every_code_action_kind_has_a_command() {
        let capabilities = serde_json::to_value(vfl_lsp::capabilities()).unwrap();
        let kinds = capabilities["codeActionProvider"]["codeActionKinds"]
            .as_array()
            .expect("code action kinds");
        for kind in kinds {
            let kind = kind.as_str().unwrap();
            assert!(
                listed(kind),
                "code action kind {kind} has no Notepad++ command"
            );
        }
        // Every capability is backed by a request listed above.
        let object = capabilities.as_object().unwrap();
        for (name, value) in object {
            if value.is_null() || name == "textDocumentSync" {
                continue;
            }
            assert!(
                [
                    "documentFormattingProvider",
                    "documentRangeFormattingProvider",
                    "documentOnTypeFormattingProvider",
                    "definitionProvider",
                    "referencesProvider",
                    "hoverProvider",
                    "documentSymbolProvider",
                    "foldingRangeProvider",
                    "workspaceSymbolProvider",
                    "documentHighlightProvider",
                    "renameProvider",
                    "completionProvider",
                    "signatureHelpProvider",
                    "semanticTokensProvider",
                    "codeActionProvider",
                    "declarationProvider",
                    "implementationProvider",
                    "typeDefinitionProvider",
                    "callHierarchyProvider",
                    "codeLensProvider",
                    "selectionRangeProvider",
                    "linkedEditingRangeProvider",
                    "inlayHintProvider",
                ]
                .contains(&name.as_str()),
                "new capability {name}: add it to the Notepad++ plugin and to FEATURES"
            );
        }
    }

    #[test]
    fn the_vhdl_only_commands_are_commands_the_readme_names() {
        // A Windows checkout may hold the README with CRLF line ends.
        let readme = include_str!("../README.md").replace("\r\n", "\n");
        // The paragraph on which language a buffer is taken for.
        let paragraph = readme
            .split("\n\n")
            .find(|p| p.starts_with("A file is VHDL when"))
            .expect("the paragraph on languages")
            .replace('\n', " ");
        for (command, why) in VHDL_ONLY {
            assert!(!why.is_empty(), "{command}");
            assert!(
                FEATURES.iter().any(|(_, c)| c.contains(command)),
                "{command} is not a command of FEATURES"
            );
            assert!(
                crate::menu::NAMES.contains(command),
                "{command} is not in the menu"
            );
            assert!(
                paragraph.contains(&format!("**{command}**")),
                "the README does not say that {command} is for VHDL only"
            );
        }
        // And it names no other command as for VHDL only.
        let (_, only) = paragraph
            .split_once("for VHDL only:")
            .expect("the list of VHDL-only commands");
        let named = only.matches("**").count() / 2;
        assert_eq!(named, VHDL_ONLY.len(), "{only}");
    }

    #[test]
    fn every_command_is_documented() {
        let readme = include_str!("../README.md");
        let documented: Vec<&str> = readme
            .lines()
            .filter_map(|line| line.strip_prefix("| ")?.split(" |").next())
            .flat_map(|cell| cell.split(", "))
            .collect();
        for (feature, commands) in FEATURES {
            assert!(!commands.is_empty(), "{feature}");
            for command in *commands {
                assert!(
                    documented.contains(command),
                    "{command} ({feature}) is not in the README's commands"
                );
            }
        }
    }
}
