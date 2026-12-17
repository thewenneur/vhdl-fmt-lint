//! The server over an in-memory connection, driven like an editor would.

use std::path::Path;
use std::thread;

use lsp_server::{Connection, Message, Notification, Request, RequestId};
use serde_json::{Value, json};

struct Client {
    connection: Connection,
    server: Option<thread::JoinHandle<()>>,
    next_id: i32,
    /// Notifications received while waiting for responses.
    notifications: Vec<Notification>,
}

impl Client {
    fn start(root: &Path) -> Client {
        Client::start_with(root, Value::Null)
    }

    /// Starts the server with the editor settings `options`.
    fn start_with(root: &Path, options: Value) -> Client {
        let (server, connection) = Connection::memory();
        let handle = thread::spawn(move || vfl_lsp::run(&server).unwrap());
        let mut client = Client {
            connection,
            server: Some(handle),
            next_id: 0,
            notifications: Vec::new(),
        };
        let root = url(root);
        client.request(
            "initialize",
            json!({
                "capabilities": {},
                "rootUri": root,
                "processId": null,
                "initializationOptions": options,
            }),
        );
        client.notify("initialized", json!({}));
        client
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let r = self.response(method, params);
        assert!(r.error.is_none(), "{method}: {:?}", r.error);
        r.result.unwrap_or(Value::Null)
    }

    /// The error message of a request that fails.
    fn request_error(&mut self, method: &str, params: Value) -> String {
        let r = self.response(method, params);
        r.error.expect("the request succeeded").message
    }

    fn response(&mut self, method: &str, params: Value) -> lsp_server::Response {
        self.next_id += 1;
        let id = RequestId::from(self.next_id);
        self.connection
            .sender
            .send(Message::Request(Request::new(
                id.clone(),
                method.into(),
                params,
            )))
            .unwrap();
        loop {
            match self.connection.receiver.recv().unwrap() {
                Message::Response(r) if r.id == id => return r,
                Message::Notification(n) => self.notifications.push(n),
                _ => {}
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.connection
            .sender
            .send(Message::Notification(Notification::new(
                method.into(),
                params,
            )))
            .unwrap();
    }

    /// The latest diagnostics published for `uri`.
    fn diagnostics(&mut self, uri: &str) -> Vec<Value> {
        // A request round-trip makes sure earlier notifications arrived.
        self.request("workspace/symbol", json!({ "query": "" }));
        self.notifications
            .iter()
            .rev()
            .find(|n| n.method == "textDocument/publishDiagnostics" && n.params["uri"] == uri)
            .map(|n| n.params["diagnostics"].as_array().unwrap().clone())
            .unwrap_or_default()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        self.server.take().unwrap().join().unwrap();
    }
}

/// The format defaults before block alignment, which the expected texts
/// below are laid out with.
const LEGACY_FORMAT: &str =
    "[format]\nindent = 2\n[format.align]\nscope = \"contiguous\"\nsemicolon = false\n";

fn url(path: &Path) -> String {
    lsp_types::Url::from_file_path(path).unwrap().to_string()
}

const PKG: &str = "package pkg is\n  constant width : natural := 8;\nend package;\n";
const TOP: &str = "use work.pkg.all;\n\
entity top is\n  port (d : out bit_vector(width - 1 downto 0));\nend entity top;\n\
architecture rtl of top is\nbegin\n  d <= (others => '0');\nend architecture;\n";

fn setup() -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("pkg.vhd"), PKG).unwrap();
    std::fs::write(dir.path().join("top.vhd"), TOP).unwrap();
    let pkg = url(&dir.path().join("pkg.vhd"));
    let top = url(&dir.path().join("top.vhd"));
    (dir, pkg, top)
}

fn at(uri: &str, line: u32, character: u32) -> Value {
    json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": character } })
}

#[test]
fn navigation_across_files() {
    let (dir, pkg, top) = setup();
    let mut client = Client::start(dir.path());

    // `width` in top.vhd, line 2.
    let definition = client.request("textDocument/definition", at(&top, 2, 29));
    assert_eq!(definition[0]["uri"], pkg);
    assert_eq!(
        definition[0]["range"]["start"],
        json!({ "line": 1, "character": 11 })
    );

    let hover = client.request("textDocument/hover", at(&top, 2, 29));
    let text = hover["contents"]["value"].as_str().unwrap();
    assert!(text.starts_with("constant `width` in `work.pkg`"), "{text}");
    assert!(text.contains("constant width : natural := 8;"), "{text}");

    let mut references = at(&pkg, 1, 13);
    references["context"] = json!({ "includeDeclaration": true });
    let references = client.request("textDocument/references", references);
    assert_eq!(references.as_array().unwrap().len(), 2, "{references}");

    let mut rename = at(&pkg, 1, 13);
    rename["newName"] = json!("data_width");
    let edit = client.request("textDocument/rename", rename);
    assert_eq!(edit["changes"][&pkg].as_array().unwrap().len(), 1);
    assert_eq!(edit["changes"][&top][0]["newText"], "data_width");

    // The entity name and its end label.
    let mut rename = at(&top, 1, 8);
    rename["newName"] = json!("chip");
    let edit = client.request("textDocument/rename", rename);
    assert_eq!(edit["changes"][&top].as_array().unwrap().len(), 3, "{edit}");

    let symbols = client.request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": top } }),
    );
    assert_eq!(symbols[0]["name"], "top");
    assert_eq!(symbols[0]["children"][0]["name"], "d");
    let symbols = client.request("workspace/symbol", json!({ "query": "wid" }));
    assert_eq!(symbols[0]["name"], "width");

    let completion = client.request("textDocument/completion", at(&top, 6, 2));
    let labels: Vec<&str> = completion
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    for wanted in ["d", "width", "natural", "top", "process"] {
        assert!(labels.contains(&wanted), "{wanted} missing from {labels:?}");
    }
}

#[test]
fn edits_update_diagnostics_and_fixes() {
    let (dir, _, top) = setup();
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[lint.rules]\n\"style/trailing-whitespace\" = \"warn\"\n",
    )
    .unwrap();
    let mut client = Client::start(dir.path());
    assert!(client.diagnostics(&top).is_empty());

    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": top, "languageId": "vhdl", "version": 1, "text": TOP } }),
    );
    // Replace `'0'` with a name that does not exist, and add trailing spaces.
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": top, "version": 2 },
            "contentChanges": [
                { "range": { "start": { "line": 6, "character": 18 }, "end": { "line": 6, "character": 21 } }, "text": "nope" },
                { "range": { "start": { "line": 5, "character": 5 }, "end": { "line": 5, "character": 5 } }, "text": "  " }
            ]
        }),
    );
    let diagnostics = client.diagnostics(&top);
    let codes: Vec<&str> = diagnostics
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        ["style/trailing-whitespace", "sema/unresolved-name"],
        "{diagnostics:?}"
    );

    let actions = client.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": top },
            "range": { "start": { "line": 5, "character": 0 }, "end": { "line": 5, "character": 7 } },
            "context": { "diagnostics": [] }
        }),
    );
    assert_eq!(actions[0]["title"], "Remove trailing whitespace");
    assert_eq!(
        actions[0]["edit"]["changes"][&top][0]["range"]["start"],
        json!({ "line": 5, "character": 5 })
    );

    let formatting = client.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": top }, "options": { "tabSize": 2, "insertSpaces": true } }),
    );
    assert!(!formatting.as_array().unwrap().is_empty(), "{formatting}");

    // Closing the document goes back to the file on disk.
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": top } }),
    );
    assert!(client.diagnostics(&top).is_empty());
}

const TYPES_PKG: &str = "\
package types is
  type pair_t is record
    lo : integer;
    hi : bit_vector(7 downto 0);
  end record;
  type outer_t is record
    inner : pair_t;
    flag : boolean;
  end record;
  type outer_array is array (natural range <>) of outer_t;
  subtype byte is bit_vector(7 downto 0);
  type counter_t is protected
    procedure add(n : integer);
    impure function get return integer;
  end protected;
  function scale(x : integer; factor : integer := 2) return integer;
  function scale(x : real) return real;
end package;
package body types is
  type counter_t is protected body
    variable count : integer := 0;
    procedure add(n : integer) is begin count := count + n; end procedure;
    impure function get return integer is begin return count; end function;
  end protected body;
  function scale(x : integer; factor : integer := 2) return integer is
  begin return x * factor; end function;
  function scale(x : real) return real is begin return x * 2.0; end function;
end package body;
";

const TYPES_USE: &str = "\
use work.types.all;
entity leaf is
  port (a : in bit; y : out bit);
end entity;
architecture rtl of leaf is begin y <= a; end architecture;
use work.types.all;
entity user is end entity;
architecture rtl of user is
  signal o : outer_t;
  signal list : outer_array(0 to 3);
  signal b : byte;
  shared variable c : counter_t;
  signal s1, s2 : bit; type mode_t is (idle, run); signal m : mode_t;
begin
  process
    variable v : integer;
  begin
    v := o.inner.lo + list(0).inner.lo;
    v := scale(v, 3);
    c.add(1);
    wait;
  end process;
  u : entity work.leaf port map (a => s1, y => s2);
end architecture;
";

#[test]
fn range_and_on_type_formatting() {
    let (dir, _, top) = setup();
    let mut client = Client::start(dir.path());
    let text = "use work.pkg.all;\nentity top is\nend entity top;\narchitecture rtl of top is\n\
        signal a,b:bit;\nbegin\na<=b;\n\n    b   <=   a;\nend architecture;\n";
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": top, "languageId": "vhdl", "version": 1, "text": text } }),
    );
    let edits = client.request(
        "textDocument/rangeFormatting",
        json!({
            "textDocument": { "uri": top },
            "range": { "start": { "line": 8, "character": 0 }, "end": { "line": 8, "character": 3 } },
            "options": { "tabSize": 2, "insertSpaces": true }
        }),
    );
    assert_eq!(
        edits,
        json!([{
            "range": { "start": { "line": 8, "character": 0 }, "end": { "line": 8, "character": 15 } },
            "newText": "  b <= a;"
        }])
    );

    // A `;` just typed formats its line.
    let typed = client.request(
        "textDocument/onTypeFormatting",
        json!({
            "textDocument": { "uri": top },
            "position": { "line": 6, "character": 5 },
            "ch": ";",
            "options": { "tabSize": 2, "insertSpaces": true }
        }),
    );
    assert_eq!(typed[0]["newText"], "  a <= b;", "{typed}");

    // A new line formats the line above it and leaves the new one alone.
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": top, "version": 2 },
            "contentChanges": [
                { "range": { "start": { "line": 4, "character": 15 }, "end": { "line": 4, "character": 15 } }, "text": "\n  " }
            ]
        }),
    );
    let typed = client.request(
        "textDocument/onTypeFormatting",
        json!({
            "textDocument": { "uri": top },
            "position": { "line": 5, "character": 2 },
            "ch": "\n",
            "options": { "tabSize": 2, "insertSpaces": true }
        }),
    );
    assert_eq!(
        typed,
        json!([{
            "range": { "start": { "line": 4, "character": 0 }, "end": { "line": 4, "character": 15 } },
            "newText": "  signal a, b : bit;"
        }])
    );
}

fn types_setup() -> (tempfile::TempDir, Client, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("types.vhd"), TYPES_PKG).unwrap();
    std::fs::write(dir.path().join("user.vhd"), TYPES_USE).unwrap();
    let client = Client::start(dir.path());
    let user = url(&dir.path().join("user.vhd"));
    (dir, client, user)
}

fn hover_text(client: &mut Client, uri: &str, line: u32, character: u32) -> String {
    let hover = client.request("textDocument/hover", at(uri, line, character));
    hover["contents"]["value"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn labels(completion: &Value) -> Vec<String> {
    completion
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn hover_shows_types() {
    let (_dir, mut client, user) = types_setup();
    // The signal `o`, its record type and elements.
    let text = hover_text(&mut client, &user, 17, 10);
    assert!(text.contains("type `outer_t`"), "{text}");
    assert!(text.contains("`inner` : `pair_t`"), "{text}");
    // A subtype shows its base type.
    let text = hover_text(&mut client, &user, 10, 9);
    assert!(text.contains("`byte` (subtype of `bit_vector`)"), "{text}");
    // A standard enumeration hides its literals; a user one lists them.
    let text = hover_text(&mut client, &user, 12, 9);
    assert!(text.contains("type `bit`"), "{text}");
    assert!(!text.contains("enumeration"), "{text}");
    let text = hover_text(&mut client, &user, 12, 58);
    assert!(text.contains("enumeration: idle, run"), "{text}");
    // Record elements, through an element and an indexed array.
    let text = hover_text(&mut client, &user, 17, 17);
    assert!(text.contains("element `lo` of `pair_t`"), "{text}");
    assert!(text.contains("type `integer`"), "{text}");
    let text = hover_text(&mut client, &user, 17, 31);
    assert!(text.contains("element `inner` of `outer_t`"), "{text}");
    // The overload a call resolves to.
    let text = hover_text(&mut client, &user, 18, 10);
    assert!(text.contains("returns `integer`"), "{text}");
    assert!(!text.contains("real"), "{text}");
}

#[test]
fn completion_of_elements_and_methods() {
    let (_dir, mut client, user) = types_setup();
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": user, "languageId": "vhdl", "version": 1, "text": TYPES_USE } }),
    );
    let complete = |client: &mut Client, version: i32, text: &str, character: u32| {
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": user, "version": version },
                "contentChanges": [
                    { "range": { "start": { "line": 20, "character": 4 }, "end": { "line": 20, "character": 9 } }, "text": text }
                ]
            }),
        );
        let completion = client.request("textDocument/completion", at(&user, 20, character));
        // Undo the edit.
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": user, "version": version + 1 },
                "contentChanges": [
                    { "range": { "start": { "line": 20, "character": 4 }, "end": { "line": 20, "character": 4 + text.len() as u32 } }, "text": "wait;" }
                ]
            }),
        );
        labels(&completion)
    };
    assert_eq!(complete(&mut client, 2, "o.", 6), ["inner", "flag"]);
    assert_eq!(complete(&mut client, 4, "o.inner.", 12), ["lo", "hi"]);
    assert_eq!(complete(&mut client, 6, "list(1).", 12), ["inner", "flag"]);
    assert_eq!(complete(&mut client, 8, "c.", 6), ["add", "get"]);
}

#[test]
fn signature_help_for_calls_and_maps() {
    let (_dir, mut client, user) = types_setup();
    let help = client.request("textDocument/signatureHelp", at(&user, 18, 18));
    let signatures = help["signatures"].as_array().unwrap();
    assert_eq!(signatures.len(), 1, "{help}");
    assert_eq!(
        signatures[0]["label"],
        "function scale(x : in integer; factor : in integer := 2) return integer"
    );
    assert_eq!(help["activeParameter"], 1);

    // A port map, named association.
    let help = client.request("textDocument/signatureHelp", at(&user, 22, 45));
    assert_eq!(
        help["signatures"][0]["label"],
        "entity leaf port map (a : in bit; y : out bit)"
    );
    assert_eq!(help["activeParameter"], 1, "{help}");

    // A call being typed.
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": user, "languageId": "vhdl", "version": 1, "text": TYPES_USE } }),
    );
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": user, "version": 2 },
            "contentChanges": [
                { "range": { "start": { "line": 20, "character": 4 }, "end": { "line": 20, "character": 9 } }, "text": "v := scale(v, " }
            ]
        }),
    );
    let help = client.request("textDocument/signatureHelp", at(&user, 20, 18));
    let signatures = help["signatures"].as_array().unwrap();
    assert_eq!(help["activeParameter"], 1, "{help}");
    assert!(
        signatures[help["activeSignature"].as_u64().unwrap() as usize]["label"]
            .as_str()
            .unwrap()
            .contains("factor"),
        "{help}"
    );

    // No argument yet: the overload the assignment target selects.
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": user, "version": 3 },
            "contentChanges": [
                { "range": { "start": { "line": 20, "character": 15 }, "end": { "line": 20, "character": 18 } }, "text": "" }
            ]
        }),
    );
    let help = client.request("textDocument/signatureHelp", at(&user, 20, 15));
    assert_eq!(help["signatures"].as_array().unwrap().len(), 1, "{help}");
    assert_eq!(help["activeParameter"], 0, "{help}");

    // Protected type methods.
    let help = client.request("textDocument/signatureHelp", at(&user, 19, 10));
    assert_eq!(
        help["signatures"][0]["label"],
        "procedure add(n : in integer)"
    );
}

/// Decodes semantic tokens into `(line, column, length, type, modifiers)`.
fn decode(data: &Value) -> Vec<[u64; 5]> {
    let ints: Vec<u64> = data
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    let (mut line, mut column) = (0, 0);
    ints.chunks(5)
        .map(|t| {
            line += t[0];
            column = if t[0] == 0 { column + t[1] } else { t[1] };
            [line, column, t[2], t[3], t[4]]
        })
        .collect()
}

#[test]
fn semantic_tokens_full_delta_and_range() {
    let (dir, _pkg, top) = setup();
    let mut client = Client::start(dir.path());
    let doc = json!({ "textDocument": { "uri": top } });

    let full = client.request("textDocument/semanticTokens/full", doc.clone());
    let tokens = decode(&full["data"]);
    // `width` in the port's range, a constant (type 12) of package `pkg`.
    let width = tokens
        .iter()
        .find(|t| t[0] == 2 && t[3] == 12)
        .expect("constant token");
    assert_eq!(width[1..3], [27, 5]);
    // `d`, an out port (type 11) being assigned: modification, out.
    let d = tokens.iter().find(|t| t[0] == 6).expect("port token");
    assert_eq!(d[1..4], [2, 1, 11]);
    assert_eq!(d[4], 1 << 3 | 1 << 5);

    // An edit that adds a signal: the delta is applied to the old tokens.
    let text = TOP.replace("is\nbegin", "is\n  signal s : bit;\nbegin");
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": top, "languageId": "vhdl", "version": 1, "text": text } }),
    );
    let delta = client.request(
        "textDocument/semanticTokens/full/delta",
        json!({ "textDocument": { "uri": top }, "previousResultId": full["resultId"] }),
    );
    let mut data: Vec<Value> = full["data"].as_array().unwrap().clone();
    for edit in delta["edits"].as_array().unwrap() {
        let start = edit["start"].as_u64().unwrap() as usize;
        let count = edit["deleteCount"].as_u64().unwrap() as usize;
        let new = edit["data"].as_array().cloned().unwrap_or_default();
        data.splice(start..start + count, new);
    }
    let whole = client.request("textDocument/semanticTokens/full", doc.clone());
    assert_eq!(Value::Array(data), whole["data"]);
    assert!(
        decode(&whole["data"])
            .iter()
            .any(|t| t[0] == 5 && t[3] == 10)
    );

    // A range gets only the tokens in it.
    let range = client.request(
        "textDocument/semanticTokens/range",
        json!({ "textDocument": { "uri": top }, "range": {
            "start": { "line": 5, "character": 0 }, "end": { "line": 6, "character": 0 } } }),
    );
    let lines: Vec<u64> = decode(&range["data"]).iter().map(|t| t[0]).collect();
    assert_eq!(lines, [5, 5]);
}

#[test]
fn code_generation_from_entities() {
    let (dir, _pkg, top) = setup();
    let mut client = Client::start(dir.path());

    let entities = client.request("vfl/entities", json!({}));
    assert_eq!(entities[0]["library"], "work");
    assert_eq!(entities[0]["name"], "top");

    let instance = client.request(
        "vfl/generate",
        json!({ "kind": "instance", "entity": "top" }),
    );
    assert_eq!(
        instance["text"],
        "u_top : entity work.top\n  port map (\n    d => d\n  );\n"
    );
    assert!(instance.get("path").is_none());
    let component = client.request(
        "vfl/generate",
        json!({ "kind": "component", "entity": "work.top" }),
    );
    assert!(
        component["text"]
            .as_str()
            .unwrap()
            .starts_with("component top is\n")
    );

    let testbench = client.request(
        "vfl/generate",
        json!({ "kind": "testbench", "entity": "top" }),
    );
    let tb_path = dir.path().join("top_tb.vhd");
    assert_eq!(testbench["path"], tb_path.to_str().unwrap());
    let text = testbench["text"].as_str().unwrap();
    assert!(text.contains("use work.pkg.all;"), "{text}");
    assert!(
        text.contains("signal d : bit_vector(width - 1 downto 0);"),
        "{text}"
    );

    // On the entity: a code action creates the testbench file.
    let actions = client.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": top },
            "range": { "start": { "line": 1, "character": 8 }, "end": { "line": 1, "character": 8 } },
            "context": { "diagnostics": [] }
        }),
    );
    let action = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "refactor.generate.testbench")
        .unwrap_or_else(|| panic!("no testbench action in {actions}"));
    assert_eq!(
        action["title"],
        "Generate testbench for `top` in top_tb.vhd"
    );
    // The edit is computed only when the action is chosen.
    assert!(action.get("edit").is_none(), "{action}");
    let action = client.request("codeAction/resolve", action.clone());
    let changes = &action["edit"]["documentChanges"];
    assert_eq!(changes[0]["kind"], "create");
    assert_eq!(changes[0]["uri"], url(&tb_path));
    assert_eq!(changes[1]["edits"][0]["newText"], text);

    // Not elsewhere, and not once the file exists.
    let actions_at = |client: &mut Client, line: u32| {
        client
            .request(
                "textDocument/codeAction",
                json!({
                    "textDocument": { "uri": top },
                    "range": { "start": { "line": line, "character": 2 }, "end": { "line": line, "character": 2 } },
                    "context": { "diagnostics": [] }
                }),
            )
            .to_string()
    };
    assert!(!actions_at(&mut client, 6).contains("testbench"));
    std::fs::write(&tb_path, text).unwrap();
    assert!(!actions_at(&mut client, 1).contains("testbench"));

    let missing = client.request_error(
        "vfl/generate",
        json!({ "kind": "testbench", "entity": "nope" }),
    );
    assert!(missing.contains("no entity `nope`"), "{missing}");
}

const REFACTOR_PKG: &str = "\
package shapes is
  type point_t is record
    x : integer;
    y : integer;
  end record;
  function area(w : integer; h : integer) return integer;
  function area(side : integer) return integer;
end package shapes;
package body shapes is
  function area(w : integer; h : integer) return integer is
  begin
    return w * h;
  end function area;
  function area(side : integer) return integer is
  begin
    return side * side;
  end function area;
end package body shapes;
";

const REFACTOR_LEAF: &str = "\
entity leaf is
  generic (width : natural := 1);
  port (clk : in bit; q : out bit);
end entity leaf;
architecture rtl of leaf is
begin
  q <= clk;
end architecture rtl;
";

const REFACTOR_TOP: &str = "\
use work.shapes.all;
entity top is
  port (clk : in bit; o1, o2 : out bit);
