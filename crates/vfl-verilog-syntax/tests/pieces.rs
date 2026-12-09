//! Files that are a piece of the code of the file that includes them.

use vfl_verilog_syntax::{Options, Parse, SyntaxKind, parse_expanded, parse_with};

fn piece(text: &str) -> Parse {
    let parse = parse_expanded(text, &Options::default());
    assert_eq!(parse.syntax().to_string(), text, "the tree is the file");
    parse
}

fn kinds(parse: &Parse) -> Vec<SyntaxKind> {
    parse.syntax().children().map(|n| n.kind()).collect()
}

#[test]
fn the_statements_of_a_block() {
    let text = "// init\nint n = 3;\nx = 1;\nif (a) y <= 2;\n`WAIT(clk, 2)\n$display(\"%d\", x);\n";
    let parse = piece(text);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    assert_eq!(kinds(&parse)[0], SyntaxKind::LOCAL_DECL);
    assert_eq!(kinds(&parse).len(), 5);
    // The formatter reads the file as a file: it leaves a piece alone.
    assert!(!parse_with(text, &Options::default()).errors().is_empty());
}

#[test]
fn the_names_of_an_enum_and_other_lists() {
    for text in [
        "A,\nB,\n",
        "A = 1, B = 2",
        "CUS_ADD,\n`ifdef X\nCUS_X,\n`endif\nCUS_NOP\n",
    ] {
        let parse = piece(text);
        assert!(parse.errors().is_empty(), "{text}: {:?}", parse.errors());
        assert_eq!(kinds(&parse)[0], SyntaxKind::ENUM_MEMBER);
    }
    assert!(piece("f(1), a + b, 3").errors().is_empty());
}

#[test]
fn the_items_of_a_case() {
    let text = "2'b00: y = a;\n2'b01, 2'b10: begin y = b; end\ndefault: y = '0;\n";
    let parse = piece(text);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    assert_eq!(kinds(&parse), [SyntaxKind::CASE_ITEM; 3]);
    assert!(!piece("2'b00: y = a;\nendcase\n").errors().is_empty());
}

#[test]
fn ports_and_connections() {
    for text in [
        "input logic a,\noutput logic [3:0] y\n",
        ".clk(clk),\n.d(a & b),\n",
    ] {
        let parse = piece(text);
        assert!(parse.errors().is_empty(), "{text}: {:?}", parse.errors());
        assert_eq!(kinds(&parse), [SyntaxKind::PORT_LIST]);
    }
}

#[test]
fn the_items_of_a_class_are_not_read() {
    let text = "typedef enum {A, B} e;\nrand bit [3:0] v;\nconstraint c { v < 3; }\n\
                function void f(); return; endfunction\n";
    let parse = piece(text);
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    assert_eq!(kinds(&parse), [SyntaxKind::OPAQUE_DECL]);
}

#[test]
fn errors_in_a_file_that_is_no_piece_are_reported() {
    // A file with a design unit is not read as a piece.
    let parse = piece("package q;\n  localparam int A = ;\nendpackage\n");
    assert_eq!(parse.errors().len(), 1);
    assert_eq!(parse.errors()[0].message, "expected expression, found `;`");
    // A piece with an error has the errors of a file.
    let parse = piece("x = 1;\ny = ;\n");
    assert_eq!(parse.errors()[0].message, "expected item, found `x`");
    // With macros, the errors are those of the expanded code.
    let parse = piece("`define ONE 1\nx = `ONE;\ny = `ONE\n");
    assert!(!parse.errors().is_empty());
    let parse = piece("`define ONE 1\nx = `ONE;\ny = `ONE;\n");
    assert!(parse.errors().is_empty(), "{:?}", parse.errors());
    assert!(parse.expanded().is_some());
}
