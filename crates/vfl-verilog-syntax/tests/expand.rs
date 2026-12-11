//! Tests of the preprocessor: macro expansion, included files and what
//! could not be resolved.

use vfl_verilog_syntax::{
    Options, Parse, Standard, SyntaxKind, TextRange, TextSize, parse_compiled, parse_expanded,
    parse_with, predefine, summary,
};

fn expand(text: &str) -> Parse {
    let parse = parse_expanded(text, &Options::default());
    assert_eq!(parse.syntax().to_string(), text, "the tree is the file");
    parse
}

/// The tokens of the expanded text that are compiled.
fn expanded(text: &str) -> String {
    let parse = expand(text);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    let expanded = parse.expanded().expect("macros to expand");
    assert_eq!(expanded.syntax().to_string(), expanded.text());
    let tokens: Vec<String> = expanded
        .syntax()
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .map(|t| t.text().to_owned())
        .collect();
    tokens.join(" ")
}

#[test]
fn a_file_without_macro_uses_is_not_expanded() {
    let parse = expand("`define W 8\nmodule m; `ifdef W wire a; `endif endmodule\n");
    assert!(parse.expanded().is_none());
    assert_eq!(parse.expanded_syntax(), parse.syntax());
    // `parse_with` never expands.
    let parse = parse_with("`define W 8\nwire [`W:0] a;\n", &Options::default());
    assert!(parse.expanded().is_none());
}

#[test]
fn macros_are_expanded() {
    assert_eq!(
        expanded("`define W 8\n`define RANGE [`W-1:0]\nmodule m; logic `RANGE a; endmodule\n"),
        "module m ; logic [ 8 - 1 : 0 ] a ; endmodule"
    );
    assert_eq!(
        expanded("`define MAX(a, b) ((a) > (b) ? (a) : (b))\nlocalparam P = `MAX(1, f(2, 3));\n"),
        "localparam P = ( ( 1 ) > ( f ( 2 , 3 ) ) ? ( 1 ) : ( f ( 2 , 3 ) ) ) ;"
    );
}

#[test]
fn arguments_defaults_pasting_and_strings() {
    let text = "`define D(a, b = 3) (a + b)\n\
                `define CAT(a, b) a``b\n\
                `define STR(x) `\"x`\"\n\
                `define MSG(x) $display(`\"x = %0d\\n`\", x)\n\
                localparam X = `D(1) + `D(1,) + `D(1, 2);\n\
                logic `CAT(sig, _q);\n\
                initial begin $display(`STR(hi)); `MSG(n); end\n";
    let out = expanded(text);
    assert!(
        out.contains("X = ( 1 + 3 ) + ( 1 + 3 ) + ( 1 + 2 ) ;"),
        "{out}"
    );
    assert!(out.contains("logic sig_q ;"), "{out}");
    assert!(out.contains("$display ( \"hi\" ) ;"), "{out}");
    assert!(out.contains("$display ( \"n = %0d\\n\" , n ) ;"), "{out}");
}

#[test]
fn multi_line_bodies_and_comments() {
    let text = "`define DECL(n, w) \\\n  logic [w-1:0] n``_d; // the next value \\\n  logic [w-1:0] n``_q\n\
                module m; `DECL(cnt, 8); endmodule\n";
    let out = expanded(text);
    assert_eq!(
        out,
        "module m ; logic [ 8 - 1 : 0 ] cnt_d ; logic [ 8 - 1 : 0 ] cnt_q ; endmodule"
    );
}

#[test]
fn a_macro_in_a_number_makes_one_number() {
    let text = "`define W 8\nassign a = `W'd1 + 16'h`W + `W 'h ff;\n";
    let parse = expand(text);
    let expanded = parse.expanded().unwrap();
    let numbers: Vec<String> = expanded
        .syntax()
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::BASED_NUMBER)
        .map(|t| t.text().to_owned())
        .collect();
    assert_eq!(numbers, ["8'd1", "16'h8", "8 'h ff"]);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    // The file as written parses too.
    assert!(parse_with(text, &Options::default()).errors().is_empty());
}

#[test]
fn conditionals_and_defines_in_a_macro() {
    let text = "`define PICK `ifdef FAST fast `else slow `endif\n\
                `define SET `define FAST\n\
                wire `PICK;\n`SET\nwire `PICK;\n";
    let out = expanded(text);
    assert_eq!(out, "wire slow ; wire fast ;");
}

#[test]
fn a_macro_that_uses_itself_ends() {
    let parse =
        expand("`define A `A + 1\n`define B `B`B`B`B`B`B`B`B\nassign x = `A; assign y = `B;\n");
    // Such a use is left as written.
    assert!(parse.expanded().is_none());
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
}