end entity top;
architecture rtl of top is
  component leaf is
    generic (width : natural := 1);
    port (clk : in bit; q : out bit);
  end component;
  signal p : point_t := (x => 0, y => 0);
  signal n : integer;
begin
  u1 : entity work.leaf generic map (width => 2) port map (clk => clk, q => o1);
  u2 : leaf port map (clk => clk, q => o2);
  process (clk)
  begin
    p.x <= area(p.y, 2);
    n <= area(3);
  end process;
end architecture rtl;
";

/// The text of `original` with the edits of `edit` for `uri` applied.
fn apply(original: &str, edit: &Value, uri: &str) -> String {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(original.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let offset = |p: &Value| {
        starts[p["line"].as_u64().unwrap() as usize] + p["character"].as_u64().unwrap() as usize
    };
    let mut edits: Vec<(usize, usize, String)> = edit["changes"][uri]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|e| {
            (
                offset(&e["range"]["start"]),
                offset(&e["range"]["end"]),
                e["newText"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut text = original.to_owned();
    for (start, end, new) in edits {
        text.replace_range(start..end, &new);
    }
    text
}

/// The position of the `nth` occurrence of `needle` in `text`, plus `delta`.
fn find(uri: &str, text: &str, needle: &str, nth: usize, delta: usize) -> Value {
    let offset = text.match_indices(needle).nth(nth).unwrap().0 + delta;
    let line = text[..offset].matches('\n').count() as u32;
    let character = (offset - text[..offset].rfind('\n').map_or(0, |i| i + 1)) as u32;
    at(uri, line, character)
}

fn refactor_setup(config: &str) -> (tempfile::TempDir, Client, [String; 3]) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    std::fs::write(dir.path().join("shapes.vhd"), REFACTOR_PKG).unwrap();
    std::fs::write(dir.path().join("leaf.vhd"), REFACTOR_LEAF).unwrap();
    std::fs::write(dir.path().join("top.vhd"), REFACTOR_TOP).unwrap();
    let client = Client::start(dir.path());
    let uris = ["shapes.vhd", "leaf.vhd", "top.vhd"].map(|f| url(&dir.path().join(f)));
    (dir, client, uris)
}

fn rename(client: &mut Client, position: Value, new_name: &str) -> Value {
    let mut params = position;
    params["newName"] = json!(new_name);
    client.request("textDocument/rename", params)
}

#[test]
fn rename_covers_bodies_components_and_elements() {
    let (_dir, mut client, [pkg, leaf, top]) = refactor_setup(LEGACY_FORMAT);

    // A subprogram: its declaration, its body, the body's end label and
    // the calls of that overload only.
    let edit = rename(
        &mut client,
        find(&pkg, REFACTOR_PKG, "area", 0, 0),
        "surface",
    );
    let renamed = apply(REFACTOR_PKG, &edit, &pkg);
    assert_eq!(renamed.matches("surface").count(), 3, "{renamed}");
    assert_eq!(
        renamed.matches("function area(side").count(),
        2,
        "{renamed}"
    );
    let renamed = apply(REFACTOR_TOP, &edit, &top);
    assert!(renamed.contains("p.x <= surface(p.y, 2);"), "{renamed}");
    assert!(renamed.contains("n <= area(3);"), "{renamed}");

    // The same from the body.
    let edit = rename(
        &mut client,
        find(&pkg, REFACTOR_PKG, "area", 4, 0),
        "square",
    );
    let renamed = apply(REFACTOR_PKG, &edit, &pkg);
    assert!(renamed.contains("function square(side : integer) return integer;"));
    assert!(renamed.contains("end function square;"), "{renamed}");
    assert!(apply(REFACTOR_TOP, &edit, &top).contains("n <= square(3);"));

    // A package: its body and both end labels.
    let edit = rename(
        &mut client,
        find(&pkg, REFACTOR_PKG, "shapes", 0, 0),
        "geometry",
    );
    let renamed = apply(REFACTOR_PKG, &edit, &pkg);
    assert_eq!(renamed.matches("geometry").count(), 4, "{renamed}");
    assert!(apply(REFACTOR_TOP, &edit, &top).starts_with("use work.geometry.all;"));

    // An entity's port: the component named after it and both port maps.
    let edit = rename(
        &mut client,
        find(&leaf, REFACTOR_LEAF, "clk", 0, 0),
        "clock",
    );
    assert!(apply(REFACTOR_LEAF, &edit, &leaf).contains("q <= clock;"));
    let renamed = apply(REFACTOR_TOP, &edit, &top);
    assert!(
        renamed.contains("port (clock : in bit; q : out bit);"),
        "{renamed}"
    );
    assert!(
        renamed.contains("port map (clock => clk, q => o1)"),
        "{renamed}"
    );
    assert!(
        renamed.contains("port map (clock => clk, q => o2)"),
        "{renamed}"
    );
    assert!(renamed.contains("port (clk : in bit; o1"), "{renamed}");

    // The entity itself: the component and its instantiation too.
    let edit = rename(&mut client, find(&top, REFACTOR_TOP, "leaf", 0, 0), "cell");
    assert!(apply(REFACTOR_LEAF, &edit, &leaf).contains("architecture rtl of cell is"));
    let renamed = apply(REFACTOR_TOP, &edit, &top);
    assert_eq!(renamed.matches("cell").count(), 3, "{renamed}");

    // A record element: its declaration, selected names and aggregates.
    let edit = rename(&mut client, find(&top, REFACTOR_TOP, "x =>", 0, 0), "col");
    assert!(apply(REFACTOR_PKG, &edit, &pkg).contains("    col : integer;"));
    let renamed = apply(REFACTOR_TOP, &edit, &top);
    assert!(renamed.contains("(col => 0, y => 0)"), "{renamed}");
    assert!(renamed.contains("p.col <= area(p.y, 2);"), "{renamed}");
    let mut references = find(&pkg, REFACTOR_PKG, "y :", 0, 0);
    references["context"] = json!({ "includeDeclaration": true });
    let references = client.request("textDocument/references", references);
    assert_eq!(references.as_array().unwrap().len(), 3, "{references}");
    let definition = client.request(
        "textDocument/definition",
        find(&top, REFACTOR_TOP, "p.y", 0, 2),
    );
    assert_eq!(definition[0]["uri"], pkg);

    // Names that would clash.
    let mut params = find(&top, REFACTOR_TOP, "n :", 0, 0);
    params["newName"] = json!("p");
    let error = client.request_error("textDocument/rename", params.clone());
    assert!(
        error.contains("signal `p` is already visible there"),
        "{error}"
    );
    params["newName"] = json!("o1");
    let error = client.request_error("textDocument/rename", params.clone());
    assert!(error.contains("port `o1`"), "{error}");
    params["newName"] = json!("process");
    let error = client.request_error("textDocument/rename", params.clone());
    assert!(error.contains("reserved word"), "{error}");
    let mut params = find(&pkg, REFACTOR_PKG, "x :", 0, 0);
    params["newName"] = json!("y");
    let error = client.request_error("textDocument/rename", params);
    assert!(
        error.contains("already has an element named `y`"),
        "{error}"
    );
}

const FIXES_TOP: &str = "\
library ieee;
use ieee.std_logic_1164.all;
use ieee.std_logic_arith.all;
entity top is
  port (clk : in std_logic; o : out std_logic);
end entity top;
architecture rtl of top is
\tsignal sDone : std_logic;
  signal unused_a, unused_b : std_logic;
  constant c_pi : real := math_pi;
begin
  u : entity work.leaf port map (clk, o);
end architecture rtl;
";

/// The quick fixes offered for the problems on `line`.
fn quick_fixes(client: &mut Client, uri: &str, line: u32) -> Vec<Value> {
    client
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri },
                "range": { "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 80 } },
                "context": { "diagnostics": [], "only": ["quickfix"] }
            }),
        )
        .as_array()
        .unwrap()
        .clone()
}

fn fix<'a>(fixes: &'a [Value], title: &str) -> &'a Value {
    fixes
        .iter()
        .find(|f| f["title"] == title)
        .unwrap_or_else(|| panic!("no fix `{title}` in {fixes:#?}"))
}

#[test]
fn quick_fixes_for_rules() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        format!("{LEGACY_FORMAT}[lint]\npreset = \"strict\"\n[lint.rules]\n\"naming/signal\" = {{ level = \"warn\", prefix = \"s_\", case = \"snake\" }}\n"),
    )
    .unwrap();
    std::fs::write(dir.path().join("leaf.vhd"), REFACTOR_LEAF).unwrap();
    std::fs::write(dir.path().join("top.vhd"), FIXES_TOP).unwrap();
    let top = url(&dir.path().join("top.vhd"));
    let mut client = Client::start(dir.path());

    let fixes = quick_fixes(&mut client, &top, 2);
    let arith = fix(
        &fixes,
        "Use `ieee.numeric_std` instead (may change behavior)",
    );
    assert!(apply(FIXES_TOP, &arith["edit"], &top).contains("use ieee.numeric_std.all;"));
    let ignore = fix(&fixes, "Ignore `style/no-std-logic-arith` on this line");
    assert!(
        apply(FIXES_TOP, &ignore["edit"], &top)
            .contains("use ieee.std_logic_arith.all;  -- vfl-ignore style/no-std-logic-arith\n")
    );
    let ignore = fix(&fixes, "Ignore `style/no-std-logic-arith` in this file");
    assert!(
        apply(FIXES_TOP, &ignore["edit"], &top)
            .starts_with("-- vfl-ignore-file style/no-std-logic-arith\nlibrary ieee;")
    );

    // A tab, and a name against the convention: renamed everywhere.
    let fixes = quick_fixes(&mut client, &top, 7);
    let tabs = fix(&fixes, "Indent with spaces");
    assert!(apply(FIXES_TOP, &tabs["edit"], &top).contains("\n  signal sDone"));
    let rename = fix(&fixes, "Rename `sDone` to `s_s_done` everywhere");
    assert_eq!(rename["isPreferred"], true);
    // Worked out when chosen.
    assert!(rename.get("edit").is_none(), "{rename}");
    let rename = client.request("codeAction/resolve", rename.clone());
    assert!(apply(FIXES_TOP, &rename["edit"], &top).contains("signal s_s_done : std_logic;"));

    // Unused signals declared together.
    let fixes = quick_fixes(&mut client, &top, 8);
    let remove = fix(
        &fixes,
        "Remove the unused signal `unused_a` (may change behavior)",
    );
    assert!(apply(FIXES_TOP, &remove["edit"], &top).contains("  signal unused_b : std_logic;\n"));

    // `math_pi` is declared in `ieee.math_real`.
    let fixes = quick_fixes(&mut client, &top, 9);
    let import = fix(&fixes, "Add `use ieee.math_real.all;`");
    assert!(
        apply(FIXES_TOP, &import["edit"], &top)
            .contains("end entity top;\nuse ieee.math_real.all;\narchitecture rtl of top is")
    );

    // Positional associations get their formals.
    let fixes = quick_fixes(&mut client, &top, 11);
    let named = fix(&fixes, "Name the formals");
    assert!(apply(FIXES_TOP, &named["edit"], &top).contains("port map (clk => clk, q => o);"));
}

const VERILOG_FIFO: &str = "// A small FIFO.
module fifo #(parameter int DEPTH = 4) (
  input  logic       clk,
  input  logic [7:0] din,
  output logic [7:0] dout
);
endmodule
";

const VHDL_TOP: &str = "library ieee;
use ieee.std_logic_1164.all;
entity top is
  port (clk : in std_logic; q : out std_logic_vector(7 downto 0));
end entity;
architecture rtl of top is
begin
  u_fifo : entity work.fifo
    generic map (DEPTH => 8)
    port map (clk => clk, din => x\"00\", dout => q, full => open);
end architecture;
";

#[test]
fn verilog_modules_across_languages() {
    let dir = tempfile::tempdir().unwrap();
    // Names only, the default: VHDL resolves the module, nothing else is
    // done with it.
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("fifo.sv"), VERILOG_FIFO).unwrap();
    std::fs::write(dir.path().join("top.vhd"), VHDL_TOP).unwrap();
    let fifo = url(&dir.path().join("fifo.sv"));
    let top = url(&dir.path().join("top.vhd"));
    let mut client = Client::start(dir.path());

    let messages = |client: &mut Client| -> Vec<String> {
        client
            .diagnostics(&top)
            .iter()
            .map(|d| d["message"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(messages(&mut client), ["module `fifo` has no port `full`"]);

    // The module, a parameter and a port, from the VHDL instance.
    let definition = client.request(
        "textDocument/definition",
        find(&top, VHDL_TOP, "work.fifo", 0, 6),
    );
    assert_eq!(definition[0]["uri"], fifo);
    assert_eq!(
        definition[0]["range"]["start"],
        json!({ "line": 1, "character": 7 })
    );
    let definition = client.request("textDocument/definition", find(&top, VHDL_TOP, "din", 0, 1));
    assert_eq!(
        definition[0]["range"]["start"],
        json!({ "line": 3, "character": 21 })
    );
    let position = find(&top, VHDL_TOP, "work.fifo", 0, 6);
    let text = hover_text(
        &mut client,
        &top,
        position["position"]["line"].as_u64().unwrap() as u32,
        position["position"]["character"].as_u64().unwrap() as u32,
    );
    assert!(
        text.starts_with("module `fifo` in library `work`"),
        "{text}"
    );
    assert!(text.contains("```systemverilog\nmodule fifo #("), "{text}");
    assert!(text.contains("output logic [7:0] dout\n);"), "{text}");
    let position = find(&top, VHDL_TOP, "din", 0, 1);
    let text = hover_text(
        &mut client,
        &top,
        position["position"]["line"].as_u64().unwrap() as u32,
        position["position"]["character"].as_u64().unwrap() as u32,
    );
    assert!(text.starts_with("port `din` in `work.fifo`"), "{text}");
    assert!(text.contains("input logic [7:0] din"), "{text}");
    let position = find(&top, VHDL_TOP, "DEPTH", 0, 1);
    let text = hover_text(
        &mut client,
        &top,
        position["position"]["line"].as_u64().unwrap() as u32,
        position["position"]["character"].as_u64().unwrap() as u32,
    );
    assert!(text.contains("parameter int DEPTH = 4"), "{text}");

    // Renaming a port of the module would have to change the Verilog
    // file, which nothing does in this mode.
    let mut params = find(&top, VHDL_TOP, "din", 0, 1);
    params["newName"] = json!("data_in");
    let error = client.request_error("textDocument/rename", params);
    assert_eq!(
        error,
        "`din` is declared in a Verilog file, which renaming does not change"
    );

    // The module gains the port: the error goes away.
    std::fs::write(
        dir.path().join("fifo.sv"),
        VERILOG_FIFO.replace("dout\n", "dout,\n  output logic full\n"),
    )
    .unwrap();
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": fifo, "type": 2 }] }),
    );
    assert_eq!(messages(&mut client), Vec::<String>::new());
}

#[test]
fn code_generation_from_modules() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        format!("{LEGACY_FORMAT}[verilog]\nmode = \"full\"\n"),
    )
    .unwrap();
    std::fs::write(dir.path().join("fifo.sv"), VERILOG_FIFO).unwrap();
    std::fs::write(dir.path().join("top.vhd"), VHDL_TOP).unwrap();
    let fifo = url(&dir.path().join("fifo.sv"));
    let mut client = Client::start(dir.path());

    // Modules are listed with the entities.
    let entities = client.request("vfl/entities", json!({}));
    let listed: Vec<(&str, &str)> = (entities.as_array().unwrap().iter())
        .map(|e| (e["name"].as_str().unwrap(), e["language"].as_str().unwrap()))
        .collect();
    assert_eq!(listed, [("fifo", "systemverilog"), ("top", "vhdl")]);

    // An instantiation is in the language of the unit, or in the one of
    // the file it is for.
    let instance = client.request(
        "vfl/generate",
        json!({ "kind": "instance", "entity": "fifo" }),
    );
    assert_eq!(
        instance["text"],
        "fifo #(\n  .DEPTH(DEPTH)\n) u_fifo (\n  .clk (clk),\n  .din (din),\n  .dout(dout)\n);\n"
    );
    let instance = client.request(
        "vfl/generate",
        json!({ "kind": "instance", "entity": "work.fifo", "language": "vhdl" }),
    );
    let text = instance["text"].as_str().unwrap();
    assert!(text.starts_with("u_fifo : entity work.fifo\n"), "{text}");
    let instance = client.request(
        "vfl/generate",
        json!({ "kind": "instance", "entity": "top", "language": "systemverilog" }),
    );
    assert_eq!(
        instance["text"],
        "top u_top (\n  .clk(clk),\n  .q  (q)\n);\n"
    );
    let component = client.request(
        "vfl/generate",
        json!({ "kind": "component", "entity": "fifo" }),
    );
    let text = component["text"].as_str().unwrap();
    assert!(text.starts_with("component fifo is\n"), "{text}");
    assert!(
        text.contains("din  : in  std_logic_vector(7 downto 0);"),
        "{text}"
    );
    let error = client.request_error(
        "vfl/generate",
        json!({ "kind": "component", "entity": "fifo", "language": "verilog" }),
    );
    assert!(error.contains("is VHDL code"), "{error}");

    let testbench = client.request(
        "vfl/generate",
        json!({ "kind": "testbench", "entity": "fifo" }),
    );
    let tb_path = dir.path().join("fifo_tb.sv");
    assert_eq!(testbench["path"], tb_path.to_str().unwrap());
    let text = testbench["text"].as_str().unwrap();
    assert!(text.contains("module fifo_tb;"), "{text}");
    assert!(text.contains("  logic [7:0] dout;\n"), "{text}");
    let testbench = client.request(
        "vfl/generate",
        json!({ "kind": "testbench", "entity": "fifo", "language": "vhdl" }),
    );
    assert_eq!(
        testbench["path"],
        dir.path().join("fifo_tb.vhd").to_str().unwrap()
    );

    // On the module header: a code action creates the testbench file.
    let actions_at = |client: &mut Client, line: u32| {
        client.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": fifo },
                "range": { "start": { "line": line, "character": 8 }, "end": { "line": line, "character": 8 } },
                "context": { "diagnostics": [] }
            }),
        )
    };
    let actions = actions_at(&mut client, 1);
    let action = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "refactor.generate.testbench")
        .unwrap_or_else(|| panic!("no testbench action in {actions}"));
    assert_eq!(
        action["title"],
        "Generate testbench for `fifo` in fifo_tb.sv"
    );
    assert!(action.get("edit").is_none(), "{action}");
    let action = client.request("codeAction/resolve", action.clone());
    let changes = &action["edit"]["documentChanges"];
    assert_eq!(changes[0]["kind"], "create");
    assert_eq!(changes[0]["uri"], url(&tb_path));
    assert_eq!(changes[1]["edits"][0]["newText"], text);

    // Not after the header, and not once the file exists.
    assert!(!actions_at(&mut client, 6).to_string().contains("testbench"));
    std::fs::write(&tb_path, text).unwrap();
    assert!(!actions_at(&mut client, 1).to_string().contains("testbench"));

    let missing = client.request_error(
        "vfl/generate",
        json!({ "kind": "testbench", "entity": "nope" }),
    );
    assert!(missing.contains("no entity or module `nope`"), "{missing}");
}

const VHDL_LEAF: &str = "library ieee;
use ieee.std_logic_1164.all;
entity leaf is
  generic (G : integer := 4);
  port (clk : in std_logic; d : in std_logic; q : out std_logic);
end entity;
architecture rtl of leaf is
begin
  q <= d when rising_edge(clk);
end architecture;
";

const VERILOG_USER: &str =
    "module user (input logic clk, input logic a, output logic y, output logic z);
  leaf #(.G(8)) u_a (.clk(clk), .D(a), .q(y));
  LEAF u_b (.clk, .d(a), .q(z));
endmodule
";

/// Renaming a VHDL entity, port or generic renames it in the Verilog
/// files that instantiate the entity.
#[test]
fn rename_reaches_verilog_instances_of_a_vhdl_entity() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("leaf.vhd"), VHDL_LEAF).unwrap();
    std::fs::write(dir.path().join("user.sv"), VERILOG_USER).unwrap();
    let leaf = url(&dir.path().join("leaf.vhd"));
    let user = url(&dir.path().join("user.sv"));
    let mut client = Client::start(dir.path());

    let edit = rename(&mut client, find(&leaf, VHDL_LEAF, "d : in", 0, 0), "data");
    let renamed = apply(VERILOG_USER, &edit, &user);
    assert!(
        renamed.contains("u_a (.clk(clk), .data(a), .q(y));"),
        "{renamed}"
    );
    assert!(
        renamed.contains("u_b (.clk, .data(a), .q(z));"),
        "{renamed}"
    );
    assert!(apply(VHDL_LEAF, &edit, &leaf).contains("data : in std_logic"));

    let edit = rename(&mut client, find(&leaf, VHDL_LEAF, "G :", 0, 0), "DEPTH");
    let renamed = apply(VERILOG_USER, &edit, &user);
    assert!(renamed.contains("leaf #(.DEPTH(8)) u_a"), "{renamed}");

    let edit = rename(
        &mut client,
        find(&leaf, VHDL_LEAF, "leaf is", 0, 0),
        "stage",
    );
    let renamed = apply(VERILOG_USER, &edit, &user);
    assert!(renamed.contains("  stage #(.G(8)) u_a"), "{renamed}");
    assert!(renamed.contains("  stage u_b"), "{renamed}");

    // An instance in code that an `` `ifdef `` leaves out is one too.
    const LATE: &str = "module late (input logic clk, a, output logic y);\n\
        `ifdef WITH_LEAF\n  leaf u_c (.clk(clk), .d(a), .q(y));\n`endif\nendmodule\n";
    let late = url(&dir.path().join("late.sv"));
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": late, "languageId": "systemverilog", "version": 1, "text": LATE } }),
    );
    let edit = rename(&mut client, find(&leaf, VHDL_LEAF, "d : in", 0, 0), "data");
    let renamed = apply(LATE, &edit, &late);
    assert!(
        renamed.contains("u_c (.clk(clk), .data(a), .q(y));"),
        "{renamed}"
    );
    let edit = rename(
        &mut client,
        find(&leaf, VHDL_LEAF, "leaf is", 0, 0),
        "stage",
    );
    assert!(apply(LATE, &edit, &late).contains("  stage u_c"));

    // `.clk` connects the signal of the port's name: not renamed blindly.
    let mut params = find(&leaf, VHDL_LEAF, "clk : in", 0, 0);
    params["newName"] = json!("clock");
    let error = client.request_error("textDocument/rename", params);
    assert!(
        error.contains("`user.sv` connects `clk` with `.clk`"),
        "{error}"
    );
    // A Verilog keyword is not a name there.
    let mut params = find(&leaf, VHDL_LEAF, "d : in", 0, 0);
    params["newName"] = json!("wire");
    let error = client.request_error("textDocument/rename", params);
    assert!(error.contains("is not a name there"), "{error}");
}

/// An instance that names none of the entity's ports and generics is of
/// another module of the name: renaming the entity leaves it alone.
#[test]
fn rename_leaves_verilog_instances_of_another_module_of_the_name() {
    const USER: &str = "module user (input logic clk, input logic a, output logic y);
  leaf u_a (.clk(clk), .d(a), .q(y));
  leaf #(.DEPTH(2)) u_other (.clock(clk), .data(a));
endmodule
";
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("leaf.vhd"), VHDL_LEAF).unwrap();
    std::fs::write(dir.path().join("user.sv"), USER).unwrap();
    let leaf = url(&dir.path().join("leaf.vhd"));
    let user = url(&dir.path().join("user.sv"));
    let mut client = Client::start(dir.path());

    let edit = rename(
        &mut client,
        find(&leaf, VHDL_LEAF, "leaf is", 0, 0),
        "stage",
    );
    let renamed = apply(USER, &edit, &user);
    assert!(renamed.contains("  stage u_a"), "{renamed}");
    assert!(renamed.contains("  leaf #(.DEPTH(2)) u_other"), "{renamed}");
}

/// Found by fuzzing: a word start after a multi-byte character.
#[test]
fn completion_after_a_non_ascii_character() {
    let mut world = vfl_lsp::World::detached();
    let path = std::env::temp_dir().join("vfl_completion_non_ascii.vhd");
    world.set_text(path.clone(), "entity e is end;\n--\u{93}x".into());
    let uri = lsp_types::Url::from_file_path(&path).unwrap().to_string();
    let completion = vfl_lsp::handle(&mut world, "textDocument/completion", at(&uri, 1, 4));
    assert!(completion.is_some());
    let completion = vfl_lsp::editor::completion(&mut world, &path, 21).unwrap();
    assert_eq!(completion.start, 21);
}

/// A world with no project, with `[verilog]` `mode = "full"` everywhere.
fn verilog_world() -> vfl_lsp::World {
    let mut config = vfl_config::Config::default();
    config.verilog.mode = vfl_config::VerilogMode::Full;
    vfl_lsp::World::detached_with(config, true)
}

/// Found by fuzzing: requests on a Verilog document, which has no VHDL
/// tree, panicked.
#[test]
fn requests_on_a_verilog_document() {
    let mut world = verilog_world();
    let path = std::env::temp_dir().join("vfl_requests_on_verilog.sv");
    let text = "module m(input a, output y);\n  assign y = a;\nendmodule\n";
    world.set_text(path.clone(), text.into());
    world.refresh();
    let uri = lsp_types::Url::from_file_path(&path).unwrap().to_string();
    for method in [
        "textDocument/hover",
        "textDocument/completion",
        "textDocument/definition",
        "textDocument/signatureHelp",
    ] {
        vfl_lsp::handle(&mut world, method, at(&uri, 0, 8));
    }
    let hover = vfl_lsp::editor::hover(&mut world, &path, 8).unwrap();
    assert_eq!(
        (hover.range, hover.markdown.as_str()),
        (
            7..8,
            "module `m`\n\n```systemverilog\nmodule m(input a, output y);\n```"
        )
    );
    assert!(vfl_lsp::editor::hover(&mut world, &path, 3).is_none());
    // The other requests of an editor, at the `a` and the `y` of the
    // assignment.
    use vfl_lsp::editor;
    let ranges = |found: Vec<editor::Location>| -> Vec<(usize, usize)> {
        let range = |l: editor::Location| (l.range.start, l.range.end);
        found.into_iter().map(range).collect()
    };
    assert_eq!(
        ranges(editor::definition(&mut world, &path, 42)),
        [(15, 16)]
    );
    assert_eq!(
        ranges(editor::references(&mut world, &path, 42)),
        [(15, 16), (42, 43)]
    );
    assert_eq!(
        ranges(editor::implementation(&mut world, &path, 7)),
        [(7, 8)]
    );
    assert!(editor::type_definition(&mut world, &path, 42).is_empty());
    assert_eq!(
        editor::highlights(&mut world, &path, 38),
        [(25..26, editor::Use::Other), (38..39, editor::Use::Write)]
    );
    assert_eq!(
        editor::expand_selection(&mut world, &path, 42..42),
        Some(42..43)
    );
    assert_eq!(editor::prepare_rename(&mut world, &path, 42), Ok(42..43));
    let edits = editor::rename(&mut world, &path, 42, "b").unwrap();
    assert_eq!(
        edits[0].edits,
        [(15..16, "b".to_owned()), (42..43, "b".to_owned())]
    );
    let refused = editor::rename(&mut world, &path, 42, "y").unwrap_err();
    assert_eq!(
        refused,
        "cannot rename to `y`: `y` is already declared there"
    );
}

const VNAV_PKG: &str = "\
package my_pkg;
  typedef enum logic [1:0] {IDLE, RUN} state_t;
  localparam int DEPTH = 4;
  function automatic int twice(input int a);
    return a * 2;
  endfunction
endpackage
";

const VNAV_SUB: &str = "\
// A sub module.
module sub #(parameter int W = 8) (
  input  logic         clk,
  input  logic [W-1:0] d,
  output logic [W-1:0] q
);
  always_ff @(posedge clk) q <= d;
endmodule
";

const VNAV_BUS: &str = "\
interface bus_if (input logic clk);
  logic valid;
  modport master (output valid);
endinterface : bus_if
";

const VNAV_TOP: &str = "\
`include \"defs.svh\"
module top (
  input  logic clk,
  input  logic [7:0] din,
  bus_if.master bus,
  output logic [7:0] dout
);
  import my_pkg::*;
  state_t state;
  logic [7:0] mid;
  sub #(.W(8)) u_sub (.clk(clk), .d(din), .q(mid));
  assign dout = mid;
  assign bus.valid = 1'b1;
  always_ff @(posedge clk) begin : step
    state <= IDLE;
    if (twice(DEPTH) > 2) state <= my_pkg::RUN;
  end : step
  vent u_v (.clk(clk), .a(din), .y());
endmodule : top
";

const VNAV_WRAP: &str = "\
library ieee;
use ieee.std_logic_1164.all;
entity wrap is
  port (clk : in std_logic; d : in std_logic_vector(7 downto 0); q : out std_logic_vector(7 downto 0));
end entity;
architecture rtl of wrap is
begin
  u0 : entity work.sub generic map (W => 8) port map (clk => clk, d => d, q => q);
end architecture;
";

const VNAV_VENT: &str = "\
library ieee;
use ieee.std_logic_1164.all;
entity vent is
  port (clk : in std_logic; a : in std_logic_vector(7 downto 0); y : out std_logic_vector(7 downto 0));
end entity;
architecture rtl of vent is
begin
  y <= a;
end architecture;
";

const VNAV_FILES: [(&str, &str); 7] = [
    ("defs.svh", "`define WIDTH 8\n"),
    ("pkg.sv", VNAV_PKG),
    ("sub.sv", VNAV_SUB),
    ("bus.sv", VNAV_BUS),
    ("top.sv", VNAV_TOP),
    ("wrap.vhd", VNAV_WRAP),
    ("vent.vhd", VNAV_VENT),
];

/// A project of Verilog and VHDL files that name each other, with
/// `[verilog]` `mode = "full"`.
fn vnav_setup(files: &[(&str, &str)]) -> (tempfile::TempDir, Client) {
    let dir = tempfile::tempdir().unwrap();
    let config = format!("{LEGACY_FORMAT}[verilog]\nmode = \"full\"\n");
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let client = Client::start(dir.path());
    (dir, client)
}

/// `(file name, line)` of each location, in order.
fn places(locations: &Value) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = locations
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|l| {
            let uri = l["uri"].as_str().unwrap();
            let line = l["range"]["start"]["line"].as_u64().unwrap();
            (uri.rsplit('/').next().unwrap().to_owned(), line)
        })
        .collect();
    out.sort();
    out
}

fn place(file: &str, line: u64) -> (String, u64) {
    (file.to_owned(), line)
}