#[test]
fn a_use_that_does_not_fit_the_definition_is_kept() {
    let parse = expand("`define F(a, b) a + b\nassign x = `F(1);\nassign y = `F(1, 2, 3);\n");
    assert!(parse.expanded().is_none());
}

#[test]
fn lines_are_kept() {
    let text = "`define ADD(a, b) \\\n  a + \\\n  b\nassign x = `ADD(1,\n  2);\nassign y = z;\n";
    let parse = expand(text);
    let expanded = parse.expanded().unwrap();
    let line = |text: &str, word: &str| text[..text.find(word).unwrap()].matches('\n').count();
    assert_eq!(line(expanded.text(), "assign y"), line(text, "assign y"));
    assert_eq!(expanded.text().lines().count(), text.lines().count());
}

#[test]
fn ranges_map_to_the_file() {
    let text = "`define INST(n) sub n (.a(a));\nmodule m; wire a; `INST(u0) wire b; endmodule\n";
    let parse = expand(text);
    let expanded = parse.expanded().unwrap();
    let range = |word: &str, text: &str| {
        let start = text.find(word).unwrap();
        TextRange::at(
            TextSize::from(start as u32),
            TextSize::from(word.len() as u32),
        )
    };
    // Text as written keeps its place.
    for word in ["wire a", "wire b", "endmodule"] {
        let in_expanded = range(word, expanded.text());
        assert!(expanded.written(in_expanded));
        assert_eq!(expanded.range(in_expanded), range(word, text));
    }
    // What a macro expands to is at its use.
    let instance = range("u0", expanded.text());
    assert!(!expanded.written(instance));
    assert_eq!(expanded.range(instance), range("`INST(u0)", text));
    // A range that starts in written text and ends in an expansion.
    let both = range("wire a; sub", expanded.text());
    assert_eq!(expanded.range(both), range("wire a; `INST(u0)", text));
}

#[test]
fn modules_are_read_with_macros_expanded() {
    let text = "`define W 8\n`define PORTS input logic clk, input logic [`W-1:0] d\n\
                `define INST(n) sub n (.d(d));\n\
                module m(`PORTS, output logic q);\n  `INST(u0)\nendmodule\n";
    let parse = expand(text);
    let modules = summary::modules_of(&parse);
    let m = &modules[0];
    let ports: Vec<_> = m.ports.iter().map(|p| (p.name.as_str(), p.width)).collect();
    assert_eq!(ports, [("clk", None), ("d", Some(8)), ("q", None)]);
    assert_eq!(m.instances[0].name, "u0");
    // Ranges are those of the file.
    assert_eq!(&text[m.name_range], "m");
    assert_eq!(&text[m.ports[1].name_range], "`PORTS");
    assert_eq!(&text[m.ports[2].name_range], "q");
    assert_eq!(&text[m.instances[0].name_range], "`INST(u0)");
    assert_eq!(
        &text[m.range],
        text[text.find("module").unwrap()..].trim_end()
    );
}

#[test]
fn generate_labels_after_a_macro_use_have_ranges_of_the_file() {
    // The expansion is longer than the use, and than the file.
    let text = "`define CHK(x) initial if (!(x)) $error(\"a long message, longer than the file\");\n\
                module m;\n  `CHK(1)\n  `CHK(1)\n  if (1) begin : g\n    b u_b ();\n  end\nendmodule\n";
    let modules = summary::modules_of(&expand(text));
    let instance = &modules[0].instances[0];
    assert_eq!(instance.scope, ["g"]);
    assert_eq!(&text[instance.scope_ranges[0]], "g");
}

#[test]
fn errors_are_those_of_the_expanded_code() {
    // As written this is a macro used as an item; expanded it lacks a `;`.
    let text = "`define DECL(n) logic n\nmodule m; `DECL(a) `DECL(b); endmodule\n";
    let parse = expand(text);
    let errors: Vec<_> = parse.errors().iter().map(|e| e.message.as_str()).collect();
    assert_eq!(
        errors,
        ["expected `;`, found `logic` (in the expansion of `` `DECL ``)"]
    );
    // The `;` is missing after the first use.
    let at = usize::from(parse.errors()[0].range.start());
    assert!(text[..at].ends_with("`DECL(a)"), "{}", &text[..at]);
    // And code that only parses once expanded has no error.
    let text = "`define HEAD module m(input a\n`HEAD, input b); endmodule\n";
    assert!(!parse_with(text, &Options::default()).errors().is_empty());
    assert!(expand(text).errors().is_empty());
}

#[test]
fn defines_have_values() {
    let defines = ["WIDTH=16".to_owned(), "SYNTH".to_owned()];
    let options = Options {
        defines: &defines,
        ..Options::default()
    };
    let parse = parse_expanded("`ifdef SYNTH wire [`WIDTH-1:0] a; `endif\n", &options);
    let text = parse.expanded().unwrap().text();
    assert!(text.contains("wire [ 16 -1:0] a;"), "{text}");
}