#[test]
fn navigation_in_verilog_files() {
    let (dir, mut client) = vnav_setup(&VNAV_FILES);
    let uri = |name: &str| url(&dir.path().join(name));
    let top = uri("top.sv");
    let hover = |client: &mut Client, needle: &str, delta: usize| {
        let position = find(&top, VNAV_TOP, needle, 0, delta);
        let hover = client.request("textDocument/hover", position);
        hover["contents"]["value"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let goto = |client: &mut Client, method: &str, needle: &str, delta: usize| {
        places(&client.request(method, find(&top, VNAV_TOP, needle, 0, delta)))
    };

    // A signal of the module, where it is used.
    assert_eq!(
        hover(&mut client, "= mid;", 2),
        "variable `mid` in module `top`\n\n```systemverilog\nlogic [7:0] mid;\n```"
    );
    // The module of an instance, with the comment before it; its ports and
    // parameters where an instance connects them.
    let text = hover(&mut client, "sub #", 0);
    assert!(
        text.starts_with("module `sub`\n\nA sub module.\n\n```systemverilog\nmodule sub #("),
        "{text}"
    );
    assert_eq!(
        hover(&mut client, ".d(din)", 1),
        "port `d` in module `sub`\n\n```systemverilog\ninput logic [W-1:0] d\n```"
    );
    assert_eq!(
        hover(&mut client, ".W(8)", 1),
        "parameter `W` in module `sub`\n\n```systemverilog\nparameter int W = 8\n```"
    );
    let text = hover(&mut client, "u_sub", 0);
    assert!(
        text.starts_with("instance `u_sub` of `sub` in module `top`"),
        "{text}"
    );
    assert!(text.contains("---\n\nmodule `sub`"), "{text}");
    // What a package gives: imported, or named with the package.
    let text = hover(&mut client, "state_t", 0);
    assert!(
        text.starts_with("type `state_t` in package `my_pkg`"),
        "{text}"
    );
    let text = hover(&mut client, "IDLE", 0);
    assert!(
        text.starts_with("enum member `IDLE` in package `my_pkg`"),
        "{text}"
    );
    assert_eq!(
        hover(&mut client, "twice", 0),
        "function `twice` in package `my_pkg`\n\n```systemverilog\n\
         function automatic int twice(input int a);\n```"
    );
    let text = hover(&mut client, "my_pkg::RUN", 8);
    assert!(
        text.starts_with("enum member `RUN` in package `my_pkg`"),
        "{text}"
    );
    assert!(hover(&mut client, "my_pkg::RUN", 0).starts_with("package `my_pkg`"));
    // An interface, its modport and a signal selected in it.
    assert_eq!(
        hover(&mut client, "bus_if.master", 8),
        "modport `master` in interface `bus_if`\n\n```systemverilog\nmaster (output valid)\n```"
    );
    assert_eq!(
        hover(&mut client, "bus.valid", 5),
        "variable `valid` in interface `bus_if`\n\n```systemverilog\nlogic valid;\n```"
    );
    // A block, an included file, and a VHDL entity.
    assert_eq!(
        hover(&mut client, "step", 0),
        "block `step` in module `top`"
    );
    assert_eq!(hover(&mut client, "defs.svh", 2), "file `defs.svh`");
    let text = hover(&mut client, "vent", 0);
    assert!(
        text.starts_with("entity `vent` in library `work`"),
        "{text}"
    );
    let text = hover(&mut client, ".a(din)", 1);
    assert!(text.starts_with("port `a` in `work.vent`"), "{text}");
    // Nothing on a keyword or on a name nothing declares.
    assert_eq!(hover(&mut client, "module top", 2), "");

    let definition = "textDocument/definition";
    assert_eq!(
        goto(&mut client, definition, "= mid;", 2),
        [place("top.sv", 9)]
    );
    assert_eq!(
        goto(&mut client, definition, "sub #", 0),
        [place("sub.sv", 1)]
    );
    assert_eq!(
        goto(&mut client, definition, ".d(din)", 1),
        [place("sub.sv", 3)]
    );
    assert_eq!(
        goto(&mut client, definition, "IDLE", 0),
        [place("pkg.sv", 1)]
    );
    assert_eq!(
        goto(&mut client, definition, "twice", 0),
        [place("pkg.sv", 3)]
    );
    assert_eq!(
        goto(&mut client, definition, "my_pkg::RUN", 0),
        [place("pkg.sv", 0)]
    );
    assert_eq!(
        goto(&mut client, definition, "bus.valid", 5),
        [place("bus.sv", 1)]
    );
    assert_eq!(
        goto(&mut client, definition, "defs.svh", 2),
        [place("defs.svh", 0)]
    );
    assert_eq!(
        goto(&mut client, definition, "vent", 0),
        [place("vent.vhd", 2)]
    );
    assert_eq!(
        goto(&mut client, definition, ".y()", 1),
        [place("vent.vhd", 3)]
    );
    assert_eq!(
        goto(&mut client, definition, "end : step", 6),
        [place("top.sv", 13)]
    );
    assert_eq!(
        goto(&mut client, definition, "endmodule : top", 12),
        [place("top.sv", 1)]
    );
    let declaration = "textDocument/declaration";
    assert_eq!(
        goto(&mut client, declaration, "twice", 0),
        [place("pkg.sv", 3)]
    );

    // The type of a signal, of an enumeration name and of an instance.
    let type_definition = "textDocument/typeDefinition";
    assert_eq!(
        goto(&mut client, type_definition, "state;", 0),
        [place("pkg.sv", 1)]
    );
    assert_eq!(
        goto(&mut client, type_definition, "IDLE", 0),
        [place("pkg.sv", 1)]
    );
    assert_eq!(
        goto(&mut client, type_definition, "u_sub", 0),
        [place("sub.sv", 1)]
    );
    assert_eq!(
        goto(&mut client, type_definition, " bus,", 1),
        [place("bus.sv", 0)]
    );
    assert_eq!(goto(&mut client, type_definition, "= mid;", 2), []);
    // A module is its own implementation; a VHDL entity has architectures.
    let implementation = "textDocument/implementation";
    assert_eq!(
        goto(&mut client, implementation, "sub #", 0),
        [place("sub.sv", 1)]
    );
    assert_eq!(
        goto(&mut client, implementation, "vent", 0),
        [place("vent.vhd", 5)]
    );

    let references = |client: &mut Client, file: &str, text: &str, needle: &str, delta: usize| {
        let mut params = find(&uri(file), text, needle, 0, delta);
        params["context"] = json!({ "includeDeclaration": true });
        places(&client.request("textDocument/references", params))
    };
    assert_eq!(
        references(&mut client, "top.sv", VNAV_TOP, "= mid;", 2),
        [place("top.sv", 9), place("top.sv", 10), place("top.sv", 11)]
    );
    // What a package declares, from where it is declared.
    assert_eq!(
        references(&mut client, "pkg.sv", VNAV_PKG, "RUN", 0),
        [place("pkg.sv", 1), place("top.sv", 15)]
    );
    assert_eq!(
        references(&mut client, "pkg.sv", VNAV_PKG, "my_pkg", 0),
        [place("pkg.sv", 0), place("top.sv", 7), place("top.sv", 15)]
    );
    // A signal of an interface: its modport and where it is selected.
    assert_eq!(
        references(&mut client, "bus.sv", VNAV_BUS, "valid", 0),
        [place("bus.sv", 1), place("bus.sv", 2), place("top.sv", 12)]
    );
    assert_eq!(
        references(&mut client, "bus.sv", VNAV_BUS, "bus_if", 0),
        [place("bus.sv", 0), place("bus.sv", 3), place("top.sv", 4)]
    );
    // A module, a port and a parameter: the instances in both languages.
    assert_eq!(
        references(&mut client, "sub.sv", VNAV_SUB, "sub #", 1),
        [
            place("sub.sv", 1),
            place("top.sv", 10),
            place("wrap.vhd", 7)
        ]
    );
    assert_eq!(
        references(&mut client, "sub.sv", VNAV_SUB, " d,", 1),
        [
            place("sub.sv", 3),
            place("sub.sv", 6),
            place("top.sv", 10),
            place("wrap.vhd", 7)
        ]
    );
    assert_eq!(
        references(&mut client, "sub.sv", VNAV_SUB, "W =", 0),
        [
            place("sub.sv", 1),
            place("sub.sv", 3),
            place("sub.sv", 4),
            place("top.sv", 10),
            place("wrap.vhd", 7)
        ]
    );
    // The same from VHDL, for a module and for an entity.
    assert_eq!(
        references(&mut client, "wrap.vhd", VNAV_WRAP, "work.sub", 5),
        [
            place("sub.sv", 1),
            place("top.sv", 10),
            place("wrap.vhd", 7)
        ]
    );
    assert_eq!(
        references(&mut client, "vent.vhd", VNAV_VENT, "vent", 0),
        [
            place("top.sv", 17),
            place("vent.vhd", 2),
            place("vent.vhd", 5)
        ]
    );
    assert_eq!(
        references(&mut client, "vent.vhd", VNAV_VENT, "a :", 0),
        [
            place("top.sv", 17),
            place("vent.vhd", 3),
            place("vent.vhd", 7)
        ]
    );
    assert_eq!(
        references(&mut client, "top.sv", VNAV_TOP, "vent", 0),
        [
            place("top.sv", 17),
            place("vent.vhd", 2),
            place("vent.vhd", 5)
        ]
    );

    // Highlights tell the declaration, a write and a read apart.
    let highlights = client.request(
        "textDocument/documentHighlight",
        find(&top, VNAV_TOP, "= mid;", 0, 2),
    );
    let kinds: Vec<(u64, u64)> = (highlights.as_array().unwrap().iter())
        .map(|h| {
            (
                h["range"]["start"]["line"].as_u64().unwrap(),
                h["kind"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(kinds, [(9, 1), (10, 3), (11, 2)]);

    // The project's symbols hold those of the Verilog files.
    let symbols = |client: &mut Client, query: &str| {
        let found = client.request("workspace/symbol", json!({ "query": query }));
        let mut names: Vec<(String, String)> = (found.as_array().unwrap().iter())
            .map(|s| {
                let container = s["containerName"].as_str().unwrap_or_default();
                (s["name"].as_str().unwrap().to_owned(), container.to_owned())
            })
            .collect();
        names.sort();
        names
    };
    let name = |name: &str, container: &str| (name.to_owned(), container.to_owned());
    assert_eq!(symbols(&mut client, "sub"), [name("sub", "")]);
    assert_eq!(symbols(&mut client, "STATE"), [name("state_t", "my_pkg")]);
    assert_eq!(symbols(&mut client, "twice"), [name("twice", "my_pkg")]);
    assert_eq!(symbols(&mut client, "depth"), [name("DEPTH", "my_pkg")]);
    assert_eq!(symbols(&mut client, "bus"), [name("bus_if", "")]);
    assert_eq!(symbols(&mut client, "u_sub"), []);

    // The selection grows from the name to the statement and the module.
    let selection = client.request(
        "textDocument/selectionRange",
        json!({
            "textDocument": { "uri": top },
            "positions": [find(&top, VNAV_TOP, "= mid;", 0, 2)["position"]],
        }),
    );
    let mut lines = Vec::new();
    let mut range = &selection[0];
    while range.is_object() {
        let line = |end: &str| range["range"][end]["line"].as_u64().unwrap();
        let character = |end: &str| range["range"][end]["character"].as_u64().unwrap();
        lines.push((
            line("start"),
            character("start"),
            line("end"),
            character("end"),
        ));
        range = &range["parent"];
    }
    assert_eq!(
        lines,
        [
            (11, 16, 11, 19),
            (11, 9, 11, 19),
            (11, 2, 11, 20),
            (1, 0, 18, 15),
            (0, 0, 19, 0)
        ]
    );

    // The name after `end` is edited with the name it repeats.
    let linked = |client: &mut Client, file: &str, text: &str, needle: &str| {
        let position = find(&uri(file), text, needle, 0, 0);
        let linked = client.request("textDocument/linkedEditingRange", position);
        let ranges = linked["ranges"].as_array().cloned().unwrap_or_default();
        let lines = ranges.iter().map(|r| r["start"]["line"].as_u64().unwrap());
        lines.collect::<Vec<u64>>()
    };
    assert_eq!(linked(&mut client, "top.sv", VNAV_TOP, "step"), [13, 16]);
    assert_eq!(linked(&mut client, "top.sv", VNAV_TOP, "top ("), [1, 18]);
    assert_eq!(linked(&mut client, "bus.sv", VNAV_BUS, "bus_if"), [0, 3]);
    assert_eq!(linked(&mut client, "top.sv", VNAV_TOP, "mid"), [0u64; 0]);
}

#[test]
fn rename_in_verilog_files() {
    let (dir, mut client) = vnav_setup(&VNAV_FILES);
    let uri = |name: &str| url(&dir.path().join(name));
    let (top, pkg, sub, bus) = (uri("top.sv"), uri("pkg.sv"), uri("sub.sv"), uri("bus.sv"));
    let (wrap, vent) = (uri("wrap.vhd"), uri("vent.vhd"));

    let range = client.request(
        "textDocument/prepareRename",
        find(&top, VNAV_TOP, "= mid;", 0, 2),
    );
    assert_eq!(range["start"], json!({ "line": 11, "character": 16 }));
    assert_eq!(range["end"], json!({ "line": 11, "character": 19 }));

    // A signal: its declaration and its uses, in its module alone.
    let edit = rename(&mut client, find(&top, VNAV_TOP, "= mid;", 0, 2), "mid_q");
    let renamed = apply(VNAV_TOP, &edit, &top);
    assert!(renamed.contains("logic [7:0] mid_q;"), "{renamed}");
    assert!(renamed.contains(".q(mid_q));"), "{renamed}");
    assert!(renamed.contains("assign dout = mid_q;"), "{renamed}");
    assert_eq!(edit["changes"].as_object().unwrap().len(), 1);

    // What a package declares, where it is imported or named.
    let edit = rename(&mut client, find(&pkg, VNAV_PKG, "RUN", 0, 0), "BUSY");
    assert!(apply(VNAV_PKG, &edit, &pkg).contains("{IDLE, BUSY}"));
    assert!(apply(VNAV_TOP, &edit, &top).contains("state <= my_pkg::BUSY;"));
    let edit = rename(&mut client, find(&top, VNAV_TOP, "twice", 0, 0), "double");
    assert!(apply(VNAV_PKG, &edit, &pkg).contains("int double(input int a);"));
    assert!(apply(VNAV_TOP, &edit, &top).contains("if (double(DEPTH) > 2)"));
    // A signal of an interface, where it is selected.
    let edit = rename(&mut client, find(&bus, VNAV_BUS, "valid", 0, 0), "ready");
    assert!(apply(VNAV_BUS, &edit, &bus).contains("modport master (output ready);"));
    assert!(apply(VNAV_TOP, &edit, &top).contains("assign bus.ready = 1'b1;"));
    // A block, with the name after its `end`.
    let edit = rename(&mut client, find(&top, VNAV_TOP, "step", 0, 0), "advance");
    let renamed = apply(VNAV_TOP, &edit, &top);
    assert!(renamed.contains("begin : advance"), "{renamed}");
    assert!(renamed.contains("end : advance"), "{renamed}");

    // A port of a module, in the instances of both languages.
    for position in [
        find(&sub, VNAV_SUB, " d,", 0, 1),
        find(&top, VNAV_TOP, ".d(din)", 0, 1),
        find(&wrap, VNAV_WRAP, "d => d", 0, 0),
    ] {
        let edit = rename(&mut client, position, "data");
        let renamed = apply(VNAV_SUB, &edit, &sub);
        assert!(renamed.contains("input  logic [W-1:0] data,"), "{renamed}");
        assert!(renamed.contains("q <= data;"), "{renamed}");
        assert!(apply(VNAV_TOP, &edit, &top).contains(".data(din)"));
        assert!(apply(VNAV_WRAP, &edit, &wrap).contains("data => d,"));
    }
    // A module, and a VHDL entity from the Verilog module that has an
    // instance of it.
    let edit = rename(&mut client, find(&sub, VNAV_SUB, "sub #", 0, 1), "stage");
    assert!(apply(VNAV_SUB, &edit, &sub).contains("module stage #("));
    assert!(apply(VNAV_TOP, &edit, &top).contains("  stage #(.W(8)) u_sub"));
    assert!(apply(VNAV_WRAP, &edit, &wrap).contains("entity work.stage generic map"));
    let edit = rename(&mut client, find(&top, VNAV_TOP, ".a(din)", 0, 1), "data");
    assert!(apply(VNAV_TOP, &edit, &top).contains("vent u_v (.clk(clk), .data(din), .y());"));
    assert!(apply(VNAV_VENT, &edit, &vent).contains("data : in std_logic_vector"));
    assert!(apply(VNAV_VENT, &edit, &vent).contains("y <= data;"));

    let refused = |client: &mut Client, position: Value, new_name: &str| {
        let mut params = position;
        params["newName"] = json!(new_name);
        client.request_error("textDocument/rename", params)
    };
    let mid = || find(&top, VNAV_TOP, "= mid;", 0, 2);
    let error = refused(&mut client, mid(), "logic");
    assert_eq!(error, "`logic` is a reserved word");
    let error = refused(&mut client, mid(), "8bit");
    assert_eq!(error, "`8bit` is not a Verilog identifier");
    // A name the module has, or one a package gives it.
    let error = refused(&mut client, mid(), "din");
    assert_eq!(
        error,
        "cannot rename to `din`: `din` is already declared there"
    );
    let error = refused(&mut client, mid(), "DEPTH");
    assert_eq!(
        error,
        "cannot rename to `DEPTH`: `DEPTH` is already declared there"
    );
    let error = refused(&mut client, find(&sub, VNAV_SUB, "sub #", 0, 1), "top");
    assert_eq!(error, "cannot rename to `top`: entity `top` already exists");
    // A module that VHDL names takes a name of both languages.
    let error = refused(&mut client, find(&sub, VNAV_SUB, "sub #", 0, 1), "signal");
    assert_eq!(error, "`signal` is a reserved word");
    // An extended identifier of VHDL would be another name in the
    // Verilog file, where it runs on to the next space.
    for position in [
        find(&wrap, VNAV_WRAP, "d => d", 0, 0),
        find(&sub, VNAV_SUB, " d,", 0, 1),
        find(&wrap, VNAV_WRAP, "work.sub", 0, 5),
        find(&wrap, VNAV_WRAP, "W => 8", 0, 0),
    ] {
        let error = refused(&mut client, position, "\\x\\");
        assert_eq!(
            error,
            "cannot rename to `\\x\\`: a Verilog file names this too, and `\\x\\` is not a name \
             there"
        );
    }
    // Nothing to rename on an included file or on a keyword.
    let error = refused(&mut client, find(&top, VNAV_TOP, "defs.svh", 0, 2), "x");
    assert_eq!(error, "nothing to rename here");
    let error = refused(&mut client, find(&top, VNAV_TOP, "module top", 0, 2), "x");
    assert_eq!(error, "nothing to rename here");
}

/// Without `mode = "full"` the Verilog files are read for their modules
/// only: a rename from VHDL does not change them, and the references of
/// a port do not list its uses in them.
#[test]
fn names_mode_leaves_verilog_files_alone() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("sub.sv"), VNAV_SUB).unwrap();
    std::fs::write(dir.path().join("wrap.vhd"), VNAV_WRAP).unwrap();
    let wrap = url(&dir.path().join("wrap.vhd"));
    let mut client = Client::start(dir.path());
    for (needle, delta, name) in [
        ("d => d", 0, "d"),
        ("work.sub", 5, "sub"),
        ("W => 8", 0, "W"),
    ] {
        let mut params = find(&wrap, VNAV_WRAP, needle, 0, delta);
        let error = client.request_error("textDocument/prepareRename", params.clone());
        let expected =
            format!("`{name}` is declared in a Verilog file, which renaming does not change");
        assert_eq!(error, expected);
        params["newName"] = json!("other");
        assert_eq!(
            client.request_error("textDocument/rename", params),
            expected
        );
    }
    let mut params = find(&wrap, VNAV_WRAP, "d => d", 0, 0);
    params["context"] = json!({ "includeDeclaration": true });
    assert_eq!(
        places(&client.request("textDocument/references", params)),
        [("sub.sv".to_owned(), 3), ("wrap.vhd".to_owned(), 7)]
    );
}

/// What renaming cannot write is refused, with the place.
#[test]
fn rename_refuses_what_verilog_connects_by_name_or_makes_from_a_macro() {
    const USER: &str = "\
`define DRIVE(n) assign n = ena;
module user (input logic clk, input logic ena, input logic d, output logic q);
  logic [7:0] w;
  sub u_a (.clk, .d(d), .q(q));
  sub u_b (.*);
  `DRIVE(w)
endmodule
";
    let files = [("sub.sv", VNAV_SUB), ("user.sv", USER)];
    let (dir, mut client) = vnav_setup(&files);
    let user = url(&dir.path().join("user.sv"));
    let sub = url(&dir.path().join("sub.sv"));
    let refused = |client: &mut Client, position: Value| {
        let mut params = position;
        params["newName"] = json!("other");
        client.request_error("textDocument/rename", params)
    };
    // `.clk` names the port and the signal at once.
    let error = refused(&mut client, find(&user, USER, "clk", 0, 0));
    assert_eq!(
        error,
        "`user.sv` connects `clk` with `.clk`, to the port of that name"
    );
    let error = refused(&mut client, find(&sub, VNAV_SUB, "clk", 0, 0));
    assert_eq!(
        error,
        "`user.sv` connects `clk` with `.clk`, to the signal of that name"
    );
    // `.*` connects the ports by their names.
    let error = refused(&mut client, find(&user, USER, " d,", 0, 1));
    assert_eq!(
        error,
        "`user.sv` connects `d` with `.*`, to the port of that name"
    );
    let error = refused(&mut client, find(&sub, VNAV_SUB, " d,", 0, 1));
    assert_eq!(
        error,
        "`user.sv` connects the ports of `sub` with `.*`, by their names"
    );
    // What the macro expands to is not text to change; what it is given is.
    let error = refused(&mut client, find(&user, USER, "ena,", 0, 0));
    assert_eq!(
        error,
        "`user.sv` names `ena` from a macro, which renaming does not change"
    );
    let edit = rename(&mut client, find(&user, USER, "w;", 0, 0), "bus");
    let renamed = apply(USER, &edit, &user);
    assert!(renamed.contains("logic [7:0] bus;"), "{renamed}");
    assert!(renamed.contains("`DRIVE(bus)"), "{renamed}");
}

/// The lines of the edits of `edit` for `uri`, in order.
fn edit_lines(edit: &Value, uri: &str) -> Vec<u64> {
    let edits = edit["changes"][uri].as_array();
    let mut lines: Vec<u64> = (edits.map(|a| a.as_slice()).unwrap_or_default().iter())
        .map(|e| e["range"]["start"]["line"].as_u64().unwrap())
        .collect();
    lines.sort();
    lines
}

/// The code an `` `ifdef `` leaves out names what the code compiled does:
/// a rename that skipped it would break the other configuration.
#[test]
fn names_in_code_left_out_are_found_and_renamed() {
    const M: &str = "\
module m (input logic clk, rst_n, output logic o);
  logic cnt_q;
`ifdef SYNTHESIS
  assign o = cnt_q;
`else
  assign o = ~cnt_q;
`endif
`ifndef FORMAL
  always_ff @(posedge clk) cnt_q <= rst_n;
`else
`ifdef DEEP
  always_ff @(posedge clk) cnt_q <= 1'b0;
`endif
  sub u (.cnt_q(cnt_q));
`endif
endmodule
";
    const SUB: &str = "module sub (input logic cnt_q);\nendmodule\n";
    let (dir, mut client) = vnav_setup(&[("m.sv", M), ("sub.sv", SUB)]);
    let m = url(&dir.path().join("m.sv"));
    let sub = url(&dir.path().join("sub.sv"));
    let declared = || find(&m, M, "cnt_q;", 0, 0);
    let edit = rename(&mut client, declared(), "cnt");
    // The signal in every branch, and not the port of that name.
    assert_eq!(edit_lines(&edit, &m), [1, 3, 5, 8, 11, 13]);
    let renamed = apply(M, &edit, &m);
    assert!(renamed.contains("  sub u (.cnt_q(cnt));"), "{renamed}");
    assert_eq!(edit_lines(&edit, &sub), [0u64; 0]);
    let mut params = declared();
    params["context"] = json!({ "includeDeclaration": true });
    let found = client.request("textDocument/references", params);
    assert_eq!(places(&found).len(), 6);
    let found = client.request("textDocument/documentHighlight", declared());
    assert_eq!(found.as_array().unwrap().len(), 6);
    // The port, where the instance left out connects it.
    let edit = rename(&mut client, find(&sub, SUB, "cnt_q", 0, 0), "d");
    assert_eq!(edit_lines(&edit, &m), [13]);
    assert!(apply(M, &edit, &m).contains("  sub u (.d(cnt_q));"));
    // A name in the code left out is one of the file.
    let hover = client.request("textDocument/hover", find(&m, M, "= cnt_q;", 0, 2));
    assert_eq!(
        hover["contents"]["value"],
        "variable `cnt_q` in module `m`\n\n```systemverilog\nlogic cnt_q;\n```"
    );
    let found = client.request("textDocument/definition", find(&m, M, "1'b0", 0, 0));
    assert_eq!(found, Value::Null);
    let found = client.request("textDocument/definition", find(&m, M, "<= 1'b0", 0, 0));
    assert_eq!(found, Value::Null);
    let found = client.request(
        "textDocument/definition",
        find(&m, M, "cnt_q <= 1'b0", 0, 0),
    );
    assert_eq!(places(&found), [place("m.sv", 1)]);
}

/// What the code an `` `ifdef `` leaves out declares itself is not what
/// the file declares under that name, unless both are declared at one
/// level: one declaration, written for each configuration.
#[test]
fn names_declared_in_code_left_out_are_their_own() {
    const M: &str = "\
package p;
  localparam int DEPTH = 4;
endpackage
module m import p::*; (input logic [DEPTH-1:0] d, output logic q);
  logic x;
`ifdef FPGA
  logic [3:0] mem;
`else
  logic [7:0] mem;
`endif
  function automatic logic g(input logic a);
    return a;
  endfunction
  assign x = d[0];
  assign q = x ^ mem[0];
`ifdef A
  function automatic logic f(input logic z);
    logic x;
    x = z ^ d[1];
    return x;
  endfunction
`endif
`ifdef B
  localparam int DEPTH = 2;
  logic [DEPTH-1:0] y;
`endif
endmodule
";
    let (dir, mut client) = vnav_setup(&[("m.sv", M)]);
    let m = url(&dir.path().join("m.sv"));
    // The signal of the module, and not the variable of the function.
    let edit = rename(&mut client, find(&m, M, "x;", 0, 0), "z");
    assert_eq!(edit_lines(&edit, &m), [4, 13, 14]);
    let mut params = find(&m, M, "x;", 2, 0);
    params["context"] = json!({ "includeDeclaration": true });
    let found = client.request("textDocument/references", params);
    assert_eq!(found, Value::Null);
    // The constant of the package, and not the one of the module.
    let edit = rename(&mut client, find(&m, M, "DEPTH", 0, 0), "D");
    assert_eq!(edit_lines(&edit, &m), [1, 3]);
    // One signal, declared in each branch.
    let edit = rename(&mut client, find(&m, M, "mem", 0, 0), "ram");
    assert_eq!(edit_lines(&edit, &m), [6, 8, 14]);
    // A name the code left out declares is taken there.
    let refused = |client: &mut Client, position: Value, new_name: &str| {
        let mut params = position;
        params["newName"] = json!(new_name);
        client.request_error("textDocument/rename", params)
    };
    assert_eq!(
        refused(&mut client, find(&m, M, "d,", 0, 0), "x"),
        "cannot rename to `x`: `x` is already declared there"
    );
    assert_eq!(
        refused(&mut client, find(&m, M, "d,", 0, 0), "z"),
        "cannot rename to `z`: `z` is already declared where `m.sv` names `d`"
    );
    assert_eq!(
        refused(&mut client, find(&m, M, "x;", 0, 0), "y"),
        "cannot rename to `y`: `y` is already declared there"
    );
}

/// What a block, a module, a routine or a `struct` declares is named
/// through it: `gen_a[i].t`, `u_sub.gen_s[0].v`, `f(.n(1))`, `s.a`.
#[test]
fn names_selected_in_blocks_routines_and_structs() {
    const TOP: &str = "\
module leaf;
  for (genvar i = 0; i < 2; i++) begin : gen_s
    logic v;
  end
endmodule
module top (input logic [1:0] d, output logic o);
  typedef struct packed { logic a; logic [3:0] b; } st_t;
  typedef struct packed { st_t inner; logic c; } outer_t;
  st_t s;
  outer_t w;
  struct { int x; } u;
  for (genvar i = 0; i < 2; i++) begin : gen_a
    logic t;
    assign t = d[i];
  end
  for (genvar i = 0; i < 2; i++) begin : gen_b
    logic t;
    assign t = gen_a[i].t;
  end
  leaf u_leaf ();
  task automatic show(input int N);
    $display(N);
  endtask
  initial show(.N(1));
  initial s = '{a: 1, b: 2};
  initial w = '{inner: '{a: 0, b: 1}, c: 1};
  st_t k = st_t'{a: 1, b: 2};
  assign o = s.a & w.inner.a & u.x[0] & u_leaf.gen_s[0].v;
endmodule
";
    let (dir, mut client) = vnav_setup(&[("top.sv", TOP)]);
    let top = url(&dir.path().join("top.sv"));
    let renamed = |client: &mut Client, needle: &str, nth: usize, new_name: &str| {
        let edit = rename(client, find(&top, TOP, needle, nth, 0), new_name);
        (edit_lines(&edit, &top), apply(TOP, &edit, &top))
    };
    // The label of a generate block and what the block declares.
    let (lines, text) = renamed(&mut client, "gen_a", 0, "gen_x");
    assert_eq!(lines, [11, 17]);
    assert!(text.contains("assign t = gen_x[i].t;"), "{text}");
    let (lines, text) = renamed(&mut client, "t;", 2, "bit_q");
    assert_eq!(lines, [12, 13, 17]);
    assert!(text.contains("assign t = gen_a[i].bit_q;"), "{text}");
    // Through an instance, in a block of its module.
    let (lines, text) = renamed(&mut client, "v;", 0, "valid");
    assert_eq!(lines, [2, 27]);
    assert!(text.contains("u_leaf.gen_s[0].valid;"), "{text}");
    let (lines, _) = renamed(&mut client, "gen_s", 0, "gen_v");
    assert_eq!(lines, [1, 27]);
    // An argument, where a call names it.
    let (lines, text) = renamed(&mut client, "N)", 0, "value");
    assert_eq!(lines, [20, 21, 23]);
    assert!(text.contains("initial show(.value(1));"), "{text}");
    // A member of a `struct`: selected, and as the key of a pattern whose
    // type is known.
    let (lines, text) = renamed(&mut client, "a;", 0, "first");
    assert_eq!(lines, [6, 24, 25, 26, 27, 27]);
    assert!(text.contains("s = '{first: 1, b: 2};"), "{text}");
    assert!(
        text.contains("'{inner: '{first: 0, b: 1}, c: 1};"),
        "{text}"
    );
    assert!(text.contains("st_t'{first: 1, b: 2};"), "{text}");
    assert!(text.contains("s.first & w.inner.first & u.x[0]"), "{text}");
    let (lines, _) = renamed(&mut client, "x;", 0, "y");
    assert_eq!(lines, [10, 27]);
    let hover = client.request("textDocument/hover", find(&top, TOP, "w.inner.a", 0, 8));
    assert_eq!(
        hover["contents"]["value"],
        "member `a`\n\n```systemverilog\nlogic a;\n```"
    );
    let found = client.request(
        "textDocument/typeDefinition",
        find(&top, TOP, "w.inner", 0, 2),
    );
    assert_eq!(places(&found), [place("top.sv", 6)]);
    let mut params = find(&top, TOP, "a;", 0, 0);
    params["newName"] = json!("b");
    assert_eq!(
        client.request_error("textDocument/rename", params),
        "cannot rename to `b`: `b` is already declared there"
    );
}

/// A member selected from something whose type is not known may be the
/// one renamed: the rename is refused rather than left half done.
#[test]
fn rename_of_a_member_refuses_a_selection_it_cannot_resolve() {
    const TOP: &str = "\
module top #(parameter type T = logic) (input T d, output logic o);
  typedef struct packed { logic a; } st_t;
  st_t s;
  assign o = s.a & d.a;
endmodule
";
    let (dir, mut client) = vnav_setup(&[("top.sv", TOP)]);
    let top = url(&dir.path().join("top.sv"));
    let mut params = find(&top, TOP, "a;", 0, 0);
    params["newName"] = json!("first");
    assert_eq!(
        client.request_error("textDocument/rename", params),
        "`top.sv` selects `a` from something whose type is not known here"
    );
}

/// A package gives what it exports, a header the packages it imports,
/// and a file what another declares outside its units.
#[test]
fn names_through_exports_headers_and_the_compilation_unit() {
    const PKG: &str = "\
package base;
  typedef logic [3:0] nib_t;
  localparam int N = 4;
endpackage
package pk;
  import base::*;
  export base::*;
  function automatic nib_t inc(nib_t x);
    return x + 1;
  endfunction
endpackage
";
    const HDR: &str = "import pk::*;\n";
    const GLOBAL: &str = "typedef logic [7:0] byte_t;\n";
    const U: &str = "\
`include \"hdr.svh\"
module u (input nib_t i, output nib_t o, output byte_t b);
  assign o = inc(i) + N;
  assign b = pk::N;
endmodule
";
    let files = [
        ("pk.sv", PKG),
        ("hdr.svh", HDR),
        ("global.sv", GLOBAL),
        ("u.sv", U),
    ];
    let (dir, mut client) = vnav_setup(&files);
    let uri = |name: &str| url(&dir.path().join(name));
    let (pkg, u, global) = (uri("pk.sv"), uri("u.sv"), uri("global.sv"));
    // Through the import of the header, and through the export.
    let edit = rename(&mut client, find(&pkg, PKG, "nib_t;", 0, 0), "nibble_t");
    assert_eq!(edit_lines(&edit, &u), [1, 1]);
    assert_eq!(edit_lines(&edit, &pkg), [1, 7, 7]);
    let edit = rename(&mut client, find(&pkg, PKG, "inc", 0, 0), "incr");
    assert!(apply(U, &edit, &u).contains("assign o = incr(i) + N;"));
    let edit = rename(&mut client, find(&pkg, PKG, "N = 4", 0, 0), "DEPTH");
    let renamed = apply(U, &edit, &u);
    assert!(renamed.contains("inc(i) + DEPTH;"), "{renamed}");
    assert!(renamed.contains("assign b = pk::DEPTH;"), "{renamed}");
    let hover = client.request("textDocument/hover", find(&u, U, "pk::N", 0, 4));
    assert_eq!(
        hover["contents"]["value"],
        "localparam `N` in package `base`\n\n```systemverilog\nlocalparam int N = 4;\n```"
    );
    // Declared outside the units of a file that nothing includes.
    let found = client.request("textDocument/definition", find(&u, U, "byte_t", 0, 0));
    assert_eq!(places(&found), [place("global.sv", 0)]);
    let edit = rename(
        &mut client,
        find(&global, GLOBAL, "byte_t", 0, 0),
        "octet_t",
    );
    assert!(apply(U, &edit, &u).contains("output octet_t b);"));
}

/// A macro is found from where it is used or tested, and renamed in
/// every file; a name is renamed unless a macro makes that very name.
#[test]
fn macros_are_named_and_followed() {
    const DEFS: &str = "\
`define WIDTH 8
`define SIG en
`define BUSY(x) x``sy
`define PAIR(n) .n(n)
";
    const M1: &str = "\
module m1 (input logic en, output logic o);
  logic busy;
  assign o = en & busy;
endmodule
";
    const M2: &str = "\
`include \"defs.svh\"
module m2 (input logic en, output logic o);
  logic [`WIDTH-1:0] bus;
  logic `BUSY(bu);
  logic d;
  assign o = `SIG & busy;
  m1 u (`PAIR(en), .o(d));
`ifdef WIDTH
  assign bus = '0;
`endif
endmodule
";
    let files = [("defs.svh", DEFS), ("m1.sv", M1), ("m2.sv", M2)];
    let (dir, mut client) = vnav_setup(&files);
    let uri = |name: &str| url(&dir.path().join(name));
    let (defs, m1, m2) = (uri("defs.svh"), uri("m1.sv"), uri("m2.sv"));
    let used = || find(&m2, M2, "`WIDTH", 0, 1);
    let hover = client.request("textDocument/hover", used());
    assert_eq!(
        hover["contents"]["value"],
        "macro `WIDTH`\n\n```systemverilog\n`define WIDTH 8\n```"
    );
    let found = client.request("textDocument/definition", used());
    assert_eq!(places(&found), [place("defs.svh", 0)]);
    let mut params = find(&m2, M2, "ifdef WIDTH", 0, 6);
    params["context"] = json!({ "includeDeclaration": true });
    let found = client.request("textDocument/references", params);
    assert_eq!(
        places(&found),
        [place("defs.svh", 0), place("m2.sv", 2), place("m2.sv", 7)]
    );
    let edit = rename(&mut client, used(), "BITS");
    assert!(apply(DEFS, &edit, &defs).starts_with("`define BITS 8\n`define SIG en\n"));
    let renamed = apply(M2, &edit, &m2);
    assert!(renamed.contains("logic [`BITS-1:0] bus;"), "{renamed}");
    assert!(renamed.contains("`ifdef BITS\n"), "{renamed}");
    let refused = |client: &mut Client, position: Value, new_name: &str| {
        let mut params = position;
        params["newName"] = json!(new_name);
        client.request_error("textDocument/rename", params)
    };
    assert_eq!(
        refused(&mut client, used(), "SIG"),
        "cannot rename to `SIG`: a macro of that name is already there"
    );
    assert_eq!(
        refused(&mut client, used(), "ifdef"),
        "`ifdef` is a compiler directive"
    );

    // The macros of `m2` make `en` and `busy` for `m2`, not for `m1`.
    let edit = rename(&mut client, find(&m1, M1, "busy", 0, 0), "active");
    assert_eq!(edit_lines(&edit, &m1), [1, 2]);
    assert_eq!(edit["changes"].as_object().unwrap().len(), 1);
    assert_eq!(
        refused(&mut client, find(&m2, M2, "en,", 0, 0), "enable"),
        "`m2.sv` names `en` from a macro, which renaming does not change"
    );
    // `PAIR(en)` names the port of `m1` and the signal of `m2` at once.
    assert_eq!(
        refused(&mut client, find(&m1, M1, "en,", 0, 0), "enable"),
        "`m2.sv` names `en` from a macro, which renaming does not change"
    );
    // Where a macro makes the name is a place that names it.
    let mut params = find(&m2, M2, "en,", 0, 0);
    params["context"] = json!({ "includeDeclaration": true });
    let found = client.request("textDocument/references", params);
    assert_eq!(
        places(&found),
        [place("m2.sv", 1), place("m2.sv", 5), place("m2.sv", 6)]
    );
}

/// Formatting a Verilog file reads the headers it includes as they are in
/// the editor: whether a macro takes arguments decides the space after
/// its name.
#[test]
fn formatting_reads_the_unsaved_header() {
    const TOP: &str = "\
`include \"defs.svh\"
module top (input logic a, output logic y);
  assign y = `SEL (a);
endmodule
";
    let files = [("defs.svh", "`define SEL(x) x\n"), ("top.sv", TOP)];
    let (dir, mut client) = vnav_setup(&files);
    let top = url(&dir.path().join("top.sv"));
    let defs = url(&dir.path().join("defs.svh"));
    let formatted = |client: &mut Client| {
        let edits = client.request(
            "textDocument/formatting",
            json!({ "textDocument": { "uri": top }, "options": { "tabSize": 2, "insertSpaces": true } }),
        );
        apply(TOP, &json!({ "changes": { top.as_str(): edits } }), &top)
    };
    assert!(formatted(&mut client).contains("assign y = `SEL(a);"));
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": defs, "languageId": "systemverilog", "version": 1, "text": "`define SEL 1 &\n" } }),
    );
    assert!(formatted(&mut client).contains("assign y = `SEL (a);"));
}

/// A change of an included file, in the editor or on disk, parses the
/// files that include it again.
#[test]
fn editing_a_header_parses_the_files_that_include_it() {
    const TOP: &str = "\
`include \"defs.svh\"
module top (input logic a, output logic y);
`ifdef USE_A
  assign y = a;
`else
  assign y = ;
`endif
endmodule
";
    const DEFS: &str = "`define USE_A\n";
    let files = [("inc/defs.svh", DEFS), ("top.sv", TOP)];
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("inc")).unwrap();
    // The header is not a file of the project.
    let config = format!(
        "{LEGACY_FORMAT}[project]\nexclude = [\"inc/**\"]\n\
         [verilog]\nmode = \"full\"\ninclude_dirs = [\"inc\"]\n"
    );
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let mut client = Client::start(dir.path());
    let top = url(&dir.path().join("top.sv"));
    let defs = url(&dir.path().join("inc/defs.svh"));
    // The files that include a header are parsed once its changes pause,
    // while requests are answered.
    let errors = |client: &mut Client, wanted: &[u64]| {
        let mut lines = Vec::new();
        for _ in 0..400 {
            let found = client.diagnostics(&top);
            let syntax = found.iter().filter(|d| d["code"] == "syntax/error");
            lines = syntax
                .map(|d| d["range"]["start"]["line"].as_u64().unwrap())
                .collect();
            if lines == wanted {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("syntax errors on lines {lines:?}, not {wanted:?}");
    };
    errors(&mut client, &[]);

    // The header as it is in the editor, not yet saved.
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": defs, "languageId": "systemverilog", "version": 1, "text": DEFS } }),
    );
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": defs, "version": 2 }, "contentChanges": [{ "text": "\n" }] }),
    );
    errors(&mut client, &[5]);
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": defs, "version": 3 }, "contentChanges": [{ "text": DEFS }] }),
    );
    errors(&mut client, &[]);
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": defs } }),
    );

    // The header changed on disk.
    std::fs::write(dir.path().join("inc/defs.svh"), "\n").unwrap();
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": defs, "type": 2 }] }),
    );
    errors(&mut client, &[5]);
}

/// Verilog documents get lint problems, their fixes and comments that
/// silence them in `//` comments.
#[test]
fn verilog_problems_and_fixes() {
    let mut world = verilog_world();
    let path = std::env::temp_dir().join("vfl_verilog_problems.sv");
    let text = "module m (input wire clk, input wire d, output reg q);\n  \
                always @(posedge clk) q = d;\nendmodule\n";
    world.set_text(path.clone(), text.into());
    let problems = vfl_lsp::editor::problems(&mut world);
    let rules: Vec<&str> = problems.iter().map(|p| p.rule).collect();
    assert_eq!(rules, ["verilog/blocking-in-clocked"], "{problems:?}");
    let at = text.find(" = d").unwrap() + 1;
    let fixes = vfl_lsp::editor::quick_fixes(&mut world, &path, at, at);
    let titles: Vec<&str> = fixes.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Use a non-blocking assignment (may change behavior)",
            "Ignore `verilog/blocking-in-clocked` on this line",
            "Ignore `verilog/blocking-in-clocked` in this file",
        ]
    );
    assert_eq!(fixes[0].edits, [(at..at + 1, "<=".to_owned())]);
    assert_eq!(
        fixes[1].edits[0].1,
        "  // vfl-ignore verilog/blocking-in-clocked"
    );
}

const ASSOCIATE_SUB: &str = "\
entity sub is
  generic (N : natural; M : natural := 2);
  port (a : in bit; b : in bit; c : in bit := '0'; y : out bit; z : out bit);
end entity;
architecture rtl of sub is
begin
end architecture;
";

const ASSOCIATE_TOP: &str = "\
entity top is
end entity;
architecture rtl of top is
  signal a, b, y, z : bit;
begin
  u1 : entity work.sub generic map (N => 3) port map (a => a, y => y);
  u2 : entity work.sub
    generic map (
      N => 1
    )
    port map (
      a     => a,
      y     => y,
      inst  => open
    );
  u3 : entity work.sub;
  u4 : entity work.sub generic map (5) port map (a, open, open, y);
end architecture;
";

#[test]
fn quick_fixes_associate_left_out_ports() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("sub.vhd"), ASSOCIATE_SUB).unwrap();
    std::fs::write(dir.path().join("top.vhd"), ASSOCIATE_TOP).unwrap();
    let top = url(&dir.path().join("top.vhd"));
    let mut client = Client::start(dir.path());
    let resolve = |client: &mut Client, fixes: &[Value], title: &str| {
        let action = fix(fixes, title);
        // Worked out when chosen.
        assert!(action.get("edit").is_none(), "{action}");
        let action = client.request("codeAction/resolve", action.clone());
        apply(ASSOCIATE_TOP, &action["edit"], &top)
    };

    // On one line: added on the line.
    let fixes = quick_fixes(&mut client, &top, 5);
    assert_eq!(fix(&fixes, "Associate port `b`")["isPreferred"], true);
    let fixed = resolve(&mut client, &fixes, "Associate port `b`");
    assert!(
        fixed.contains("port map (a => a, b => b, y => y);"),
        "{fixed}"
    );
    let fixed = resolve(&mut client, &fixes, "Associate every port");
    // Any port without an object of its name is left open.
    assert!(
        fixed.contains("port map (a => a, b => b, c => open, y => y, z => z);"),
        "{fixed}"
    );

    // One per line, aligned: the arrows stay aligned.
    let fixes = quick_fixes(&mut client, &top, 10);
    let fixed = resolve(&mut client, &fixes, "Associate port `b`");
    assert!(
        fixed.contains(
            "      a     => a,\n      b     => b,\n      y     => y,\n      inst  => open\n    );"
        ),
        "{fixed}"
    );

    // No map at all: one for each.
    let fixes = quick_fixes(&mut client, &top, 15);
    let fixed = resolve(&mut client, &fixes, "Associate generic `N`");
    assert!(
        fixed.contains("  u3 : entity work.sub\n    generic map (\n      N => open\n    );"),
        "{fixed}"
    );
    let fixed = resolve(&mut client, &fixes, "Associate ports `a`, `b`");
    assert!(
        fixed.contains(
            "  u3 : entity work.sub\n    port map (\n      a => a,\n      b => b\n    );"
        ),
        "{fixed}"
    );

    // Positional associations count.
    let fixes = quick_fixes(&mut client, &top, 16);
    assert!(
        fixes
            .iter()
            .all(|f| !f["title"].as_str().unwrap().starts_with("Associate")),
        "{fixes:#?}"
    );
}

const ASSOCIATE_FORMATTED: &str = "\
entity top is
end entity;
architecture rtl of top is
  signal a, y : bit;
begin
  u2 : entity work.sub
    generic map (
      N => 1
    )
    port map (
      a => a
    , y => y
    );
  u3 : entity work.sub;
end architecture;
";

/// In a formatted file the fix keeps it formatted (here with leading
/// commas), in the editors that link vfl too.
#[test]
fn associating_ports_keeps_the_format() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[format]\nassociation_separator = \"leading\"\nindent = 2\n\
         [format.align]\nscope = \"contiguous\"\nsemicolon = false\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("sub.vhd"),
        ASSOCIATE_SUB.replace("z : out bit", "long_name : out bit"),
    )
    .unwrap();
    let path = dir.path().join("top.vhd");
    std::fs::write(&path, ASSOCIATE_FORMATTED).unwrap();
    let mut world = vfl_lsp::World::new(dir.path());
    let fixed = |world: &mut vfl_lsp::World, at: usize, title: &str| {
        let fixes = vfl_lsp::editor::quick_fixes(world, &path, at, at);
        let fix = fixes
            .iter()
            .find(|f| f.title == title)
            .unwrap_or_else(|| panic!("no fix `{title}`"));
        let mut text = ASSOCIATE_FORMATTED.to_owned();
        for (range, new) in fix.edits.iter().rev() {
            text.replace_range(range.clone(), new);
        }
        text
    };

    let at = ASSOCIATE_FORMATTED.find("a => a").unwrap();
    let text = fixed(&mut world, at, "Associate every port");
    assert!(
        text.contains(
            "    port map (
      a         => a
    , b         => open
    , c         => open
    , y         => y
    , long_name => open
    );"
        ),
        "{text}"
    );

    let at = ASSOCIATE_FORMATTED.find("u3").unwrap();
    let text = fixed(&mut world, at, "Associate ports `a`, `b`");
    assert!(
        text.contains(
            "  u3 : entity work.sub\n    port map (\n      a => a\n    , b => open\n    );"
        ),
        "{text}"
    );

    // Configured to name the required ones, to be filled in.
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[format]\nassociation_separator = \"leading\"\nindent = 2\n\
         [format.align]\nscope = \"contiguous\"\nsemicolon = false\n\
         [lint.rules]\n\"sema/unassociated-port\" = { undeclared = \"name\" }\n",
    )
    .unwrap();
    let mut world = vfl_lsp::World::new(dir.path());
    let text = fixed(&mut world, at, "Associate ports `a`, `b`");
    assert!(
        text.contains("  u3 : entity work.sub\n    port map (\n      a => a\n    , b => b\n    );"),
        "{text}"
    );

    // A placeholder wins over both, so nothing is left to compile by mistake.
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[format]\nassociation_separator = \"leading\"\nindent = 2\n\
         [format.align]\nscope = \"contiguous\"\nsemicolon = false\n\
         [generate]\nplaceholder = \"TODO\"\n\
         [lint.rules]\n\"sema/unassociated-port\" = { undeclared = \"name\" }\n",
    )
    .unwrap();
    let mut world = vfl_lsp::World::new(dir.path());
    let text = fixed(&mut world, at, "Associate ports `a`, `b`");
    assert!(
        text.contains(
            "  u3 : entity work.sub\n    port map (\n      a => a\n    , b => TODO\n    );"
        ),
        "{text}"
    );
}

/// The editor's settings win over the config file for the keys they set,
/// and become its `vfl.toml` on request.
#[test]
fn editor_settings_override_the_config_file() {
    let dir = tempfile::tempdir().unwrap();
    if !vfl_config::config_chain(dir.path()).unwrap().is_empty() {
        return; // A stray config above the temporary directory.
    }
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    let path = dir.path().join("a.vhd");
    let text = "entity a is\nend entity;\narchitecture rtl of a is\n  signal s : bit;\nbegin\nend architecture;\n";
    std::fs::write(&path, text).unwrap();
    let uri = url(&path);
    let mut client = Client::start_with(
        dir.path(),
        json!({ "config": { "lint": { "preset": "none" }, "format": { "style": "classic" } } }),
    );
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri, "languageId": "vhdl", "version": 0, "text": text } }),
    );
    assert_eq!(client.diagnostics(&uri), Vec::<Value>::new());
    let edits = client.request(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }),
    );
    assert!(edits.to_string().contains("ENTITY"), "{edits}");

    // A settings change applies right away.
    client.notify(
        "workspace/didChangeConfiguration",
        json!({ "settings": { "config": { "lint": { "preset": "strict" } } } }),
    );
    let rules: Vec<Value> = client
        .diagnostics(&uri)
        .iter()
        .map(|d| d["code"].clone())
        .collect();
    assert!(rules.contains(&json!("sema/unused-signal")), "{rules:?}");

    // The settings in effect, as a config file.
    let generated = client.request("vfl/projectConfig", Value::Null);
    assert_eq!(generated["exists"], json!(false));
    let target = dir.path().join("vfl.toml");
    assert_eq!(generated["path"], json!(target));
    let text = generated["text"].as_str().unwrap();
    assert!(text.contains("preset = \"strict\""), "{text}");
    let actions = client.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri },
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
            "context": { "diagnostics": [], "only": ["source.vfl.generateConfig"] },
        }),
    );
    let action = actions[0].clone();
    assert_eq!(action["kind"], json!("source.vfl.generateConfig"));
    let resolved = client.request("codeAction/resolve", action);
    let changes = &resolved["edit"]["documentChanges"];
    assert_eq!(changes[0]["kind"], json!("create"));
    assert_eq!(changes[1]["edits"][0]["newText"], json!(text));

    // The editor's settings still win over the file once written...
    std::fs::write(&target, "[lint]\npreset = \"none\"\n").unwrap();
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": url(&target), "type": 1 }] }),
    );
    let rules: Vec<Value> = client
        .diagnostics(&uri)
        .iter()
        .map(|d| d["code"].clone())
        .collect();
    assert!(rules.contains(&json!("sema/unused-signal")), "{rules:?}");
    // ... and without settings of the editor's, the file decides.
    client.notify(
        "workspace/didChangeConfiguration",
        json!({ "settings": { "config": {} } }),
    );
    assert_eq!(client.diagnostics(&uri), Vec::<Value>::new());
    let generated = client.request("vfl/projectConfig", Value::Null);
    assert_eq!(generated["exists"], json!(true));
    let actions = client.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri },
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
            "context": { "diagnostics": [], "only": ["source.vfl.generateConfig"] },
        }),
    );
    assert_eq!(actions, json!([]));
}

/// "Insert or update file header" writes the `[header]` template with the
/// file's git history, once chosen.
#[test]
fn file_header_action() {
    let dir = tempfile::tempdir().unwrap();
    if !vfl_config::config_chain(dir.path()).unwrap().is_empty() {
        return; // A stray config above the temporary directory.
    }
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .current_dir(dir.path())
            .args(["-c", "user.name=Ada", "-c", "user.email=ada@example.com"])
            .args(args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };
    if !git(&["init", "-q"]) {
        return; // No git.
    }
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[header]\ntemplate = \"\"\"\n-- File: {file}\n-- History:\n{history}\n\"\"\"\nhistory = \"--   {author}: {subject}\"\nupdate_on_save = true\n",
    )
    .unwrap();
    let path = dir.path().join("a.vhd");
    let text = "entity a is\nend entity;\n";
    std::fs::write(&path, text).unwrap();
    assert!(git(&["add", "-A"]) && git(&["commit", "-qm", "first"]));
    let uri = url(&path);
    let mut client = Client::start(dir.path());
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri, "languageId": "vhdl", "version": 0, "text": text } }),
    );
    client.diagnostics(&uri);
    let actions = client.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri },
            "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } },
            "context": { "diagnostics": [], "only": ["source.vfl.header"] },
        }),
    );
    let action = actions[0].clone();
    assert_eq!(action["kind"], json!("source.vfl.header"));
    assert!(action.get("edit").is_none_or(Value::is_null), "{action}");
    let resolved = client.request("codeAction/resolve", action);
    let edit = &resolved["edit"]["changes"][uri.as_str()][0];
    assert_eq!(
        edit["newText"],
        json!("-- File: a.vhd\n-- History:\n--   Ada: first\n\n")
    );
    // The same edit before a save, with `update_on_save`.
    let edits = client.request(
        "textDocument/willSaveWaitUntil",
        json!({ "textDocument": { "uri": uri }, "reason": 1 }),
    );
    assert_eq!(edits[0]["newText"], edit["newText"], "{edits}");
}

/// Multi-byte text before names: no-break spaces (two bytes, one UTF-16
/// unit), an ideographic space (three bytes), accents and an emoji (four
/// bytes, a UTF-16 surrogate pair).
const UNICODE: &str = concat!(
    "entity u is\nend entity;\narchitecture rtl of u is\n",
    "  -- caf\u{e9} \u{4e2d}\u{6587} \u{1f600}\n",
    "  function f(a : integer;\n",
    " \u{a0}\u{a0}b : integer)\n",
    " \u{a0}return integer is\n",
    "  begin\n    return a + b;\n  end function;\n",
    "  constant s : string := \"\u{e9}t\u{e9}\";\n",
    "  constant s2 : string := \"\u{e9}\u{1f600}\" & s;\n",
    "begin\n",
    "\u{3000}assert f(1, 2) = 3; -- \u{1f600}\n",
    "end architecture;\n",
);

/// The LSP position (UTF-16) of the `nth` occurrence of `needle`, plus
/// `delta` bytes.
fn find_utf16(uri: &str, text: &str, needle: &str, nth: usize, delta: usize) -> Value {
    let offset = text.match_indices(needle).nth(nth).unwrap().0 + delta;
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..offset].matches('\n').count() as u32;
    at(
        uri,
        line,
        text[line_start..offset].encode_utf16().count() as u32,
    )
}

/// Applies the edits of a workspace edit, with UTF-16 positions.
fn apply_utf16(original: &str, edit: &Value, uri: &str) -> String {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(original.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let offset = |p: &Value| {
        let mut at = starts[p["line"].as_u64().unwrap() as usize];
        let mut units = p["character"].as_u64().unwrap() as usize;
        for c in original[at..].chars() {
            if units == 0 {
                break;
            }
            units -= c.len_utf16();
            at += c.len_utf8();
        }
        at
    };
    let mut edits: Vec<(usize, usize, String)> = edit["changes"][uri]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                offset(&e["range"]["start"]),
                offset(&e["range"]["end"]),
                e["newText"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut text = original.to_owned();
    for (start, end, new) in edits {
        text.replace_range(start..end, &new);
    }
    text
}

#[test]
fn positions_on_lines_with_multi_byte_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("u.vhd");
    std::fs::write(&path, UNICODE).unwrap();
    let uri = url(&path);
    let mut client = Client::start(dir.path());

    // A function whose declaration continues on lines indented with
    // no-break spaces: the hover re-indents it (it crashed the server).
    let call = find_utf16(&uri, UNICODE, "f(1", 0, 0);
    assert_eq!(call["position"], json!({ "line": 13, "character": 8 }));
    let hover = client.request("textDocument/hover", call.clone());
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(
        value.contains("function f(a : integer;\n\u{a0}b : integer)\nreturn integer is\n"),
        "{value}"
    );
    assert_eq!(hover["range"]["start"], call["position"]);

    // `s` after an emoji: one more UTF-16 unit than characters.
    let s = find_utf16(&uri, UNICODE, "& s;", 0, 2);
    let hover = client.request("textDocument/hover", s.clone());
    assert_eq!(hover["range"]["start"], s["position"]);
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(value.contains("constant s : string"), "{value}");

    // Semantic tokens start at UTF-16 columns.
    let full = client.request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": uri } }),
    );
    let tokens = decode(&full["data"]);
    for position in [&s["position"], &call["position"]] {
        let (line, character) = (position["line"].as_u64(), position["character"].as_u64());
        assert!(
            tokens
                .iter()
                .any(|t| Some(t[0]) == line && Some(t[1]) == character && t[2] == 1),
            "{position} in {tokens:?}"
        );
    }

    // Renaming `s` edits its declaration and the use after the emoji.
    let edit = rename(&mut client, s, "text");
    assert_eq!(
        apply_utf16(UNICODE, &edit, &uri),
        UNICODE
            .replace("constant s :", "constant text :")
            .replace("& s;", "& text;")
    );
}

const CASE_TOP: &str = "library ieee;
use ieee.std_logic_1164.all;
entity cases is
  port (s : in std_logic; q : out std_logic);
end entity;
architecture rtl of cases is
  type state_t is (idle, run, done);
  signal state : state_t;
begin
  process (all)
  begin
    case state is
      when idle => q <= '0';
    end case;
    case s is
      when '0' => q <= '1';
    end case;
  end process;
end architecture;
";