#[test]
fn included_files_define_macros_and_missing_ones_are_listed() {
    let read = |name: &str| match name {
        "defs.vh" => Some("`define W 8\n`define FILE \"more.vh\"\n`include \"nested.vh\"\n".into()),
        "more.vh" => Some("`define MORE 1\n".into()),
        _ => None,
    };
    let options = Options {
        include: Some(&read),
        ..Options::default()
    };
    let text = "`include \"defs.vh\"\n`include `FILE\n`include \"gone.vh\"\n\
                wire [`W:`MORE] a = `UNKNOWN;\n";
    let parse = parse_expanded(text, &options);
    assert_eq!(
        parse.includes(),
        ["defs.vh", "nested.vh", "more.vh", "gone.vh"]
    );
    let missing: Vec<_> = parse
        .missing_includes()
        .iter()
        .map(|(name, range)| (name.as_str(), &text[*range]))
        .collect();
    assert_eq!(
        missing,
        [
            ("nested.vh", "`include \"defs.vh\""),
            ("gone.vh", "`include \"gone.vh\"")
        ]
    );
    let undefined: Vec<_> = (parse.undefined_macros().iter())
        .map(|(name, range)| (name.as_str(), &text[*range]))
        .collect();
    assert_eq!(undefined, [("UNKNOWN", "`UNKNOWN")]);
    assert!(
        parse
            .expanded()
            .unwrap()
            .text()
            .contains("wire [ 8 : 1 ] a")
    );
}

#[test]
fn predefined_macros_are_in_effect_in_every_file() {
    let options = Options::default();
    let headers = ["`define DW 8\n`define USE_FAST\n".to_owned()];
    let predefined = predefine(&headers, &options);
    let options = Options {
        predefined: Some(&predefined),
        ..options
    };
    let text =
        "`ifdef USE_FAST\nmodule b(input [`DW-1:0] d);\n`else\nsyntax error\n`endif\nendmodule\n";
    let parse = parse_expanded(text, &options);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    assert!(parse.undefined_macros().is_empty());
    let modules = summary::modules_of(&parse);
    assert_eq!(modules[0].ports[0].width, Some(8));
    // A file can still undefine one for itself.
    let parse = parse_expanded("`undef DW\nwire [`DW:0] a;\n", &options);
    assert_eq!(parse.undefined_macros().len(), 1);
    let parse = parse_expanded("wire [`DW:0] a;\n", &options);
    assert!(parse.undefined_macros().is_empty());
}

#[test]
fn keyword_macros_follow_the_standard() {
    // `logic` is no keyword in Verilog: the macro is not a type there.
    let text = "`define T logic\nmodule m; `T a; endmodule\n";
    let options = Options {
        standard: Standard::Sv2017,
        ..Options::default()
    };
    let parse = parse_with(text, &options);
    assert!(parse.errors().is_empty());
    assert!(
        parse
            .syntax()
            .descendants()
            .any(|n| n.kind() == SyntaxKind::DATA_DECL)
    );
}

#[test]
fn an_undefined_macro_in_a_macro_is_listed_at_the_use() {
    let text = "`define INNER `TYPO + 1\n`define A(x) (x + `INNER)\nassign c = `A(d);\n";
    let parse = expand(text);
    let undefined: Vec<_> = (parse.undefined_macros().iter())
        .map(|(name, range)| (name.as_str(), &text[*range]))
        .collect();
    assert_eq!(undefined, [("TYPO", "`A(d)")]);
    assert_eq!(parse.defined_macros(), ["INNER", "A"]);
}

#[test]
fn macros_that_repeat_each_other_are_bounded() {
    // Ten thousand terms from five lines, then a million.
    let mut text = String::from("`define A0 x+x+x+x+x+x+x+x+x+x\n");
    for i in 1..=5 {
        let uses = vec![format!("`A{}", i - 1); 10].join("+");
        text += &format!("`define A{i} {uses}\n");
    }
    let deep = format!("{text}module m(input x, output y); assign y = `A3; endmodule\n");
    let parse = expand(&deep);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    let expanded = parse.expanded().expect("macros to expand");
    assert!(expanded.text().len() > 20_000);
    // The tree is not as deep as the expression is long.
    let depth = |node: &vfl_verilog_syntax::SyntaxNode| {
        let leaves = node.descendants().filter(|n| n.first_child().is_none());
        leaves.map(|n| n.ancestors().count()).max().unwrap()
    };
    assert!(depth(&expanded.syntax()) < 1000);
    // Nor is that of an expression written out, however long.
    let terms = vec!["x"; 100_000].join(" + ");
    let long = format!("module m(input x, output y); assign y = {terms} ? x : x; endmodule\n");
    let parse = expand(&long);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    assert!(depth(&parse.syntax()) < 1000);
    // A use that makes too much is left as written.
    let huge = format!("{text}module m(input x, output y); assign y = `A5; endmodule\n");
    let parse = expand(&huge);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    assert!(parse.expanded().is_none());
}