#[test]
fn quick_fixes_add_missing_case_alternatives() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "").unwrap();
    std::fs::write(dir.path().join("cases.vhd"), CASE_TOP).unwrap();
    let uri = url(&dir.path().join("cases.vhd"));
    let mut client = Client::start(dir.path());

    let fixes = quick_fixes(&mut client, &uri, 11);
    let add = fix(
        &fixes,
        "Add `when` alternatives for the 2 missing choices (may change behavior)",
    );
    assert!(
        apply(CASE_TOP, &add["edit"], &uri).contains(
            "      when idle => q <= '0';\n      when run => null;\n      when done => null;\n    end case;"
        )
    );
    // `std_logic` has 9 values: `when others`.
    let fixes = quick_fixes(&mut client, &uri, 14);
    let others = fix(&fixes, "Add `when others => null;` (may change behavior)");
    assert!(
        apply(CASE_TOP, &others["edit"], &uri)
            .contains("      when '0' => q <= '1';\n      when others => null;\n    end case;")
    );
}

#[test]
fn quick_fixes_name_every_state_or_remove_the_unused_ones() {
    const FSM: &str = "library ieee;
use ieee.std_logic_1164.all;
entity fsm is
  port (clk, go : in std_logic);
end entity;
architecture rtl of fsm is
  type state_t is (IDLE, RUN, SPARE, DONE);
  signal state : state_t;
begin
  process (clk)
  begin
    if rising_edge(clk) then
      case state is
        when IDLE => if go = '1' then state <= RUN; end if;
        when others => state <= IDLE;
      end case;
    end if;
  end process;
end architecture;
";
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "").unwrap();
    std::fs::write(dir.path().join("fsm.vhd"), FSM).unwrap();
    let uri = url(&dir.path().join("fsm.vhd"));
    let mut client = Client::start(dir.path());

    let fixes = quick_fixes(&mut client, &uri, 6);
    let add = fix(
        &fixes,
        "Add `when RUN | SPARE | DONE`, doing what `when others` does",
    );
    assert!(apply(FSM, &add["edit"], &uri).contains(
        "        when RUN | SPARE | DONE => state <= IDLE;\n        when others => state <= IDLE;"
    ));
    // The line has three findings: each fix is offered once.
    let titles: Vec<&str> = fixes.iter().filter_map(|f| f["title"].as_str()).collect();
    let mut unique = titles.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(titles.len(), unique.len(), "{titles:#?}");
    let remove = fix(
        &fixes,
        "Remove the unused state `SPARE` from `state_t` (may change behavior)",
    );
    assert!(apply(FSM, &remove["edit"], &uri).contains("type state_t is (IDLE, RUN, DONE);"));
    let all = fix(
        &fixes,
        "Remove the 2 unused states from `state_t` (may change behavior)",
    );
    assert!(apply(FSM, &all["edit"], &uri).contains("type state_t is (IDLE, RUN);"));
}

/// A hierarchy as indented lines: `label: name(architecture)`, with
/// the kind of grouping nodes and the flags of the others.
fn outline(nodes: &Value) -> String {
    fn walk(nodes: &Value, depth: usize, out: &mut String) {
        for node in nodes.as_array().unwrap() {
            let mut line = format!("{}{}", "  ".repeat(depth), node["label"].as_str().unwrap());
            match node["kind"].as_str().unwrap() {
                "generate" | "block" => {
                    line += &format!(" [{}", node["kind"].as_str().unwrap());
                    if let Some(detail) = node["detail"].as_str() {
                        line += &format!(" {detail}");
                    }
                    line += "]";
                }
                kind => {
                    if kind == "instance" {
                        line += &format!(": {}", node["name"].as_str().unwrap());
                    }
                    if let Some(arch) = node["architecture"].as_str() {
                        line += &format!("({arch})");
                    }
                    for flag in ["unresolved", "recursive", "truncated", "testbench"] {
                        if node[flag] == true {
                            line += &format!(" {flag}");
                        }
                    }
                }
            }
            out.push_str(&line);
            out.push('\n');
            walk(&node["children"], depth + 1, out);
        }
    }
    let mut out = String::new();
    walk(nodes, 0, &mut out);
    out
}

#[test]
fn design_hierarchy_of_the_uart_example() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/uart");
    let root = std::fs::canonicalize(root).unwrap();
    let mut client = Client::start(&root);

    let tree = client.request("vfl/hierarchy", json!({}));
    assert_eq!(
        outline(&tree["roots"]),
        "tb_uart(sim) testbench\n\
         \x20 dut: uart(rtl)\n\
         \x20   tx_fifo: fifo(rtl)\n\
         \x20   transmitter: uart_tx(rtl)\n\
         \x20   receiver: uart_rx(rtl)\n\
         \x20   error_sync: pulse_sync(rtl)\n\
         \x20   rx_fifo: fifo(rtl)\n"
    );
    let entities: Vec<(&str, bool)> = tree["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap(), e["top"] == true))
        .collect();
    assert_eq!(
        entities,
        [
            ("fifo", false),
            ("pulse_sync", false),
            ("tb_uart", true),
            ("uart", false),
            ("uart_rx", false),
            ("uart_tx", false),
        ]
    );

    // Each instance points at its label, and at the entity it binds to.
    let dut = &tree["roots"][0]["children"][0];
    assert_eq!(dut["unitKind"], "entity");
    assert_eq!(dut["library"], "work");
    assert_eq!(dut["location"]["uri"], url(&root.join("tb/tb_uart.vhd")));
    assert_eq!(
        dut["location"]["range"]["start"],
        json!({ "line": 21, "character": 4 })
    );
    assert_eq!(
        dut["entityLocation"]["uri"],
        url(&root.join("rtl/uart.vhd"))
    );
    assert_eq!(dut["entityLocation"]["range"]["start"]["line"], 16);
    assert_eq!(dut["architectureLocation"]["range"]["start"]["line"], 43);

    // Without testbenches, what they instantiate is the top.
    let tree = client.request("vfl/hierarchy", json!({ "testbenches": false }));
    assert_eq!(tree["roots"].as_array().unwrap().len(), 1);
    assert_eq!(tree["roots"][0]["label"], "uart");
    assert_eq!(tree["roots"][0]["children"].as_array().unwrap().len(), 5);

    // A chosen top, by name or library and name.
    let tree = client.request("vfl/hierarchy", json!({ "top": "work.UART_TX" }));
    assert_eq!(outline(&tree["roots"]), "uart_tx(rtl)\n");
    let tree = client.request("vfl/hierarchy", json!({ "top": "nothing" }));
    assert_eq!(tree["roots"], json!([]));
    assert_eq!(tree["message"], "no entity `nothing` in the project");
}

const HIER_LEAF: &str = "entity leaf is\n  port (a : in bit);\nend entity;\n\
architecture rtl of leaf is\nbegin\nend architecture;\n\
architecture fast of leaf is\nbegin\nend architecture;\n\
configuration leaf_cfg of leaf is\n  for rtl\n  end for;\nend configuration;\n";

const HIER_TOP: &str = "entity top is\n  port (a : in bit);\nend entity;\n\
architecture rtl of top is\n\
  component leaf is port (a : in bit); end component;\n\
  component black_box is port (a : in bit); end component;\n\
begin\n\
  gen : for i in 0 to 3 generate\n\
    u_leaf : leaf port map (a => a);\n\
  end generate;\n\
  g2 : if true generate\n\
    u1 : entity work.leaf(rtl) port map (a => a);\n\
  else generate\n\
    u2 : configuration work.leaf_cfg port map (a => a);\n\
  end generate;\n\
  b : block begin\n\
    u3 : entity work.missing;\n\
    u4 : black_box port map (a => a);\n\
  end block;\n\
  self : entity work.top port map (a => a);\n\
end architecture;\n";

#[test]
fn design_hierarchy_groups_generates_and_flags_unresolved_instances() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "").unwrap();
    std::fs::write(dir.path().join("leaf.vhd"), HIER_LEAF).unwrap();
    std::fs::write(dir.path().join("top.vhd"), HIER_TOP).unwrap();
    let mut client = Client::start(dir.path());

    // `top` instantiates itself: it is still a top, not expanded twice.
    let tree = client.request("vfl/hierarchy", Value::Null);
    assert_eq!(
        outline(&tree["roots"]),
        "top(rtl)\n\
         \x20 gen [generate for i in 0 to 3]\n\
         \x20   u_leaf: leaf(fast)\n\
         \x20 g2 [generate if true]\n\
         \x20   u1: leaf(rtl)\n\
         \x20   u2: leaf(rtl)\n\
         \x20 b [block]\n\
         \x20   u3: missing unresolved\n\
         \x20   u4: black_box unresolved\n\
         \x20 self: top(rtl) recursive\n"
    );
    let g2 = &tree["roots"][0]["children"][1];
    assert_eq!(g2["children"][0]["unitKind"], "entity");
    assert_eq!(g2["children"][1]["unitKind"], "configuration");
    assert_eq!(
        tree["roots"][0]["children"][0]["children"][0]["unitKind"],
        "component"
    );
}

const NAV_PKG: &str = "\
package util is
  type pair is record
    lo : bit;
  end record pair;
  function f(a : integer; b : bit) return integer;
  procedure p(x : integer);
end package util;
package body util is
  function f(a : integer; b : bit) return integer is
  begin
    return a;
  end function f;
  procedure p(x : integer) is
    variable v : integer;
  begin
    v := f(x, '1');
  end procedure p;
end package body util;
";

const NAV_SUB: &str = "\
entity sub is
  generic (w : natural := 1);
  port (i : in bit; o : out bit);
end entity sub;
architecture rtl of sub is
begin
  o <= i;
end architecture rtl;
";

const NAV_TOP: &str = "\
use work.util.all;
entity top is
end entity top;
architecture rtl of top is
  component sub is
    generic (w : natural := 1);
    port (i : in bit; o : out bit);
  end component;
  signal i, t : bit;
  signal n : integer;
  signal r : pair;
begin
  u1: entity work.sub generic map (2) port map (i, t);
  u2: sub port map (i => i, o => t);
  main: process
  begin
    n <= f(1, '0');
    p(n);
    wait;
  end process main;
end architecture rtl;
";

fn nav_setup(config: &str, options: Value) -> (tempfile::TempDir, Client, [String; 3]) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    std::fs::write(dir.path().join("util.vhd"), NAV_PKG).unwrap();
    std::fs::write(dir.path().join("sub.vhd"), NAV_SUB).unwrap();
    std::fs::write(dir.path().join("top.vhd"), NAV_TOP).unwrap();
    let client = Client::start_with(dir.path(), options);
    let uris = ["util.vhd", "sub.vhd", "top.vhd"].map(|f| url(&dir.path().join(f)));
    (dir, client, uris)
}