/// What `parse_compiled` reads for the tests below.
fn read_included(name: &str) -> Option<String> {
    match name {
        "defs.vh" => Some("`ifndef DEFS\n`define DEFS\n`define W 8\n`endif\n".into()),
        "body.vh" => {
            Some("// The wires.\nwire [`W-1:0] a;\n`include \"more.vh\"\nwire c;\n".into())
        }
        "more.vh" => Some("wire b;\nwire d;\n".into()),
        "bad.vh" => Some("wire ok;\nwire = ;\n".into()),
        _ => None,
    }
}

#[test]
fn compiled_code_has_its_included_files_in_place() {
    let options = Options {
        include: Some(&read_included),
        ..Options::default()
    };
    let text = "`include \"defs.vh\"\n`include \"defs.vh\"\nmodule m;\n  \
                `include \"body.vh\"\n  wire e;\nendmodule\n";
    let parse = parse_compiled(text, &options);
    assert_eq!(parse.syntax().to_string(), text, "the tree is the file");
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    let expanded = parse.expanded().expect("files to put in place");
    assert_eq!(expanded.syntax().to_string(), expanded.text());
    // Every wire is declared in the module, the macro of `defs.vh` expanded.
    let module = expanded.syntax().first_child().expect("a module");
    let wires: Vec<String> = module
        .children()
        .filter(|c| c.kind() == SyntaxKind::NET_DECL)
        .map(|c| c.text().to_string().split_whitespace().collect())
        .collect();
    assert_eq!(
        wires,
        ["wire[8-1:0]a;", "wireb;", "wired;", "wirec;", "wiree;"]
    );
    // Where each comes from: the file and its line from 0, and the `include of the file.
    let place = |what: &str| {
        let at = TextSize::from(expanded.text().find(what).expect(what) as u32);
        let directive = expanded.range(TextRange::at(at, TextSize::from(4)));
        (expanded.included(at), directive.start())
    };
    let body = TextSize::from(text.find("`include \"body.vh\"").unwrap() as u32);
    assert_eq!(place("wire [").0, Some(("body.vh", 1)));
    assert_eq!(place("wire [").1, body);
    assert_eq!(place("wire d").0, Some(("more.vh", 1)));
    assert_eq!(place("wire c").0, Some(("body.vh", 3)));
    assert_eq!(place("wire e").0, None);
    assert_eq!(
        place("wire e").1,
        TextSize::from(text.find("wire e").unwrap() as u32)
    );
}

#[test]
fn an_error_in_an_included_file_names_the_file_and_the_line() {
    let options = Options {
        include: Some(&read_included),
        ..Options::default()
    };
    let text = "module m;\n`include \"bad.vh\"\nendmodule\n";
    let parse = parse_compiled(text, &options);
    let [error, ..] = parse.errors() else {
        panic!("expected an error");
    };
    // At the `include: an error with no extent is after it.
    assert!(text[..usize::from(error.range.end())].ends_with("`include \"bad.vh\""));
    let message = &error.message;
    assert!(
        message.ends_with("(in the included file `bad.vh`, line 2)"),
        "{message}"
    );
}

#[test]
fn expanded_code_keeps_its_includes_as_written() {
    let options = Options {
        include: Some(&read_included),
        ..Options::default()
    };
    let text = "`include \"defs.vh\"\nmodule m;\n`include \"body.vh\"\nwire [`W:0] e;\nendmodule\n";
    let parse = parse_expanded(text, &options);
    let expanded = parse.expanded().expect("a macro to expand");
    assert!(!expanded.text().contains("wire b"), "{}", expanded.text());
    assert_eq!(expanded.text().lines().count(), text.lines().count());
    assert_eq!(expanded.included(TextSize::from(30)), None);
}

#[test]
fn a_file_that_includes_itself_is_put_in_place_a_bounded_number_of_times() {
    let read = |_: &str| Some("wire w;\n`include \"self.vh\"\n`include \"self.vh\"\n".to_owned());
    let options = Options {
        include: Some(&read),
        ..Options::default()
    };
    let parse = parse_compiled("`include \"self.vh\"\n", &options);
    let expanded = parse.expanded().expect("files to put in place");
    let wires = expanded.text().matches("wire w;").count();
    assert!((1..=1024).contains(&wires), "{wires}");
}