fn hints(client: &mut Client, uri: &str, lines: std::ops::Range<u32>) -> Vec<(u32, u32, String)> {
    let result = client.request(
        "textDocument/inlayHint",
        json!({
            "textDocument": { "uri": uri },
            "range": {
                "start": { "line": lines.start, "character": 0 },
                "end": { "line": lines.end, "character": 0 },
            },
        }),
    );
    result
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["position"]["line"].as_u64().unwrap() as u32,
                h["position"]["character"].as_u64().unwrap() as u32,
                h["label"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn hint_labels(client: &mut Client, uri: &str, lines: std::ops::Range<u32>) -> Vec<String> {
    hints(client, uri, lines)
        .into_iter()
        .map(|(_, _, l)| l)
        .collect()
}

#[test]
fn inlay_hints_name_positional_formals() {
    let (_dir, mut client, [util, _, top]) = nav_setup("", Value::Null);
    let all = hints(&mut client, &top, 0..30);
    let labels: Vec<&str> = all.iter().map(|(_, _, l)| l.as_str()).collect();
    // `i` is already the port's name; named associations need no hint.
    assert_eq!(labels, ["w:", "o:", "a:", "b:", "x:"], "{all:?}");
    assert_eq!(all[0], (12, 35, "w:".into()));
    // Only the lines asked for.
    let line = hints(&mut client, &top, 16..17);
    assert_eq!(line, [(16, 11, "a:".into()), (16, 14, "b:".into())]);
    let body = hints(&mut client, &util, 15..16);
    assert_eq!(body, [(15, 11, "a:".into()), (15, 14, "b:".into())]);

    // The project turns some off and port types on.
    let (_dir, mut client, [_, _, top]) = nav_setup(
        "[lsp.inlay_hints]\nparameters = false\nport_types = true\n",
        Value::Null,
    );
    assert_eq!(
        hint_labels(&mut client, &top, 12..14),
        ["w:", ": in bit", "o:", ": out bit", ": in bit", ": out bit"]
    );
    assert!(hints(&mut client, &top, 16..18).is_empty());

    // The editor's settings win over the project's.
    let (_dir, mut client, [_, _, top]) = nav_setup(
        "[lsp.inlay_hints]\nparameters = false\n",
        json!({ "inlayHints": { "parameters": true, "ports": false, "generics": false } }),
    );
    assert_eq!(hint_labels(&mut client, &top, 0..30), ["a:", "b:", "x:"]);
    client.notify(
        "workspace/didChangeConfiguration",
        json!({ "settings": { "inlayHints": { "parameters": false } } }),
    );
    assert_eq!(hint_labels(&mut client, &top, 0..30), ["w:", "o:"]);
}

/// File name, line and character of each location.
fn targets(result: &Value) -> Vec<(String, u64, u64)> {
    result
        .as_array()
        .map(|a| {
            a.iter()
                .map(|l| {
                    let uri = l["uri"].as_str().unwrap();
                    (
                        uri.rsplit('/').next().unwrap().to_owned(),
                        l["range"]["start"]["line"].as_u64().unwrap(),
                        l["range"]["start"]["character"].as_u64().unwrap(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn implementation_declaration_and_type_definition() {
    let (_dir, mut client, [util, sub, top]) = nav_setup("", Value::Null);
    let to = |file: &str, line, character| vec![(file.to_owned(), line, character)];
    let mut go = |method: &str, position: Value| targets(&client.request(method, position));
    // Entity to architecture, from its declaration and from an instance.
    let implementation = "textDocument/implementation";
    assert_eq!(go(implementation, at(&sub, 0, 8)), to("sub.vhd", 4, 13));
    let instance = find(&top, NAV_TOP, "work.sub", 0, 6);
    assert_eq!(go(implementation, instance), to("sub.vhd", 4, 13));
    // Component to entity.
    assert_eq!(go(implementation, at(&top, 13, 7)), to("sub.vhd", 0, 7));
    // Package to body, subprogram to body.
    assert_eq!(go(implementation, at(&top, 0, 10)), to("util.vhd", 7, 13));
    assert_eq!(go(implementation, at(&top, 16, 9)), to("util.vhd", 8, 11));

    // Body to declaration; architecture to entity.
    let declaration = "textDocument/declaration";
    assert_eq!(go(declaration, at(&util, 12, 12)), to("util.vhd", 5, 12));
    assert_eq!(go(declaration, at(&sub, 4, 14)), to("sub.vhd", 0, 7));

    // An object to its type; a record element to its type.
    let type_definition = "textDocument/typeDefinition";
    assert_eq!(go(type_definition, at(&top, 10, 9)), to("util.vhd", 1, 7));
    let element = go(type_definition, at(&util, 2, 4));
    assert!(element[0].0.ends_with("standard.vhd"), "{element:?}");
}

fn linked(client: &mut Client, uri: &str, line: u32, character: u32) -> Vec<(u64, u64)> {
    let r = client.request("textDocument/linkedEditingRange", at(uri, line, character));
    r["ranges"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|r| {
                    let start = &r["start"];
                    (
                        start["line"].as_u64().unwrap(),
                        start["character"].as_u64().unwrap(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn linked_editing_and_selection_ranges() {
    let (_dir, mut client, [util, sub, top]) = nav_setup("", Value::Null);
    // A label, from either end.
    assert_eq!(linked(&mut client, &top, 14, 3), [(14, 2), (19, 14)]);
    assert_eq!(linked(&mut client, &top, 19, 15), [(14, 2), (19, 14)]);
    // Units, subprogram bodies, record types.
    assert_eq!(linked(&mut client, &sub, 0, 8), [(0, 7), (3, 11)]);
    assert_eq!(linked(&mut client, &sub, 4, 13), [(4, 13), (7, 17)]);
    assert_eq!(linked(&mut client, &util, 12, 13), [(12, 12), (16, 16)]);
    assert_eq!(linked(&mut client, &util, 1, 8), [(1, 7), (3, 13)]);
    // Not a name with an `end` name.
    assert!(linked(&mut client, &top, 8, 9).is_empty());
    assert!(linked(&mut client, &sub, 4, 21).is_empty());

    let result = client.request(
        "textDocument/selectionRange",
        json!({
            "textDocument": { "uri": top },
            "positions": [{ "line": 16, "character": 11 }],
        }),
    );
    let mut chain = Vec::new();
    let mut node = &result[0];
    while !node.is_null() {
        let r = &node["range"];
        chain.push((
            r["start"]["line"].as_u64().unwrap(),
            r["start"]["character"].as_u64().unwrap(),
            r["end"]["line"].as_u64().unwrap(),
            r["end"]["character"].as_u64().unwrap(),
        ));
        node = &node["parent"];
    }
    // `1`, then the call, the assignment, the process, the architecture.
    assert_eq!(chain[0], (16, 11, 16, 12));
    for wanted in [
        (16, 9, 16, 18),
        (16, 4, 16, 19),
        (14, 2, 19, 19),
        (3, 0, 20, 21),
    ] {
        assert!(chain.contains(&wanted), "{wanted:?} not in {chain:?}");
    }
    for pair in chain.windows(2) {
        assert!(pair[0] != pair[1], "{chain:?}");
    }
}

#[test]
fn code_lenses_count_instances() {
    let (_dir, mut client, [_, sub, top]) = nav_setup("", Value::Null);
    let document = |uri: &str| json!({ "textDocument": { "uri": uri } });
    let lenses = client.request("textDocument/codeLens", document(&sub));
    let lenses = lenses.as_array().unwrap();
    assert_eq!(lenses.len(), 1);
    assert!(lenses[0].get("command").is_none());
    let resolved = client.request("codeLens/resolve", lenses[0].clone());
    // One entity instantiation, one through the component named after it.
    assert_eq!(resolved["command"]["title"], "2 instances");
    assert_eq!(resolved["command"]["command"], vfl_lsp::SHOW_REFERENCES);
    let arguments = &resolved["command"]["arguments"];
    assert_eq!(arguments[0], sub);
    assert_eq!(arguments[1], json!({ "line": 0, "character": 7 }));
    assert_eq!(
        targets(&arguments[2]),
        [
            ("top.vhd".to_owned(), 12, 18),
            ("top.vhd".to_owned(), 13, 6)
        ]
    );

    let lenses = client.request("textDocument/codeLens", document(&top));
    let mut titles = Vec::new();
    for lens in lenses.as_array().unwrap() {
        let resolved = client.request("codeLens/resolve", lens.clone());
        titles.push(resolved["command"]["title"].as_str().unwrap().to_owned());
    }
    // `top`, then the component.
    assert_eq!(titles, ["0 instances", "1 instance"]);
}

/// The name of the `key` item of each call, and how many ranges it has.
fn calls(calls: &Value, key: &str) -> Vec<(String, usize)> {
    calls
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c[key]["name"].as_str().unwrap().to_owned(),
                c["fromRanges"].as_array().unwrap().len(),
            )
        })
        .collect()
}

#[test]
fn call_hierarchy_of_subprograms_and_instances() {
    let (_dir, mut client, [util, sub, top]) = nav_setup("", Value::Null);

    // `f`, from a call: the item is its body.
    let items = client.request("textDocument/prepareCallHierarchy", at(&top, 16, 9));
    assert_eq!(items[0]["name"], "f");
    assert_eq!(items[0]["uri"], util);
    let selection = &items[0]["selectionRange"]["start"];
    assert_eq!(*selection, json!({ "line": 8, "character": 11 }));
    let incoming = client.request("callHierarchy/incomingCalls", json!({ "item": items[0] }));
    // By file: top.vhd, then util.vhd.
    assert_eq!(
        calls(&incoming, "from"),
        [("main".into(), 1), ("p".into(), 1)]
    );
    // What `p` calls, and what the process calls.
    let p = json!({ "item": incoming[1]["from"] });
    let outgoing = client.request("callHierarchy/outgoingCalls", p);
    assert_eq!(calls(&outgoing, "to"), [("f".into(), 1)]);
    let main = json!({ "item": incoming[0]["from"] });
    let outgoing = client.request("callHierarchy/outgoingCalls", main);
    assert_eq!(calls(&outgoing, "to"), [("f".into(), 1), ("p".into(), 1)]);

    // The instance tree: `top` instantiates `sub` twice.
    let items = client.request("textDocument/prepareCallHierarchy", at(&sub, 0, 8));
    assert_eq!(items[0]["name"], "sub");
    assert_eq!(items[0]["detail"], "architecture rtl");
    let incoming = client.request("callHierarchy/incomingCalls", json!({ "item": items[0] }));
    assert_eq!(calls(&incoming, "from"), [("top".into(), 2)]);
    let from = json!({ "item": incoming[0]["from"] });
    let outgoing = client.request("callHierarchy/outgoingCalls", from);
    assert_eq!(calls(&outgoing, "to"), [("sub".into(), 2)]);
    assert_eq!(outgoing[0]["to"]["uri"], sub);
}

#[test]
fn fixture_values_for_selected_constants() {
    let (dir, _, _) = setup();
    let text = "use work.pkg.all;\npackage fx is\n  \
constant c_a : bit_vector(width - 1 downto 0);\n  \
constant c_b : integer range 1 to 3 := 0;\nend package;\n";
    let path = dir.path().join("fx.vhd");
    std::fs::write(&path, text).unwrap();
    let uri = url(&path);
    let mut client = Client::start(dir.path());
    let request = |client: &mut Client, end_line: u32, end_character: u32| {
        client.request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri },
                "range": { "start": { "line": 2, "character": 4 }, "end": { "line": end_line, "character": end_character } },
                "context": { "diagnostics": [], "only": ["refactor.rewrite.fixture"] },
            }),
        )
    };
    let actions = request(&mut client, 3, 4);
    let action = &actions[0];
    assert_eq!(
        action["title"],
        "Generate fixture values for 2 declarations"
    );
    // The values are worked out when the action is chosen.
    assert!(action.get("edit").is_none(), "{action}");
    let action = client.request("codeAction/resolve", action.clone());
    let fixed = apply(text, &action["edit"], &uri);
    let lines: Vec<&str> = fixed.lines().collect();
    // `width` is 8, from another package.
    assert!(
        lines[2].starts_with("  constant c_a : bit_vector(width - 1 downto 0) := x\""),
        "{fixed}"
    );
    assert_eq!(
        lines[2].len(),
        "  constant c_a : bit_vector(width - 1 downto 0) := x\"00\";".len()
    );
    assert!(
        ["1;", "2;", "3;"]
            .iter()
            .any(|v| lines[3].ends_with(&format!(":= {v}"))),
        "{fixed}"
    );
    // Inside one declaration: that one only.
    assert_eq!(
        request(&mut client, 2, 6)[0]["title"],
        "Generate fixture value"
    );
    // Not for a caret alone, asked for at every move.
    assert_eq!(request(&mut client, 2, 4), json!([]));
}

const VASSIST_TOP: &str = "\
`include \"defs.svh\"
module top (
  input  logic clk,
  input  logic [7:0] din,
  bus_if.master bus,
  output logic [7:0] dout
);
  import my_pkg::*;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;
  pair_t pair;
  logic [7:0] mid;
  localparam int N = twice(DEPTH);
  function automatic logic [7:0] add(input logic [7:0] a, input logic [7:0] b);
    return a + b;
  endfunction
  task automatic show(input logic [7:0] value);
    $display(\"%d\", add(value, 8'd1));
  endtask
  sub #(8) u_pos (clk, din, mid);
  sub #(.W(8)) u_sub (.clk(clk), .d(din), .q(mid));
  vent u_v (clk, din, );
  assign dout = add(mid, din);
  initial begin : start
    show(din);
  end
  always_comb mid = add(din, 8'd0);
endmodule : top
";

/// The project of [`VNAV_FILES`] with [`VASSIST_TOP`] as its `top.sv`,
/// open in the editor.
fn vassist_setup(config: &str) -> (tempfile::TempDir, Client, String) {
    let dir = tempfile::tempdir().unwrap();
    let config = format!("{LEGACY_FORMAT}[verilog]\nmode = \"full\"\n{config}");
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    for (name, text) in VNAV_FILES {
        let text = if name == "top.sv" { VASSIST_TOP } else { text };
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let mut client = Client::start(dir.path());
    let top = url(&dir.path().join("top.sv"));
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": top, "languageId": "systemverilog", "version": 1, "text": VASSIST_TOP } }),
    );
    (dir, client, top)
}

/// The completions after `typed`, written on a line of its own before the
/// line that starts with `before` in `top.sv`.
fn vcomplete(client: &mut Client, top: &str, before: &str, typed: &str) -> Value {
    let at = VASSIST_TOP.find(before).unwrap();
    let text = format!("{}{typed}\n{}", &VASSIST_TOP[..at], &VASSIST_TOP[at..]);
    client.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": top, "version": 2 }, "contentChanges": [{ "text": text }] }),
    );
    let line = text[..at].matches('\n').count();
    let position = json!({ "line": line, "character": typed.len() });
    client.request(
        "textDocument/completion",
        json!({ "textDocument": { "uri": top }, "position": position }),
    )
}

#[test]
fn completion_in_verilog_files() {
    let (dir, mut client, top) = vassist_setup("");
    let item = |completion: &Value, label: &str| {
        let mut items = completion["items"].as_array().unwrap().iter();
        let found = items.find(|&i| i["label"] == label).cloned();
        found.unwrap_or_else(|| panic!("no {label} in {completion}"))
    };
    let sorted = |completion: &Value| {
        let mut labels = labels(&completion["items"]);
        labels.sort();
        labels
    };

    // A word of a module: what it declares and imports, the units of the
    // project in both languages, and the keywords.
    let found = vcomplete(&mut client, &top, "  assign dout", "  su");
    assert_eq!(found["isIncomplete"], false);
    for (label, detail) in [
        ("mid", "variable"),
        ("clk", "port"),
        ("N", "localparam"),
        ("add", "function"),
        ("show", "task"),
        ("pair_t", "type"),
        ("u_sub", "instance"),
        ("start", "block"),
        ("state_t", "type"),
        ("IDLE", "enum member"),
        ("twice", "function"),
        ("sub", "module"),
        ("top", "module"),
        ("my_pkg", "package"),
        ("bus_if", "interface"),
        ("vent", "entity"),
    ] {
        assert_eq!(item(&found, label)["detail"], detail, "{label}");
    }
    assert!(item(&found, "always_ff").get("detail").is_none());
    let all = labels(&found["items"]);
    // Not what a routine declares, nor a macro without its backtick.
    assert!(!all.iter().any(|l| l == "value" || l == "WIDTH"), "{all:?}");
    // Where a module can be instantiated, its name writes the instance.
    assert_eq!(
        item(&found, "sub")["insertText"],
        "sub #(\n  .W(W)\n) u_sub (\n  .clk(clk),\n  .d  (d),\n  .q  (q)\n);"
    );
    assert!(item(&found, "top").get("insertText").is_none());
    let found = vcomplete(&mut client, &top, "  assign dout", "  ven");
    assert_eq!(
        item(&found, "vent")["insertText"],
        "vent u_vent (\n  .clk(clk),\n  .a  (a),\n  .y  (y)\n);"
    );
    // With no word yet, the list is asked for again once there is one.
    let found = vcomplete(&mut client, &top, "  assign dout", "  ");
    assert_eq!(found["isIncomplete"], true);
    assert!(item(&found, "sub").get("insertText").is_none());
    // Not in a procedure, where the arguments of the routine are names.
    let found = vcomplete(&mut client, &top, "    return a + b;", "    su");
    assert!(item(&found, "sub").get("insertText").is_none());
    assert_eq!(item(&found, "a")["detail"], "argument");

    // What a package gives.
    let found = vcomplete(
        &mut client,
        &top,
        "  assign dout",
        "  assign dout = my_pkg::",
    );
    assert_eq!(sorted(&found), ["DEPTH", "IDLE", "RUN", "state_t", "twice"]);
    let found = vcomplete(
        &mut client,
        &top,
        "  assign dout",
        "  assign dout = my_pkg::tw",
    );
    assert_eq!(item(&found, "twice")["detail"], "function");

    // The ports and the parameters of an instance that are not connected
    // yet, of a module and of a VHDL entity.
    let found = vcomplete(&mut client, &top, "  assign dout", "  sub u2 (.");
    assert_eq!(labels(&found["items"]), ["clk", "d", "q"]);
    assert_eq!(item(&found, "d")["detail"], "input logic [W-1:0] d");
    let found = vcomplete(
        &mut client,
        &top,
        "  assign dout",
        "  sub u2 (.clk(clk), .q",
    );
    assert_eq!(labels(&found["items"]), ["d", "q"]);
    let found = vcomplete(&mut client, &top, "  assign dout", "  sub #(.");
    assert_eq!(labels(&found["items"]), ["W"]);
    assert_eq!(item(&found, "W")["detail"], "parameter int W = 8");
    let found = vcomplete(&mut client, &top, "  assign dout", "  vent u3 (.");
    assert_eq!(labels(&found["items"]), ["clk", "a", "y"]);
    assert_eq!(item(&found, "a")["detail"], "a : in STD_LOGIC_VECTOR");

    // The signals of an interface, the members of a `struct`, the
    // arguments of a call.
    let found = vcomplete(&mut client, &top, "  assign dout", "  assign dout = bus.");
    // Not the modport the port is already seen through.
    assert_eq!(sorted(&found), ["clk", "valid"]);
    let found = vcomplete(&mut client, &top, "  assign dout", "  assign dout = pair.");
    assert_eq!(labels(&found["items"]), ["hi", "lo"]);
    let found = vcomplete(
        &mut client,
        &top,
        "  assign dout",
        "  assign dout = add(.a(1), .",
    );
    assert_eq!(labels(&found["items"]), ["b"]);
    // Nothing is known of what follows another dot.
    let found = vcomplete(
        &mut client,
        &top,
        "  assign dout",
        "  assign dout = nothing.",
    );
    assert_eq!(found["items"], json!([]));

    // Macros and directives after a backtick, system tasks after a `$`.
    let found = vcomplete(&mut client, &top, "  assign dout", "  assign dout = `");
    assert_eq!(item(&found, "WIDTH")["detail"], "macro");
    assert!(labels(&found["items"]).contains(&"ifdef".to_owned()));
    let found = vcomplete(&mut client, &top, "  assign dout", "  assign dout = $cl");
    assert_eq!(item(&found, "$clog2")["detail"], "system task or function");
    assert!(!labels(&found["items"]).contains(&"mid".to_owned()));

    // A character that asks by itself: `:` after another one only, and
    // none of those of Verilog in a VHDL file.
    let typed = |client: &mut Client, uri: &str, line: u32, column: u32, character: &str| {
        let mut params = at(uri, line, column);
        params["context"] = json!({ "triggerKind": 2, "triggerCharacter": character });
        client.request("textDocument/completion", params)
    };
    vcomplete(
        &mut client,
        &top,
        "  assign dout",
        "  assign dout = mid ? 1 :",
    );
    assert_eq!(typed(&mut client, &top, 21, 24, ":"), Value::Null);
    vcomplete(
        &mut client,
        &top,
        "  assign dout",
        "  assign dout = my_pkg::",
    );
    let found = typed(&mut client, &top, 21, 24, ":");
    assert_eq!(found["items"].as_array().unwrap().len(), 5, "{found}");
    let wrap = url(&dir.path().join("wrap.vhd"));
    assert_eq!(typed(&mut client, &wrap, 3, 12, ":"), Value::Null);
    assert_eq!(typed(&mut client, &wrap, 3, 12, "$"), Value::Null);
    assert!(typed(&mut client, &wrap, 7, 17, ".").is_array());
}

#[test]
fn signature_help_in_verilog_files() {
    let (_dir, mut client, top) = vassist_setup("");
    let help = |client: &mut Client, needle: &str, delta: usize| {
        let position = find(&top, VASSIST_TOP, needle, 0, delta);
        let help = client.request("textDocument/signatureHelp", position);
        let label = help["signatures"][0]["label"].as_str().unwrap_or_default();
        (label.to_owned(), help["activeParameter"].as_u64())
    };
    let add = "function logic [7:0] add(input logic [7:0] a, input logic [7:0] b)";

    // The arguments of a function and of a task, of the file or of a
    // package.
    assert_eq!(help(&mut client, "add(mid, din)", 4), (add.into(), Some(0)));
    assert_eq!(help(&mut client, "add(mid, din)", 9), (add.into(), Some(1)));
    assert_eq!(
        help(&mut client, "show(din)", 5),
        ("task show(input logic [7:0] value)".into(), Some(0))
    );
    assert_eq!(
        help(&mut client, "twice(DEPTH)", 6),
        ("function int twice(input int a)".into(), Some(0))
    );
    // A call in the arguments of another.
    assert_eq!(
        help(&mut client, "add(value, 8'd1)", 11),
        (add.into(), Some(1))
    );
    let (label, _) = help(&mut client, "$display(", 9);
    assert_eq!(label, "");

    // The ports and the parameters of an instance, by position and by
    // name.
    let ports = "module sub (input logic clk, input logic [W-1:0] d, output logic [W-1:0] q)";
    assert_eq!(
        help(&mut client, "u_pos (clk, din", 12),
        (ports.into(), Some(1))
    );
    assert_eq!(help(&mut client, ".d(din)", 3), (ports.into(), Some(1)));
    assert_eq!(help(&mut client, ".q(mid)", 1), (ports.into(), Some(2)));
    assert_eq!(
        help(&mut client, "sub #(8)", 6),
        ("module sub #(parameter int W = 8)".into(), Some(0))
    );
    assert_eq!(
        help(&mut client, ".W(8)", 3),
        ("module sub #(parameter int W = 8)".into(), Some(0))
    );
    // Those of a VHDL entity, as a VHDL file shows them.
    let (label, active) = help(&mut client, "u_v (clk, din, )", 15);
    assert!(
        label.starts_with("entity vent port map (clk : in STD_LOGIC; a : in STD_LOGIC_VECTOR;"),
        "{label}"
    );
    assert_eq!(active, Some(2));
    // Where each is in the label.
    let position = find(&top, VASSIST_TOP, "show(din)", 0, 5);
    let found = client.request("textDocument/signatureHelp", position);
    assert_eq!(
        found["signatures"][0]["parameters"][0]["label"],
        json!([10, 33])
    );
    // Not outside the parentheses.
    assert_eq!(help(&mut client, "assign dout", 3), (String::new(), None));

    // An instance being written.
    let found = vcomplete(&mut client, &top, "  assign dout", "  sub u2 (clk, ");
    assert!(found["items"].as_array().is_some_and(|i| !i.is_empty()));
    let found = client.request("textDocument/signatureHelp", at(&top, 21, 15));
    assert_eq!(found["signatures"][0]["label"], ports);
    assert_eq!(found["activeParameter"], 1);
    vcomplete(&mut client, &top, "  assign dout", "  sub #(");
    let found = client.request("textDocument/signatureHelp", at(&top, 21, 8));
    assert_eq!(
        found["signatures"][0]["label"],
        "module sub #(parameter int W = 8)"
    );
}

#[test]
fn assist_in_verilog_code_being_written() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), "[verilog]\nmode = \"full\"\n").unwrap();
    let ent = "entity ent is\n  generic (G : integer := 1);\n  port (a : in bit; y : out bit);\nend entity;\n";
    std::fs::write(dir.path().join("ent.vhd"), ent).unwrap();
    let leaf = "module leaf (input a, output y);\nendmodule\n\
                interface bi;\n  logic a;\n  logic b;\n  modport mst (output a, input b);\nendinterface\n";
    std::fs::write(dir.path().join("leaf.sv"), leaf).unwrap();
    std::fs::write(dir.path().join("m.sv"), "module m;\nendmodule\n").unwrap();
    let mut client = Client::start(dir.path());
    let uri = url(&dir.path().join("m.sv"));
    client.notify(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri, "languageId": "systemverilog", "version": 1, "text": "module m;\nendmodule\n" } }),
    );
    // The answer at the `|` of `text`, the whole of the file.
    let mut version = 1;
    let mut ask = |method: &str, text: &str| {
        let offset = text.find('|').unwrap();
        let text = text.replacen('|', "", 1);
        version += 1;
        client.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": [{ "text": text }] }),
        );
        let line = text[..offset].matches('\n').count() as u32;
        let column = offset - text[..offset].rfind('\n').map_or(0, |n| n + 1);
        client.request(method, at(&uri, line, column as u32))
    };
    let mut help = |text: &str| {
        let found = ask("textDocument/signatureHelp", text);
        let signature = &found["signatures"][0];
        let label = signature["label"].as_str().unwrap_or_default().to_owned();
        let active = found["activeParameter"].as_u64().unwrap_or(u64::MAX) as usize;
        let parameter = signature["parameters"][active]["label"]
            .as_array()
            .map(|l| {
                let (from, to) = (l[0].as_u64().unwrap(), l[1].as_u64().unwrap());
                label[from as usize..to as usize].to_owned()
            });
        (label, parameter.unwrap_or_default())
    };

    // In the parentheses of a value, the list around them is the one
    // shown.
    let f = "module m;\n  function int f(int a, int b); return a; endfunction\n";
    let label = "function int f(int a, int b)";
    for call in [
        "f(1, (2 * |))",
        "f(1, (2 * (3 + |)))",
        "f(1, 2 * |)",
        "f(1, x[|])",
    ] {
        let found = help(&format!("{f}  int x = {call};\nendmodule\n"));
        assert_eq!(found, (label.into(), "int b".into()), "{call}");
    }
    let ports = "module leaf (input a, output y)";
    for (instance, port) in [
        ("leaf u (.a(1), .y((1 + |)));", "output y"),
        ("leaf u ((1 + |), );", "input a"),
        ("leaf u (1, {(1 + |), 1});", "output y"),
    ] {
        let found = help(&format!("module m;\n  {instance}\nendmodule\n"));
        assert_eq!(found, (ports.into(), port.into()), "{instance}");
    }
    // Not those of a statement or of a system task, which have no list.
    for call in ["if (f(1, 2) + (|)) x = 1;", "x = f(1, $clog2(|));"] {
        let found = help(&format!("{f}  int x;\n  initial {call}\nendmodule\n"));
        assert_eq!(found.0, "", "{call}");
    }

    // The arguments a routine declares in its body, each without the
    // `;` of its declaration.
    let found = help(
        "module m;\n  task t; input [3:0] a; output b; begin end endtask\n  initial t(1, |);\nendmodule\n",
    );
    let label = "task t(input [3:0] a, output b)";
    assert_eq!(found, (label.into(), "output b".into()));
    let found = help(
        "module m;\n  function int old; input [3:0] aa; input bb; old = aa; endfunction\n  \
         int x = old(4'd1, |);\nendmodule\n",
    );
    let label = "function int old(input [3:0] aa, input bb)";
    assert_eq!(found, (label.into(), "input bb".into()));

    // The generics of a VHDL entity, before the instance is written and
    // after.
    for text in ["  ent #(|", "  ent #(|) e (.a(), .y());"] {
        let found = help(&format!("module m;\n{text}\nendmodule\n"));
        let label = "entity ent generic map (G : integer := 1)";
        assert_eq!(found, (label.into(), "G : integer := 1".into()), "{text}");
    }
    for text in ["  ent #(.|", "  ent #(.|) e (.a(), .y());"] {
        let found = ask(
            "textDocument/completion",
            &format!("module m;\n{text}\nendmodule\n"),
        );
        assert_eq!(labels(&found["items"]), ["G"], "{text}");
    }

    // What a block holds is not the block, and what a modport gives is
    // not the modport.
    let found = ask(
        "textDocument/completion",
        "module m;\n  if (1) begin : g\n    logic zz;\n    if (1) begin : h\n    end\n  end\n  initial g.|;\nendmodule\n",
    );
    assert_eq!(labels(&found["items"]), ["zz", "h"]);
    let found = ask(
        "textDocument/completion",
        "module m (bi.mst p, bi q);\n  initial p.|;\nendmodule\n",
    );
    assert_eq!(labels(&found["items"]), ["a", "b"]);
    let found = ask(
        "textDocument/completion",
        "module m (bi.mst p, bi q);\n  initial q.|;\nendmodule\n",
    );
    assert_eq!(labels(&found["items"]), ["a", "b", "mst"]);
}

#[test]
fn inlay_hints_in_verilog_files() {
    let (_dir, mut client, top) = vassist_setup("");
    let all = hints(&mut client, &top, 0..30);
    let labels: Vec<&str> = all.iter().map(|(_, _, l)| l.as_str()).collect();
    // `clk` is already the name of the port; connections by name need no
    // hint.
    assert_eq!(
        labels,
        [
            "a:", "a:", "b:", "W:", "d:", "q:", "a:", "a:", "b:", "value:", "a:", "b:"
        ],
        "{all:?}"
    );
    assert_eq!(all[3], (18, 8, "W:".into()));
    // Only the lines asked for.
    let line = hints(&mut client, &top, 20..21);
    assert_eq!(line, [(20, 17, "a:".into())]);

    // The project turns some off and the types of the ports on.
    let (_dir, mut client, top) = vassist_setup(
        "[lsp.inlay_hints]\nparameters = false\ngenerics = false\nport_types = true\n",
    );
    assert_eq!(
        hint_labels(&mut client, &top, 18..21),
        [
            ": input logic",
            "d:",
            ": input logic [W-1:0]",
            "q:",
            ": output logic [W-1:0]",
            ": input logic",
            ": input logic [W-1:0]",
            ": output logic [W-1:0]",
            ": in STD_LOGIC",
            "a:",
            ": in STD_LOGIC_VECTOR",
        ]
    );
    assert!(hints(&mut client, &top, 21..30).is_empty());
}

const VHIER_CHAIN: &str = "\
module leaf (input wire a);
endmodule
module mid_m (input wire a);
  leaf u_leaf (.a(a));
  generate
    if (1) begin : g
      leaf u_g (.a(a));
    end
  endgenerate
  vent u_v (.clk(a), .a(8'd0), .y());
  missing u_x ();
endmodule
module vtop;
  wire a;
  mid_m u_mid (.a(a));
endmodule
";

const VHIER_WRAP: &str = "\
entity wrap2 is
  port (a : in bit);
end entity;
architecture rtl of wrap2 is
  component mid_m is
    port (a : in bit);
  end component;
begin
  u0 : mid_m port map (a => a);
end architecture;
";

fn vhier_setup(mode: &str) -> (tempfile::TempDir, Client, [String; 3]) {
    let dir = tempfile::tempdir().unwrap();
    let config = format!("[verilog]\nmode = \"{mode}\"\n");
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    let files = [
        ("chain.v", VHIER_CHAIN),
        ("wrap2.vhd", VHIER_WRAP),
        ("vent.vhd", VNAV_VENT),
    ];
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let client = Client::start(dir.path());
    let uris = files.map(|(name, _)| url(&dir.path().join(name)));
    (dir, client, uris)
}

#[test]
fn design_hierarchy_crosses_the_languages() {
    let (_dir, mut client, [chain, _, vent]) = vhier_setup("names");
    let mid = "\x20 u_leaf: leaf\n\
               \x20 g [generate]\n\
               \x20   u_g: leaf\n\
               \x20 u_v: vent(rtl)\n\
               \x20 u_x: missing unresolved\n";
    let under = |indent: &str| -> String {
        let lines = mid.lines().map(|line| format!("{indent}{line}\n"));
        lines.collect()
    };

    // A module is a top and a node as an entity is, with what it
    // instantiates in both languages.
    let tree = client.request("vfl/hierarchy", Value::Null);
    assert_eq!(
        outline(&tree["roots"]),
        format!(
            "vtop testbench\n\x20 u_mid: mid_m\n{}wrap2(rtl)\n\x20 u0: mid_m\n{}",
            under("  "),
            under("  ")
        )
    );
    let listed: Vec<(&str, bool)> = (tree["entities"].as_array().unwrap().iter())
        .map(|e| (e["name"].as_str().unwrap(), e["top"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        listed,
        [
            ("leaf", false),
            ("mid_m", false),
            ("vent", false),
            ("vtop", true),
            ("wrap2", true)
        ]
    );
    let u_mid = &tree["roots"][0]["children"][0];
    assert_eq!(u_mid["unitKind"], "module");
    assert_eq!(u_mid["location"]["uri"], chain);
    assert_eq!(
        u_mid["location"]["range"]["start"],
        json!({ "line": 14, "character": 8 })
    );
    assert_eq!(
        u_mid["entityLocation"]["range"]["start"],
        json!({ "line": 2, "character": 7 })
    );
    // A generate block is where its label is.
    let g = &u_mid["children"][1];
    assert_eq!(g["location"]["uri"], chain);
    assert_eq!(
        g["location"]["range"],
        json!({ "start": { "line": 5, "character": 19 }, "end": { "line": 5, "character": 20 } })
    );
    let u_v = &u_mid["children"][2];
    assert_eq!(u_v["unitKind"], "entity");
    assert_eq!(u_v["entityLocation"]["uri"], vent);
    assert_eq!(tree["roots"][1]["children"][0]["unitKind"], "component");

    // Without the testbenches, what only they instantiate is a top.
    let tree = client.request("vfl/hierarchy", json!({ "testbenches": false }));
    assert_eq!(
        outline(&tree["roots"]),
        format!("wrap2(rtl)\n\x20 u0: mid_m\n{}", under("  "))
    );
    // A module as the top asked for.
    let tree = client.request("vfl/hierarchy", json!({ "top": "mid_m" }));
    assert_eq!(outline(&tree["roots"]), format!("mid_m\n{mid}"));
    let tree = client.request("vfl/hierarchy", json!({ "top": "nothing" }));
    assert_eq!(
        tree["message"],
        "no entity or module `nothing` in the project"
    );
}

#[test]
fn a_module_as_top_is_named_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let cases = "module Leaf (input a);\nendmodule\nmodule leaf (input a);\nendmodule\n";
    std::fs::write(dir.path().join("cases.v"), cases).unwrap();
    std::fs::write(dir.path().join("other.v"), "module Other;\nendmodule\n").unwrap();
    let mut client = Client::start(dir.path());
    let mut roots = |top: &str| {
        let tree = client.request("vfl/hierarchy", json!({ "top": top }));
        outline(&tree["roots"])
    };
    assert_eq!(roots("leaf"), "leaf\n");
    assert_eq!(roots("Leaf"), "Leaf\n");
    assert_eq!(roots("work.Leaf"), "Leaf\n");
    // A name that is none of them as written is one as VHDL reads it.
    assert_eq!(roots("LEAF"), "Leaf\nleaf\n");
    assert_eq!(roots("other"), "Other testbench\n");
}

#[test]
fn instances_are_counted_and_listed_across_the_languages() {
    let (_dir, mut client, [chain, wrap, vent]) = vhier_setup("full");
    let document = |uri: &str| json!({ "textDocument": { "uri": uri } });
    let titles = |client: &mut Client, uri: &str| {
        let lenses = client.request("textDocument/codeLens", document(uri));
        let mut titles = Vec::new();
        for lens in lenses.as_array().unwrap() {
            let resolved = client.request("codeLens/resolve", lens.clone());
            titles.push(resolved["command"]["title"].as_str().unwrap().to_owned());
        }
        titles
    };
    // `leaf`, `mid_m` (in a module and in an architecture), `vtop`; an
    // entity that a module instantiates.
    assert_eq!(
        titles(&mut client, &chain),
        ["2 instances", "2 instances", "0 instances"]
    );
    assert_eq!(titles(&mut client, &vent), ["1 instance"]);
    let lenses = client.request("textDocument/codeLens", document(&chain));
    let resolved = client.request("codeLens/resolve", lenses[1].clone());
    assert_eq!(
        targets(&resolved["command"]["arguments"][2]),
        [
            ("wrap2.vhd".to_owned(), 8, 7),
            ("chain.v".to_owned(), 14, 2)
        ]
    );

    // The instance tree of a module, from its declaration and from an
    // instance of it.
    for (line, character) in [(2, 8), (14, 3)] {
        let items = client.request(
            "textDocument/prepareCallHierarchy",
            at(&chain, line, character),
        );
        assert_eq!(items[0]["name"], "mid_m");
        assert_eq!(items[0]["detail"], "module");
        assert_eq!(items[0]["uri"], chain);
        let incoming = client.request("callHierarchy/incomingCalls", json!({ "item": items[0] }));
        assert_eq!(
            calls(&incoming, "from"),
            [("wrap2".into(), 1), ("vtop".into(), 1)]
        );
        assert_eq!(incoming[0]["from"]["uri"], wrap);
        let outgoing = client.request("callHierarchy/outgoingCalls", json!({ "item": items[0] }));
        assert_eq!(
            calls(&outgoing, "to"),
            [("leaf".into(), 2), ("vent".into(), 1)]
        );
        assert_eq!(outgoing[1]["to"]["detail"], "architecture rtl");
    }
    // Of an entity, from the instance of it in a module.
    let items = client.request("textDocument/prepareCallHierarchy", at(&chain, 9, 3));
    assert_eq!(items[0]["name"], "vent");
    assert_eq!(items[0]["uri"], vent);
    let incoming = client.request("callHierarchy/incomingCalls", json!({ "item": items[0] }));
    assert_eq!(calls(&incoming, "from"), [("mid_m".into(), 1)]);
    assert_eq!(incoming[0]["from"]["detail"], "module");

    // With the default mode, a Verilog document has no lens and no item,
    // and the entity still counts the instance in the module.
    let (_dir, mut client, [chain, _, vent]) = vhier_setup("names");
    assert_eq!(
        client.request("textDocument/codeLens", document(&chain)),
        Value::Null
    );
    let items = client.request("textDocument/prepareCallHierarchy", at(&chain, 2, 8));
    assert_eq!(items, Value::Null);
    assert_eq!(titles(&mut client, &vent), ["1 instance"]);
}

#[test]
fn call_hierarchy_of_verilog_functions_and_tasks() {
    let (dir, mut client, top) = vassist_setup("");
    let prepare = |client: &mut Client, needle: &str| {
        let position = find(&top, VASSIST_TOP, needle, 0, 0);
        client.request("textDocument/prepareCallHierarchy", position)
    };

    // `add`, from a call: its callers are a task, the module and a
    // procedure, and not the function for the value it returns.
    let items = prepare(&mut client, "add(mid, din)");
    assert_eq!(items[0]["name"], "add");
    assert_eq!(items[0]["detail"], "function");
    let selection = &items[0]["selectionRange"]["start"];
    assert_eq!(*selection, json!({ "line": 12, "character": 33 }));
    let incoming = client.request("callHierarchy/incomingCalls", json!({ "item": items[0] }));
    assert_eq!(
        calls(&incoming, "from"),
        [
            ("show".into(), 1),
            ("top".into(), 1),
            ("always_comb".into(), 1)
        ]
    );
    assert_eq!(incoming[1]["from"]["detail"], "module");
    assert_eq!(incoming[2]["from"]["detail"], "always_comb");
    let outgoing = client.request("callHierarchy/outgoingCalls", json!({ "item": items[0] }));
    assert_eq!(outgoing, json!([]));

    // What the task calls, who calls it, and what that procedure and the
    // module call.
    let show = json!({ "item": incoming[0]["from"] });
    let outgoing = client.request("callHierarchy/outgoingCalls", show.clone());
    assert_eq!(calls(&outgoing, "to"), [("add".into(), 1)]);
    let incoming = client.request("callHierarchy/incomingCalls", show);
    assert_eq!(calls(&incoming, "from"), [("start".into(), 1)]);
    assert_eq!(incoming[0]["from"]["detail"], "initial");
    let start = json!({ "item": incoming[0]["from"] });
    let outgoing = client.request("callHierarchy/outgoingCalls", start);
    assert_eq!(calls(&outgoing, "to"), [("show".into(), 1)]);
    assert_eq!(
        outgoing[0]["fromRanges"][0]["start"],
        json!({ "line": 23, "character": 4 })
    );

    // A function of a package, called from another file.
    let items = prepare(&mut client, "twice(DEPTH)");
    assert_eq!(items[0]["uri"], url(&dir.path().join("pkg.sv")));
    let incoming = client.request("callHierarchy/incomingCalls", json!({ "item": items[0] }));
    assert_eq!(calls(&incoming, "from"), [("top".into(), 1)]);
    assert_eq!(incoming[0]["from"]["uri"], top);
    // A signal has no hierarchy.
    assert_eq!(prepare(&mut client, "mid;"), Value::Null);
}

const FSM_PKG: &str = "\
package fsm_pkg is
  type t_state is (idle, run, done);
end package;
";

const FSM_TOP: &str = "\
library ieee;
use ieee.std_logic_1164.all;
use work.fsm_pkg.all;
entity fsm is
  port (clk : in std_logic);
end entity;
architecture rtl of fsm is
  signal state : t_state;
begin
  process (clk) begin
    if rising_edge(clk) then
      case state is
        when idle => state <= run;
        when run => state <= done;
        when done => state <= idle;
      end case;
    end if;
  end process;
end architecture;
";

/// A project of the FSM above with `vendor_files`, and the
/// `sema/unsafe-fsm` quick fixes on its state signal (not silencing).
fn safe_fsm_fixes(
    vendor_files: &[(&str, &str)],
) -> (tempfile::TempDir, String, String, Vec<Value>) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        "[lint.rules]\n\"sema/unsafe-fsm\" = \"warn\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("fsm_pkg.vhd"), FSM_PKG).unwrap();
    std::fs::write(dir.path().join("fsm.vhd"), FSM_TOP).unwrap();
    for (name, text) in vendor_files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let top = url(&dir.path().join("fsm.vhd"));
    let pkg = url(&dir.path().join("fsm_pkg.vhd"));
    let mut client = Client::start(dir.path());
    let fixes = quick_fixes(&mut client, &top, 7)
        .into_iter()
        .filter(|f| !f["title"].as_str().unwrap().starts_with("Ignore"))
        .collect();
    (dir, top, pkg, fixes)
}

#[test]
fn quick_fixes_add_the_vendors_safe_state_attribute() {
    const AMD: &str = "Add the AMD Vivado safe-state attribute `fsm_safe_state`";
    const SYN: &str = "safe-state attribute `syn_encoding = \"safe\"`";
    // An AMD project: on the signal, in this file.
    let (_dir, top, _, fixes) =
        safe_fsm_fixes(&[("top.xdc", "set_property PACKAGE_PIN W5 [get_ports clk]\n")]);
    assert_eq!(fixes.len(), 1, "{fixes:#?}");
    let amd = fix(&fixes, AMD);
    assert_eq!(amd["isPreferred"], true);
    assert!(apply(FSM_TOP, &amd["edit"], &top).contains(
        "  signal state : t_state;\n  attribute fsm_safe_state : string;\n  \
         attribute fsm_safe_state of state : signal is \"reset_state\";\nbegin"
    ));

    // An Intel project: on the type, in the package.
    let (_dir, _, pkg, fixes) = safe_fsm_fixes(&[(
        "top.qsf",
        "set_global_assignment -name FAMILY \"Cyclone V\"\n",
    )]);
    assert_eq!(fixes.len(), 1, "{fixes:#?}");
    let intel = fix(&fixes, &format!("Add the Intel {SYN}"));
    assert!(apply(FSM_PKG, &intel["edit"], &pkg).contains(
        "  type t_state is (idle, run, done);\n  attribute syn_encoding : string;\n  \
         attribute syn_encoding of t_state : type is \"safe\";\nend package;"
    ));

    // No vendor files: both, neither preferred.
    let (_dir, _, _, fixes) = safe_fsm_fixes(&[]);
    assert_eq!(fixes.len(), 2, "{fixes:#?}");
    assert_ne!(fix(&fixes, AMD)["isPreferred"], true);
    fix(
        &fixes,
        &format!("Add the Intel/Lattice/Microchip/Gowin {SYN}"),
    );
}

#[test]
fn interface_refactors_over_the_protocol() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    let sub = ASSOCIATE_SUB.replace("c : in bit := '0'; ", "");
    std::fs::write(dir.path().join("sub.vhd"), &sub).unwrap();
    std::fs::write(dir.path().join("top.vhd"), ASSOCIATE_TOP).unwrap();
    let sub_uri = url(&dir.path().join("sub.vhd"));
    let top_uri = url(&dir.path().join("top.vhd"));
    let mut client = Client::start(dir.path());
    let actions = client
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": sub_uri },
                "range": { "start": { "line": 2, "character": 4 }, "end": { "line": 2, "character": 4 } },
                "context": { "diagnostics": [], "only": ["refactor.rewrite.interface"] }
            }),
        )
        .as_array()
        .unwrap()
        .clone();
    let action = fix(
        &actions,
        "Update the components and instances of `sub` to its interface",
    );
    // Worked out when chosen.
    assert!(action.get("edit").is_none(), "{action}");
    let action = client.request("codeAction/resolve", action.clone());
    let top = apply(ASSOCIATE_TOP, &action["edit"], &top_uri);
    // `inst` is no port of `sub`; `b` must be associated.
    assert!(
        top.contains("      a     => a,\n      b     => b,\n      y     => y\n    );"),
        "{top}"
    );
    assert!(top.contains("port map (a => a, b => b, y => y);"), "{top}");
}

const STUB_PKG: &str = "package util is\n  function twice(x : integer) return integer;\n  procedure tick;\nend package util;\n";
const STUB_BODY: &str = "package body util is\n  procedure tick is\n  begin\n  end procedure;\nend package body util;\n";
const MOVE_TOP: &str = "library ieee;\nuse ieee.std_logic_1164.all;\n\
entity top is\n  port (q : out std_logic);\nend entity top;\n\
architecture rtl of top is\n  type t_state is (idle, run);\n  constant N : natural := 4;\n  signal s : t_state;\nbegin\n  q <= '0';\nend architecture;\n";

fn refactor_actions(client: &mut Client, uri: &str, range: Value, only: &str) -> Vec<Value> {
    client
        .request(
            "textDocument/codeAction",
            json!({
                "textDocument": { "uri": uri },
                "range": range,
                "context": { "diagnostics": [], "only": [only] }
            }),
        )
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn package_body_stubs_and_moving_declarations_to_a_package() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("vfl.toml"),
        format!("{LEGACY_FORMAT}[lint.rules]\n\"sema/missing-body\" = \"error\"\n"),
    )
    .unwrap();
    std::fs::write(dir.path().join("util.vhd"), STUB_PKG).unwrap();
    std::fs::write(dir.path().join("util_body.vhd"), STUB_BODY).unwrap();
    std::fs::write(dir.path().join("top.vhd"), MOVE_TOP).unwrap();
    let [pkg, body, top] =
        ["util.vhd", "util_body.vhd", "top.vhd"].map(|f| url(&dir.path().join(f)));
    let mut client = Client::start(dir.path());

    // In the package: stubs go to the body in its own file.
    let here =
        json!({ "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 4 } });
    let actions = refactor_actions(
        &mut client,
        &pkg,
        here.clone(),
        "refactor.rewrite.interface",
    );
    let action = fix(&actions, "Add package body stubs for `util`");
    assert!(action.get("edit").is_none(), "{action}");
    let action = client.request("codeAction/resolve", action.clone());
    let new_body = apply(STUB_BODY, &action["edit"], &body);
    assert!(
        new_body.ends_with(
            "  end procedure;\n\n  function twice(x : integer) return integer is\n  begin\n    \
             -- TODO: implement twice\n    return 0;\n  end function twice;\n\nend package body util;\n"
        ),
        "{new_body}"
    );
    // The quick fix of sema/missing-body does the same.
    let fixes = quick_fixes(&mut client, &pkg, 1);
    let quick = fix(&fixes, "Add package body stubs for `util`");
    let quick = client.request("codeAction/resolve", quick.clone());
    assert_eq!(apply(STUB_BODY, &quick["edit"], &body), new_body);

    // Selected declarations of an architecture move to a new package.
    let range = json!({
        "start": find(&top, MOVE_TOP, "type t_state", 0, 0)["position"],
        "end": find(&top, MOVE_TOP, "N : natural", 0, 0)["position"],
    });
    let actions = refactor_actions(&mut client, &top, range, "refactor.rewrite.interface");
    let action = fix(&actions, "Move 2 declarations to package `top_pkg`");
    let action = client.request("codeAction/resolve", action.clone());
    let moved = apply(MOVE_TOP, &action["edit"], &top);
    assert_eq!(
        moved,
        "library ieee;\nuse ieee.std_logic_1164.all;\n\
entity top is\n  port (q : out std_logic);\nend entity top;\n\
library ieee;\nuse ieee.std_logic_1164.all;\n\npackage top_pkg is\n  type t_state is (idle, run);\n  constant N : natural := 4;\nend package top_pkg;\n\n\
use work.top_pkg.all;\n\narchitecture rtl of top is\n  signal s : t_state;\nbegin\n  q <= '0';\nend architecture;\n"
    );
}

#[test]
fn package_body_stubs_without_a_body_and_moving_to_an_existing_package() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    std::fs::write(dir.path().join("util.vhd"), STUB_PKG).unwrap();
    let top_pkg = "package top_pkg is\n  constant M : natural := 2;\nend package top_pkg;\n";
    std::fs::write(dir.path().join("top_pkg.vhd"), top_pkg).unwrap();
    std::fs::write(dir.path().join("top.vhd"), MOVE_TOP).unwrap();
    let [pkg, top_pkg_uri, top] =
        ["util.vhd", "top_pkg.vhd", "top.vhd"].map(|f| url(&dir.path().join(f)));
    let mut client = Client::start(dir.path());

    // No body yet: a new one after the package.
    let here =
        json!({ "start": { "line": 0, "character": 9 }, "end": { "line": 0, "character": 9 } });
    let actions = refactor_actions(&mut client, &pkg, here, "refactor.rewrite.interface");
    let action = fix(&actions, "Add package body stubs for `util`");
    let action = client.request("codeAction/resolve", action.clone());
    let text = apply(STUB_PKG, &action["edit"], &pkg);
    assert!(
        text.starts_with(&format!(
            "{STUB_PKG}\npackage body util is\n\n  function twice"
        )),
        "{text}"
    );
    assert!(text.ends_with("end package body util;\n"), "{text}");

    // The package exists: the declaration goes to its end.
    let range = json!({
        "start": find(&top, MOVE_TOP, "constant N", 0, 0)["position"],
        "end": find(&top, MOVE_TOP, "constant N", 0, 3)["position"],
    });
    let actions = refactor_actions(&mut client, &top, range, "refactor.rewrite.interface");
    let action = fix(&actions, "Move 1 declaration to package `top_pkg`");
    let action = client.request("codeAction/resolve", action.clone());
    assert_eq!(
        apply(top_pkg, &action["edit"], &top_pkg_uri),
        "package top_pkg is\n  constant M : natural := 2;\n\n  constant N : natural := 4;\nend package top_pkg;\n"
    );
    let moved = apply(MOVE_TOP, &action["edit"], &top);
    assert!(moved.contains("end entity top;\nuse work.top_pkg.all;\n\narchitecture rtl of top is\n  type t_state is (idle, run);\n  signal s"), "{moved}");
}

#[test]
fn move_to_package_finds_the_entity_package_or_names_it_by_the_config() {
    let range_of = |top: &str, text: &str| {
        json!({
            "start": find(top, text, "constant N", 0, 0)["position"],
            "end": find(top, text, "constant N", 0, 3)["position"],
        })
    };
    // A shared package the architecture uses is not taken; the new one is
    // named by `[generate] package_name`.
    let dir = tempfile::tempdir().unwrap();
    let config = format!("{LEGACY_FORMAT}[generate]\npackage_name = \"pkg_{{entity}}\"\n");
    std::fs::write(dir.path().join("vfl.toml"), config).unwrap();
    let common = "package common_pkg is\n  constant M : natural := 2;\nend package common_pkg;\n";
    std::fs::write(dir.path().join("common_pkg.vhd"), common).unwrap();
    let top_text = MOVE_TOP.replace(
        "architecture rtl",
        "use work.common_pkg.all;\narchitecture rtl",
    );
    std::fs::write(dir.path().join("top.vhd"), &top_text).unwrap();
    let top = url(&dir.path().join("top.vhd"));
    let mut client = Client::start(dir.path());
    let actions = refactor_actions(
        &mut client,
        &top,
        range_of(&top, &top_text),
        "refactor.rewrite.interface",
    );
    let action = fix(&actions, "Move 1 declaration to package `pkg_top`");
    let action = client.request("codeAction/resolve", action.clone());
    let moved = apply(&top_text, &action["edit"], &top);
    assert!(
        moved.contains("package pkg_top is\n  constant N"),
        "{moved}"
    );
    assert!(moved.contains("use work.pkg_top.all;"), "{moved}");

    // A package of the entity under another name, used by the
    // architecture, is filled.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("vfl.toml"), LEGACY_FORMAT).unwrap();
    let types = "package top_types is\n  constant M : natural := 2;\nend package top_types;\n";
    std::fs::write(dir.path().join("top_types.vhd"), types).unwrap();
    let top_text = MOVE_TOP.replace(
        "architecture rtl",
        "use work.top_types.all;\narchitecture rtl",
    );
    std::fs::write(dir.path().join("top.vhd"), &top_text).unwrap();
    let [types_uri, top] = ["top_types.vhd", "top.vhd"].map(|f| url(&dir.path().join(f)));
    let mut client = Client::start(dir.path());
    let actions = refactor_actions(
        &mut client,
        &top,
        range_of(&top, &top_text),
        "refactor.rewrite.interface",
    );
    let action = fix(&actions, "Move 1 declaration to package `top_types`");
    let action = client.request("codeAction/resolve", action.clone());
    assert_eq!(
        apply(types, &action["edit"], &types_uri),
        "package top_types is\n  constant M : natural := 2;\n\n  constant N : natural := 4;\nend package top_types;\n"
    );
    let moved = apply(&top_text, &action["edit"], &top);
    assert_eq!(
        moved.matches("use work.top_types.all;").count(),
        1,
        "{moved}"
    );
}

/// The editor loads the bundled vendor declarations like `vfl lint`: a
/// Quartus IP file only names `altera_mf`, and the library is known.
#[test]
fn vendor_libraries_are_known_in_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let ip = "library ieee;\nuse ieee.std_logic_1164.all;\n\
library altera_mf;\nuse altera_mf.all;\n\
entity rom is\n  port (clock : in std_logic; q : out std_logic);\nend entity;\n\
architecture syn of rom is\nbegin\n  q <= clock;\nend architecture;\n";
    let top_text = "library ieee;\nuse ieee.std_logic_1164.all;\n\
library altera_mf;\nuse altera_mf.altera_mf_components.all;\n\
entity top is\n  port (clk : in std_logic; v : in std_logic_vector(3 downto 0));\nend entity;\n\
architecture rtl of top is\nbegin\n\
  u : altsyncram generic map (widthad_a => 4) port map (clock0 => v, address_a => v);\n\
end architecture;\n";
    std::fs::write(dir.path().join("rom.vhd"), ip).unwrap();
    std::fs::write(dir.path().join("top.vhd"), top_text).unwrap();
    let mut client = Client::start(dir.path());
    let codes = |client: &mut Client, uri: &str| -> Vec<String> {
        (client.diagnostics(uri).iter())
            .map(|d| d["code"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    let rom = url(&dir.path().join("rom.vhd"));
    let top = url(&dir.path().join("top.vhd"));
    for uri in [&rom, &top] {
        client.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "vhdl", "version": 1,
                "text": if *uri == rom { ip } else { top_text } } }),
        );
    }
    assert!(!codes(&mut client, &rom).contains(&"sema/unknown-library".to_owned()));
    let top_codes = codes(&mut client, &top);
    assert!(
        !top_codes.contains(&"sema/unknown-library".to_owned()),
        "{top_codes:?}"
    );
    // The stubs are analyzed: `clock0` is a `std_logic`.
    assert!(
        top_codes.contains(&"sema/type-mismatch".to_owned()),
        "{top_codes:?}"
    );
}
