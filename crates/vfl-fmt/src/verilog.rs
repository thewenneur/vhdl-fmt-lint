//! The formatter's rules for Verilog and SystemVerilog.
//!
//! Each module item and statement starts a line; the items of a module,
//! package, interface, function or task, the statements of a
//! `begin`/`end` or `fork`/`join` block, the items of a `case` and the
//! members of a struct are indented one level. `begin` stays where it is
//! written (`if (x) begin` or on a line of its own) unless
//! `[format.verilog]` places it, `end`, `endcase`, `endmodule` and the like
//! start a line. A statement controlled by an `if`, a loop or an event
//! without `begin` keeps its line, or is indented as a continuation.
//!
//! Port, parameter and connection lists are laid out like VHDL's interface
//! and association lists; connections by position, concatenations,
//! assignment patterns and the sets of `inside` keep their line breaks,
//! and the lines after a first value written after the `{` start under
//! it. Long lines break at operators as VHDL's do, those of an index last. Directives (`` `ifdef ``, `` `define ``) are
//! laid out like comments, and code in a branch that is not compiled is
//! formatted on its own or moved with the code around it (`kept.rs`).

use rowan::{Language, NodeOrToken};
use vfl_config::{
    AlignConfig, BlankLines, BlankLinesConfig, Case, EndLabel, FormatConfig, ListLayout, Placement,
    Separator, VerilogFormatConfig,
};
use vfl_syntax::SyntaxError;
use vfl_verilog_syntax::SyntaxKind::{self, *};
use vfl_verilog_syntax::{Options, SyntaxNode, SyntaxToken, Verilog};

use crate::align::{Context, Kind, child_token, context_in};
use crate::elems::Elem;
use crate::lang::Lang;
use crate::layout::{Analysis, LAST_RESORT, Line, Operator};

impl Lang for Verilog {
    type Std<'a> = Options<'a>;

    const WHITESPACE: SyntaxKind = WHITESPACE;
    const LPAREN: SyntaxKind = LPAREN;
    const RPAREN: SyntaxKind = RPAREN;
    const SEMI: SyntaxKind = SEMI;

    fn opens_bracket(elem: &Elem<Verilog>) -> bool {
        // The braces of a struct hold items.
        elem.is_token(LPAREN) || (elem.is_token(LBRACE) && elem.parent_kind() != Some(STRUCT_TYPE))
    }

    fn closes_bracket(elem: &Elem<Verilog>) -> bool {
        elem.is_token(RPAREN) || (elem.is_token(RBRACE) && elem.parent_kind() != Some(STRUCT_TYPE))
    }

    const REBASES_BRACKETS: bool = true;

    const ALIGNS_LONG_LINES: bool = false;

    fn parse(text: &str, options: Options<'_>) -> (SyntaxNode, Vec<SyntaxError>) {
        let parsed = vfl_verilog_syntax::parse_with(text, &options);
        (parsed.syntax(), parsed.errors().to_vec())
    }

    fn lex(text: &str, options: Options<'_>) -> Vec<(SyntaxKind, usize)> {
        let mut tokens = Vec::new();
        lex_into(text, &options, &mut tokens);
        tokens
    }

    fn is_item_kind(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            MODULE_DECL
                | INTERFACE_DECL
                | PROGRAM_DECL
                | PACKAGE_DECL
                | PRIMITIVE_DECL
                | CONFIG_DECL
                | CLASS_DECL
                | CHECKER_DECL
                | EXTERN_DECL
                | PACKAGE_IMPORT
                | PACKAGE_EXPORT
                | DPI_DECL
                | TIMEUNIT_DECL
                | PARAM_DECL
                | PORT_DECL
                | NET_DECL
                | DATA_DECL
                | TYPEDEF_DECL
                | GENVAR_DECL
                | FUNCTION_DECL
                | TASK_DECL
                | MODPORT_DECL
                | DEFPARAM_DECL
                | OPAQUE_DECL
                | SPECIFY_BLOCK
                | MACRO_ITEM
                | CONTINUOUS_ASSIGN
                | PROCEDURE
                | INSTANTIATION
                | GENERATE_REGION
                | GENERATE_FOR
                | GENERATE_IF
                | GENERATE_CASE
                | GENERATE_BLOCK
                | ASSERTION_ITEM
                | STRUCT_MEMBER
                | BLOCK_STMT
                | FORK_STMT
                | IF_STMT
                | CASE_STMT
                | CASE_ITEM
                | FOR_STMT
                | FOREACH_STMT
                | WHILE_STMT
                | DO_WHILE_STMT
                | REPEAT_STMT
                | FOREVER_STMT
                | BLOCKING_ASSIGN
                | NONBLOCKING_ASSIGN
                | COMPOUND_ASSIGN
                | EXPR_STMT
                | TIMED_STMT
                | WAIT_STMT
                | DISABLE_STMT
                | EVENT_TRIGGER
                | RETURN_STMT
                | BREAK_STMT
                | CONTINUE_STMT
                | NULL_STMT
                | PROCEDURAL_CONTINUOUS
                | IMMEDIATE_ASSERT
                | LOCAL_DECL
                | OPAQUE_STMT
        )
    }

    fn in_header(node: &SyntaxNode) -> bool {
        // `module m import p::*; (...);`
        node.kind() == PACKAGE_IMPORT
            && node.parent().is_some_and(|module| {
                module
                    .children_with_tokens()
                    .find(|e| e.kind() == SEMI)
                    .is_some_and(|semi| semi.text_range().start() > node.text_range().start())
            })
    }

    fn is_container(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            MODULE_DECL
                | INTERFACE_DECL
                | PROGRAM_DECL
                | PACKAGE_DECL
                | FUNCTION_DECL
                | TASK_DECL
                | BLOCK_STMT
                | FORK_STMT
                | GENERATE_REGION
                | GENERATE_BLOCK
                | GENERATE_CASE
                | CASE_STMT
                | STRUCT_TYPE
        )
    }

    fn is_flat_container(kind: SyntaxKind) -> bool {
        kind == SOURCE_FILE
    }

    fn is_section_keyword(kind: SyntaxKind, parent: SyntaxKind) -> bool {
        match kind {
            END_KW | ENDMODULE_KW | ENDINTERFACE_KW | ENDPROGRAM_KW | ENDPACKAGE_KW
            | ENDFUNCTION_KW | ENDTASK_KW | ENDGENERATE_KW | ENDCASE_KW | JOIN_KW | JOIN_ANY_KW
            | JOIN_NONE_KW => Self::is_container(parent),
            RBRACE => parent == STRUCT_TYPE,
            _ => false,
        }
    }

    fn is_flush_keyword(kind: SyntaxKind, parent: SyntaxKind) -> bool {
        matches!(
            (kind, parent),
            (BEGIN_KW, BLOCK_STMT | GENERATE_BLOCK) | (FORK_KW, FORK_STMT) | (ELSE_KW, _)
        )
    }

    fn is_comment(kind: SyntaxKind) -> bool {
        matches!(kind, LINE_COMMENT | BLOCK_COMMENT | DIRECTIVE | INACTIVE)
    }

    fn ends_line(kind: SyntaxKind) -> bool {
        matches!(kind, LINE_COMMENT | DIRECTIVE)
    }

    fn starts_line(kind: SyntaxKind) -> bool {
        kind == DIRECTIVE
    }

    fn keeps_column(kind: SyntaxKind) -> bool {
        kind == DIRECTIVE
    }

    fn keeps_blanks(kind: SyntaxKind) -> bool {
        kind == INACTIVE
    }

    fn is_chunk(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            PRIMITIVE_DECL
                | CONFIG_DECL
                | CLASS_DECL
                | CHECKER_DECL
                | OPAQUE_DECL
                | SPECIFY_BLOCK
                | OPAQUE_STMT
                | PROPERTY_EXPR
                | PATTERN
        )
    }

    fn case_of(_kind: SyntaxKind, _config: &FormatConfig) -> Case {
        // Verilog is case sensitive.
        Case::Preserve
    }

    fn space_between(prev: &Elem<Verilog>, cur: &Elem<Verilog>, config: &FormatConfig) -> bool {
        space_between(prev, cur, config)
    }

    fn stays_on_line(elems: &[Elem<Verilog>], i: usize, config: &FormatConfig) -> bool {
        let prev = &elems[i - 1];
        // Code that is not compiled holds its own line breaks, up to the
        // directive after it.
        elems[i].kind == INACTIVE
            || prev.kind == INACTIVE
            || ends_empty_branch(prev, &elems[i])
            || (prev.kind == ATTRIBUTE && elems[i].src_newlines == 0)
            || continues_header(prev, &elems[i])
            || placement(prev, &elems[i], &config.verilog) == Placement::SameLine
    }

    fn breaks_before(elems: &[Elem<Verilog>], i: usize, config: &FormatConfig) -> bool {
        placement(&elems[i - 1], &elems[i], &config.verilog) == Placement::OwnLine
    }

    fn ends_label(elem: &Elem<Verilog>) -> bool {
        let label = elem.parent.as_ref().filter(|l| l.kind() == LABEL);
        elem.is_token(COLON)
            && label.is_some_and(|l| l.parent().and_then(|s| s.first_child()).as_ref() == Some(l))
    }

    const NESTS_BODIES: bool = true;

    fn nests_body(parent: SyntaxKind, child: SyntaxKind) -> bool {
        // A `begin` block sits at its statement's level; its statements
        // are indented as the items of a container.
        matches!(
            parent,
            IF_STMT
                | ELSE_CLAUSE
                | FOR_STMT
                | FOREACH_STMT
                | WHILE_STMT
                | DO_WHILE_STMT
                | REPEAT_STMT
                | FOREVER_STMT
                | TIMED_STMT
                | WAIT_STMT
                | PROCEDURE
                | CASE_ITEM
                | GENERATE_FOR
                | GENERATE_IF
        ) && Self::is_item_kind(child)
            && !matches!(child, BLOCK_STMT | GENERATE_BLOCK | FORK_STMT)
    }

    fn is_hanging(node: &SyntaxNode) -> bool {
        // `a ? b : c ? d : e` hangs as one.
        node.kind() == CONDITIONAL_EXPR && !is_else_value(node)
    }

    fn is_hanging_list(kind: SyntaxKind) -> bool {
        matches!(kind, CONCAT_EXPR | ASSIGNMENT_PATTERN | RANGE_LIST)
    }

    const HANGS_INITIAL_VALUES: bool = true;

    fn is_alternative(kind: SyntaxKind) -> bool {
        kind == CASE_ITEM
    }

    fn is_simple_statement(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            BLOCKING_ASSIGN
                | NONBLOCKING_ASSIGN
                | COMPOUND_ASSIGN
                | EXPR_STMT
                | NULL_STMT
                | RETURN_STMT
                | BREAK_STMT
                | CONTINUE_STMT
                | DISABLE_STMT
                | EVENT_TRIGGER
        )
    }

    fn opens_list(
        token: &SyntaxToken,
        parent: &SyntaxNode,
        config: &FormatConfig,
    ) -> Option<ListLayout> {
        if !matches!(token.kind(), LPAREN | LBRACE) {
            return None;
        }
        let layout = match parent.kind() {
            PORT_LIST | PARAM_PORT_LIST => {
                let routine = parent
                    .parent()
                    .is_some_and(|p| matches!(p.kind(), FUNCTION_DECL | TASK_DECL));
                if routine {
                    ListLayout::Preserve
                } else {
                    config.interface_list
                }
            }
            // Connections by position (those of a gate, `(clk, d, q)`, a
            // lone `.*`) read as the arguments of a call.
            INSTANCE | PARAM_VALUES if has_named_connection(parent) => config.association_list,
            // `x inside {a, [1:3]}`
            INSTANCE | PARAM_VALUES | ARG_LIST | ASSIGNMENT_PATTERN | RANGE_LIST => {
                ListLayout::Preserve
            }
            // `{2{a, b}}` and `{<<8{a, b}}` are one value.
            CONCAT_EXPR
                if !parent
                    .parent()
                    .is_some_and(|p| matches!(p.kind(), REPLICATION_EXPR | STREAMING_EXPR)) =>
            {
                ListLayout::Preserve
            }
            ENUM_TYPE => ListLayout::Auto,
            _ => return None,
        };
        let first = parent
            .children_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .find(|t| matches!(t.kind(), LPAREN | LBRACE));
        (first.as_ref() == Some(token)).then_some(layout)
    }

    fn blank_line_rule(
        elems: &[Elem<Verilog>],
        an: &Analysis<Verilog>,
        i: usize,
        config: &BlankLinesConfig,
    ) -> Option<(BlankLines, bool)> {
        blank_line_rule(elems, an, i, config)
    }

    fn edit_end_clauses(
        elems: Vec<Elem<Verilog>>,
        config: &FormatConfig,
        options: Options<'_>,
    ) -> Vec<Elem<Verilog>> {
        // Verilog has no names after `end`.
        if config.end_label == EndLabel::Preserve || !options.standard.is_systemverilog() {
            return elems;
        }
        edit_end_labels(elems, config.end_label)
    }

    fn starts_end_tail(token: &SyntaxToken) -> bool {
        Self::lexical_end_tail(token.kind())
    }

    fn lexical_end_tail(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            END_KW
                | ENDMODULE_KW
                | ENDINTERFACE_KW
                | ENDPROGRAM_KW
                | ENDPACKAGE_KW
                | ENDFUNCTION_KW
                | ENDTASK_KW
                | JOIN_KW
                | JOIN_ANY_KW
                | JOIN_NONE_KW
        )
    }

    fn in_end_tail(kind: SyntaxKind, nth: usize) -> bool {
        // `: name`
        match nth {
            0 => kind == COLON,
            1 => matches!(kind, IDENT | ESC_IDENT),
            _ => false,
        }
    }

    fn breakable_operator(token: &SyntaxToken, parent: &SyntaxNode) -> Option<Operator<Verilog>> {
        breakable_operator(token, parent)
    }

    fn reindent_kept(
        elems: &mut [Elem<Verilog>],
        an: &Analysis<Verilog>,
        lines: &[Line],
        line_of: &[usize],
        pads: &[u32],
        spans: Option<&[(usize, usize)]>,
        config: &FormatConfig,
        options: Options<'_>,
    ) -> bool {
        crate::kept::reindent(elems, an, lines, line_of, pads, spans, config, &options)
    }

    fn is_separator(kind: SyntaxKind) -> bool {
        kind == COMMA
    }

    fn is_list(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            PORT_LIST
                | PARAM_PORT_LIST
                | INSTANCE
                | PARAM_VALUES
                | ARG_LIST
                | ENUM_TYPE
                | CONCAT_EXPR
                | ASSIGNMENT_PATTERN
                | RANGE_LIST
        )
    }

    fn separator(list: &SyntaxNode, config: &FormatConfig) -> Separator {
        match list.kind() {
            PORT_LIST | PARAM_PORT_LIST => config.interface_separator,
            _ => config.association_separator,
        }
    }

    fn joins_previous_element(elem: &Elem<Verilog>) -> bool {
        // `input a, b`: a port that takes the direction and type of the one
        // before it, in a list of ports that have them.
        let Some(port) = elem.parent.as_ref().and_then(|p| p.parent()) else {
            return false;
        };
        let bare = |p: &SyntaxNode| {
            p.first_token()
                .and_then(|t| t.parent())
                .is_some_and(|n| n.kind() == NAME)
        };
        port.kind() == PORT
            && bare(&port)
            && port
                .first_token()
                .is_some_and(|t| Some(t.text_range()) == elem.src)
            && port
                .prev_sibling()
                .is_some_and(|p| p.kind() == PORT && !bare(&p))
    }

    fn is_align_block(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            MODULE_DECL
                | INTERFACE_DECL
                | PROGRAM_DECL
                | PACKAGE_DECL
                | PARAM_PORT_LIST
                | PORT_LIST
                | STRUCT_TYPE
                | ENUM_TYPE
                | FUNCTION_DECL
                | TASK_DECL
                | PROCEDURE
                | GENERATE_BLOCK
        )
    }

    #[inline]
    fn anchors_of(
        node: &SyntaxNode,
        elems: &[Elem<Verilog>],
        an: &Analysis<Verilog>,
        line: &Line,
        config: &AlignConfig,
        add: &mut impl FnMut(Kind, Context, usize),
    ) -> bool {
        anchors_of(node, elems, an, line, config, add)
    }

    fn comment_body(elem: &Elem<Verilog>) -> Option<&str> {
        if elem.kind != LINE_COMMENT {
            return None;
        }
        elem.text.strip_prefix("//")
    }

    fn normalize(_kind: SyntaxKind, text: &str) -> String {
        text.to_owned()
    }

    fn cuts_before(token: &SyntaxToken) -> bool {
        // `module m #(` and `) (`: see `continues_header`.
        !token.parent().is_some_and(|list| {
            (list.kind() == PARAM_PORT_LIST || is_header_ports(&list))
                && list.first_token().as_ref() == Some(token)
        })
    }

    fn cuts_inside(node: &SyntaxNode, _starts_line: &dyn Fn(Option<SyntaxToken>) -> bool) -> bool {
        Self::is_container(node.kind()) || Self::is_flat_container(node.kind())
    }
}

/// Whether a connection of `list` names its port or parameter: `.a(b)`,
/// `.a`.
fn has_named_connection(list: &SyntaxNode) -> bool {
    list.children()
        .any(|c| c.kind() == CONNECTION && c.first_token().is_some_and(|t| t.kind() == DOT))
}

/// The tokens of `text`, with those of code that is not compiled: a part
/// of a file lexed alone misses the macros defined above it, so code that
/// is compiled may look like it is not. Included files are not read.
fn lex_into(text: &str, options: &Options, tokens: &mut Vec<(SyntaxKind, usize)>) {
    let options = Options {
        include: None,
        ..*options
    };
    let mut pos = 0;
    for token in vfl_verilog_syntax::lex(text, &options).tokens {
        let len = usize::from(token.len);
        let inner = &text[pos..pos + len];
        pos += len;
        if token.kind == INACTIVE && len < text.len() {
            lex_into(inner, &options, tokens);
        } else {
            tokens.push((token.kind, len));
        }
    }
}

/// Whether `list` is the `(...)` of the ports of a module, not of a
/// function.
pub(crate) fn is_header_ports(list: &SyntaxNode) -> bool {
    list.kind() == PORT_LIST
        && list
            .parent()
            .is_some_and(|p| matches!(p.kind(), MODULE_DECL | INTERFACE_DECL | PROGRAM_DECL))
}

/// Whether `cur` goes on the line of `prev` in the header of a module or
/// of an instance: the `#(` of its parameters, the `(` of its ports or
/// connections, and the name of an instance after its `#(...)`. So that
/// the header reads `module m #(`, `) (` and `sub #(`, `) u (`.
fn continues_header(prev: &Elem<Verilog>, cur: &Elem<Verilog>) -> bool {
    let after_values = prev.is_token(RPAREN) && prev.parent_kind() == Some(PARAM_VALUES);
    if !(matches!(cur.kind, HASH | LPAREN) || after_values) || prev.is_comment() {
        return false;
    }
    let Some(parent) = &cur.parent else {
        return false;
    };
    let first = |node: &SyntaxNode| {
        node.first_token()
            .is_some_and(|t| Some(t.text_range()) == cur.src)
    };
    match parent.kind() {
        PARAM_PORT_LIST | PARAM_VALUES => first(parent),
        PORT_LIST => first(parent) && is_header_ports(parent),
        INSTANCE => cur.is_token(LPAREN),
        NAME => after_values && parent.parent().is_some_and(|i| i.kind() == INSTANCE),
        _ => false,
    }
}

/// Whether `elem` is the `begin` of a block that is the body of a
/// statement: after `if (...)`, `else`, a loop, `always` or the label of a
/// case item.
fn begins_body(elem: &Elem<Verilog>) -> bool {
    elem.is_token(BEGIN_KW)
        && elem.parent.as_ref().is_some_and(|block| {
            matches!(block.kind(), BLOCK_STMT | GENERATE_BLOCK)
                && !crate::kinds::is_item(block)
                && block
                    .first_token()
                    .is_some_and(|t| Some(t.text_range()) == elem.src)
        })
}

/// Whether `elem` is the last word of a block: `end`, or the name after it.
fn ends_block(elem: &Elem<Verilog>) -> bool {
    if elem.is_token(END_KW) {
        return true;
    }
    match &elem.syntax {
        // A name added after `end`.
        None => elem.kind != COLON,
        Some(NodeOrToken::Token(token)) => {
            elem.kind != COLON
                && elem.parent_kind() == Some(END_LABEL)
                && elem
                    .parent
                    .as_ref()
                    .and_then(|label| prev_code(label.clone().into()))
                    .is_some_and(|t| t.kind() == END_KW)
                && token.next_sibling_or_token().is_none()
        }
        Some(NodeOrToken::Node(_)) => false,
    }
}

/// The token before `element` that is not white space or a comment.
fn prev_code(element: rowan::SyntaxElement<Verilog>) -> Option<SyntaxToken> {
    let mut token = match element {
        NodeOrToken::Node(n) => n.first_token()?.prev_token()?,
        NodeOrToken::Token(t) => t.prev_token()?,
    };
    while token.kind() == WHITESPACE || Verilog::is_comment(token.kind()) {
        token = token.prev_token()?;
    }
    Some(token)
}

/// Where `[format.verilog]` puts `cur`, which follows `prev`: a `begin`
/// after the head of its statement, or an `else` after `end`.
/// [`Placement::Preserve`] for everything else, and after a comment.
fn placement(prev: &Elem<Verilog>, cur: &Elem<Verilog>, config: &VerilogFormatConfig) -> Placement {
    if config.begin != Placement::Preserve && !prev.is_comment() && begins_body(cur) {
        config.begin
    } else if config.else_ != Placement::Preserve
        && cur.is_token(ELSE_KW)
        && !prev.is_comment()
        && ends_block(prev)
    {
        config.else_
    } else {
        Placement::Preserve
    }
}

/// The construct `end`, a real token, ends, when a name may follow it:
/// `endmodule : m`, `end : name`.
fn ended_construct(end: &Elem<Verilog>) -> Option<&SyntaxNode> {
    let construct = end.parent.as_ref()?;
    let closes = matches!(
        (end.kind, construct.kind()),
        (ENDMODULE_KW, MODULE_DECL)
            | (ENDINTERFACE_KW, INTERFACE_DECL)
            | (ENDPROGRAM_KW, PROGRAM_DECL)
            | (ENDPACKAGE_KW, PACKAGE_DECL)
            | (ENDFUNCTION_KW, FUNCTION_DECL)
            | (ENDTASK_KW, TASK_DECL)
            | (END_KW, BLOCK_STMT | GENERATE_BLOCK)
            | (JOIN_KW | JOIN_ANY_KW | JOIN_NONE_KW, FORK_STMT)
    );
    (closes && end.is_token(end.kind)).then_some(construct)
}

/// The only token of `node`, when it is a plain name.
fn plain_name(node: &SyntaxNode) -> Option<SyntaxToken> {
    let mut tokens = node
        .children_with_tokens()
        .filter(|e| e.kind() != WHITESPACE && !Verilog::is_comment(e.kind()));
    let name = tokens.next()?.into_token()?;
    (tokens.next().is_none() && matches!(name.kind(), IDENT | ESC_IDENT)).then_some(name)
}

/// The name of `construct`, which may be repeated after its `end`: that of
/// a module, function or the like, or of a block (`begin : name`,
/// `name: begin`).
fn construct_name(construct: &SyntaxNode) -> Option<SyntaxToken> {
    let child = |kind: SyntaxKind| construct.children().find(|c| c.kind() == kind);
    match construct.kind() {
        BLOCK_STMT | GENERATE_BLOCK | FORK_STMT => {
            if let Some(label) = child(LABEL) {
                return label
                    .first_token()
                    .filter(|t| matches!(t.kind(), IDENT | ESC_IDENT));
            }
            // `begin : name`, not the name after `end`.
            let label = child(END_LABEL)?;
            let opens = prev_code(label.clone().into())
                .is_some_and(|t| matches!(t.kind(), BEGIN_KW | FORK_KW));
            let mut tokens = label
                .children_with_tokens()
                .filter(|e| e.kind() != WHITESPACE && !Verilog::is_comment(e.kind()))
                .skip(1);
            let name = tokens.next()?.into_token()?;
            let plain = tokens.next().is_none() && matches!(name.kind(), IDENT | ESC_IDENT);
            (opens && plain).then_some(name)
        }
        _ => plain_name(&child(NAME)?),
    }
}

/// Whether `end` is compiled whenever `name`, before it, is: no
/// `` `else ``, `` `elsif `` or `` `endif `` between them leaves the
/// branch `name` is in. A name added after `end` would not match the one
/// the other branch declares.
fn same_branch(construct: &SyntaxNode, name: &SyntaxToken, end: &SyntaxToken) -> bool {
    let from = name.text_range().end();
    let to = end.text_range().start();
    let mut depth = 0u32;
    for token in construct
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .skip_while(|t| t.text_range().start() < from)
        .take_while(|t| t.text_range().start() < to)
        .filter(|t| t.kind() == DIRECTIVE)
    {
        let text = token.text();
        if text.starts_with("`ifdef") || text.starts_with("`ifndef") {
            depth += 1;
        } else if text.starts_with("`endif") {
            if depth == 0 {
                return false;
            }
            depth -= 1;
        } else if depth == 0 && (text.starts_with("`else") || text.starts_with("`elsif")) {
            return false;
        }
    }
    true
}

/// Adds or removes the names after `end`, `endmodule` and the like.
fn edit_end_labels(elems: Vec<Elem<Verilog>>, end_label: EndLabel) -> Vec<Elem<Verilog>> {
    let mut out = Vec::with_capacity(elems.len());
    let mut i = 0;
    while i < elems.len() {
        let elem = &elems[i];
        out.push(elem.clone());
        i += 1;
        let Some(construct) = ended_construct(elem) else {
            continue;
        };
        let Some(end) = elem.syntax.as_ref().and_then(|s| s.as_token()) else {
            continue;
        };
        // The name there already, past comments.
        let mut after = end.next_sibling_or_token();
        while after
            .as_ref()
            .is_some_and(|e| e.kind() == WHITESPACE || Verilog::is_comment(e.kind()))
        {
            after = after.and_then(|e| e.next_sibling_or_token());
        }
        let label = after
            .and_then(NodeOrToken::into_node)
            .filter(|n| n.kind() == END_LABEL);
        match (end_label, label) {
            (EndLabel::Remove, Some(label)) => {
                // `: name` right after `end`, and nothing else.
                let is = |k: usize, kind: &[SyntaxKind]| {
                    elems.get(k).is_some_and(|e| {
                        kind.contains(&e.kind) && e.parent.as_ref() == Some(&label)
                    })
                };
                let whole = elems
                    .get(i + 1)
                    .and_then(|e| e.src)
                    .is_some_and(|r| r.end() == label.text_range().end());
                if is(i, &[COLON]) && is(i + 1, &[IDENT, ESC_IDENT]) && whole {
                    i += 2;
                }
            }
            (EndLabel::Add, None) => {
                let Some(name) =
                    construct_name(construct).filter(|n| same_branch(construct, n, end))
                else {
                    continue;
                };
                let synthetic = |kind: SyntaxKind, text: &str| Elem {
                    kind,
                    text: text.to_owned(),
                    syntax: None,
                    parent: Some(construct.clone()),
                    src: None,
                    src_newlines: 0,
                    src_col: 0,
                };
                out.push(synthetic(COLON, ":"));
                out.push(synthetic(name.kind(), name.text()));
            }
            _ => {}
        }
    }
    out
}

/// The outermost item starting at `elem`.
fn item_at(elem: &Elem<Verilog>) -> Option<SyntaxNode> {
    let syntax = elem.syntax.as_ref()?;
    let start = syntax.text_range().start();
    let first = match syntax {
        NodeOrToken::Node(n) => n.clone(),
        NodeOrToken::Token(t) => t.parent()?,
    };
    first
        .ancestors()
        .take_while(|n| n.text_range().start() == start)
        .filter(crate::kinds::is_item::<Verilog>)
        .last()
}

/// Declarations that `between_declaration_groups` keeps apart when they
/// follow one another.
fn declaration_group(kind: SyntaxKind) -> Option<u8> {
    Some(match kind {
        PACKAGE_IMPORT => 0,
        PARAM_DECL => 1,
        PORT_DECL => 2,
        TYPEDEF_DECL => 3,
        NET_DECL | DATA_DECL => 4,
        GENVAR_DECL => 5,
        FUNCTION_DECL | TASK_DECL => 6,
        _ => return None,
    })
}

fn blank_line_rule(
    elems: &[Elem<Verilog>],
    an: &Analysis<Verilog>,
    i: usize,
    config: &BlankLinesConfig,
) -> Option<(BlankLines, bool)> {
    let begins = |e: &Elem<Verilog>| {
        e.is_token(BEGIN_KW) && matches!(e.parent_kind(), Some(BLOCK_STMT | GENERATE_BLOCK))
    };
    let prev = &elems[i - 1];
    // After `begin`, or `begin : name`.
    let named = i >= 3
        && prev.kind != COLON
        && prev.parent_kind() == Some(END_LABEL)
        && begins(&elems[i - 3]);
    if begins(prev) || named {
        return config.after_begin.map(|r| (r, false));
    }
    if begins(&elems[i]) {
        return config.before_begin.map(|r| (r, false));
    }
    if an.section[i] {
        return config.before_end.map(|r| (r, false));
    }
    if !an.item_start[i] {
        return None;
    }
    let item = item_at(&elems[i])?;
    // The item just before, in the same construct: none for the first one.
    let prev = (0..i).rev().find(|&k| !elems[k].is_comment())?;
    let parent = item.parent()?;
    let last = match &elems[prev].syntax {
        Some(NodeOrToken::Node(n)) => n.clone(),
        Some(NodeOrToken::Token(t)) => t.parent()?,
        // A name added after `end`.
        None => elems[prev].parent.clone()?,
    };
    let before = last
        .ancestors()
        .find(|n| n.parent().as_ref() == Some(&parent))
        .filter(crate::kinds::is_item::<Verilog>)?;
    if matches!(
        item.kind(),
        PROCEDURE | GENERATE_REGION | GENERATE_FOR | GENERATE_IF | GENERATE_CASE
    ) {
        return config.before_process.map(|r| (r, true));
    }
    let rule = config.between_declaration_groups?;
    let group = declaration_group(item.kind())?;
    let other = declaration_group(before.kind())?;
    (other != group).then_some((rule, true))
}

/// Whether `cur` is a directive right after `prev`, one that opens a
/// branch: the branch may not be compiled, and white space between them
/// would then be code that is not.
fn ends_empty_branch(prev: &Elem<Verilog>, cur: &Elem<Verilog>) -> bool {
    prev.kind == DIRECTIVE
        && cur.kind == DIRECTIVE
        && !spaced_in_source(prev, cur)
        // No other directive starts with these words.
        && ["`ifdef", "`ifndef", "`elsif", "`else"]
            .iter()
            .any(|d| prev.text.starts_with(d))
}

/// Whether there was white space between two elements in the source.
fn spaced_in_source(prev: &Elem<Verilog>, cur: &Elem<Verilog>) -> bool {
    match (prev.src, cur.src) {
        (Some(p), Some(c)) => p.end() < c.start(),
        _ => true,
    }
}

/// Whether `prev` and `cur`, both operators, lex differently once
/// written together.
fn would_join(prev: &Elem<Verilog>, cur: &Elem<Verilog>) -> bool {
    let operator =
        |text: &str| !text.is_empty() && text.bytes().all(|b| b"+-*/%<>=!~&|^?:@#'.".contains(&b));
    operator(&prev.text) && operator(&cur.text) && joined_lexes_differently(prev, cur)
}

/// Whether `prev` and `cur` lex differently once written together.
fn joined_lexes_differently(prev: &Elem<Verilog>, cur: &Elem<Verilog>) -> bool {
    let joined = format!("{}{}", prev.text, cur.text);
    let lexed = vfl_verilog_syntax::lex(&joined, &Options::default());
    !matches!(&lexed.tokens[..], [a, b] if a.kind == prev.kind && b.kind == cur.kind)
}

/// Whether `elem` is the operator of a prefix expression: `~a`, `-1`, `!x`.
fn is_prefix_operator(elem: &Elem<Verilog>) -> bool {
    elem.parent.as_ref().is_some_and(|p| {
        p.kind() == UNARY_EXPR
            && p.first_token()
                .is_some_and(|t| Some(t.text_range()) == elem.src)
    })
}

/// Whether `elem` is a token of an expression between brackets: an index,
/// a range or a dimension.
fn in_brackets(elem: &Elem<Verilog>) -> bool {
    elem.parent.as_ref().is_some_and(node_in_brackets)
}

/// Whether the tokens of `parent` are between brackets.
fn node_in_brackets(parent: &SyntaxNode) -> bool {
    let mut child: Option<SyntaxNode> = None;
    for n in parent.ancestors() {
        match n.kind() {
            ARG_LIST | PAREN_EXPR | CONCAT_EXPR | RANGE_LIST => return false,
            DIMENSION | VALUE_RANGE => return true,
            // `x.y[i]`: the indexed name is not between the brackets.
            INDEX_EXPR if child.is_some() && child != n.first_child() => return true,
            kind if Verilog::is_item_kind(kind) => return false,
            _ => {}
        }
        child = Some(n);
    }
    false
}

/// The `:` of a range, `+:` and `-:`: no space around them.
fn is_range_colon(elem: &Elem<Verilog>) -> bool {
    match elem.kind {
        PLUS_COLON | MINUS_COLON => true,
        COLON => matches!(
            elem.parent_kind(),
            Some(DIMENSION | INDEX_EXPR | VALUE_RANGE | MINTYPMAX_EXPR)
        ),
        _ => false,
    }
}

fn is_binary_operator(elem: &Elem<Verilog>) -> bool {
    elem.parent_kind() == Some(BINARY_EXPR) && !elem.kind.is_node() && elem.kind != IDENT
}

/// Whether a space goes between `prev` and `cur` when they share a line.
fn space_between(prev: &Elem<Verilog>, cur: &Elem<Verilog>, config: &FormatConfig) -> bool {
    if prev.kind == INACTIVE || cur.kind == INACTIVE || ends_empty_branch(prev, cur) {
        return false;
    }
    if prev.is_comment() || cur.is_comment() {
        return true;
    }
    // An escaped identifier ends at white space.
    if prev.kind == ESC_IDENT {
        return true;
    }
    // A macro written apart from what follows or precedes it, which would
    // read as another macro or as a call once joined: `` `OP x ``.
    if (matches!(prev.kind, MACRO_REF | MACRO_CALL) || matches!(cur.kind, MACRO_REF | MACRO_CALL))
        && spaced_in_source(prev, cur)
        && joined_lexes_differently(prev, cur)
    {
        return true;
    }
    // Operators written apart that would read as one: `- -a`, `~ &b`.
    if spaced_in_source(prev, cur) && would_join(prev, cur) {
        return true;
    }
    // A number whose size or digits are a macro is kept as written:
    // `` `W'd1 ``, `` 8'h`VALUE ``.
    if (cur.kind == BASED_NUMBER && cur.parent_kind() == Some(MACRO_EXPR))
        || (matches!(cur.kind, MACRO_REF | MACRO_CALL) && cur.parent_kind() == Some(LITERAL))
    {
        return spaced_in_source(prev, cur);
    }
    // `'1b` lexes as `'`, `1` and `b`: a space after the `1` would make
    // `'1` one token.
    if matches!(prev.kind, INT_NUMBER | REAL_NUMBER)
        && !spaced_in_source(prev, cur)
        && cur
            .text
            .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
    {
        return false;
    }
    // The arguments of a macro are kept as written.
    if cur.parent_kind() == Some(MACRO_ARGS) {
        return cur.kind != LPAREN && spaced_in_source(prev, cur);
    }
    if cur.kind == SEMI && cur.parent_kind() == Some(NULL_STMT) && prev.kind == COLON {
        // `default: ;`
        return true;
    }
    if matches!(cur.kind, SEMI | COMMA | RPAREN | RBRACKET) {
        return false;
    }
    if cur.kind == RBRACE {
        return cur.parent_kind() == Some(STRUCT_TYPE);
    }
    if matches!(
        prev.kind,
        LPAREN | LBRACKET | LBRACE | DOT | HASH | HASH2 | AT | AT2 | COLON2
    ) {
        return false;
    }
    if cur.kind == COLON2 {
        return false;
    }
    if is_range_colon(prev) || is_range_colon(cur) {
        return false;
    }
    if is_prefix_operator(prev) {
        return false;
    }
    match cur.kind {
        DOT => !matches!(cur.parent_kind(), Some(FIELD_EXPR | NAME_REF)),
        TICK => {
            // `'{...}` starts a value; `t'(x)` and `t'{...}` are one.
            cur.parent.as_ref().is_some_and(|p| {
                p.kind() == ASSIGNMENT_PATTERN
                    && p.first_token()
                        .is_some_and(|t| Some(t.text_range()) == cur.src)
            })
        }
        // `' da` would read as a based number.
        _ if prev.kind == TICK => {
            spaced_in_source(prev, cur) && joined_lexes_differently(prev, cur)
        }
        COLON => match cur.parent_kind() {
            Some(CONDITIONAL_EXPR) => true,
            // `begin : name`, `end : name`, and the `:` added after `end`.
            Some(END_LABEL) => config.space_before_label_colon,
            _ => cur.syntax.is_none() && config.space_before_label_colon,
        },
        PLUS2 | MINUS2 if cur.parent_kind() == Some(POSTFIX_EXPR) => false,
        LBRACKET => {
            if cur.parent_kind() == Some(INDEX_EXPR) || prev.kind == RBRACKET {
                false
            } else if prev.parent_kind() == Some(NAME) {
                // An unpacked dimension after a declared name.
                spaced_in_source(prev, cur)
            } else {
                true
            }
        }
        LBRACE => {
            let grandparent = cur
                .parent
                .as_ref()
                .and_then(|p| p.parent())
                .map(|g| g.kind());
            match (cur.parent_kind(), grandparent) {
                (Some(CONCAT_EXPR), Some(REPLICATION_EXPR)) => false,
                (Some(CONCAT_EXPR), Some(STREAMING_EXPR)) => spaced_in_source(prev, cur),
                _ => true,
            }
        }
        LPAREN => {
            if matches!(
                cur.parent_kind(),
                Some(ARG_LIST | CONNECTION | NAMED_ARG | CAST_EXPR)
            ) {
                return false;
            }
            if cur.parent_kind() == Some(PORT_LIST)
                && cur
                    .parent
                    .as_ref()
                    .and_then(|p| p.parent())
                    .is_some_and(|p| matches!(p.kind(), FUNCTION_DECL | TASK_DECL))
            {
                return false;
            }
            if matches!(
                prev.kind,
                IF_KW
                    | FOR_KW
                    | FOREACH_KW
                    | WHILE_KW
                    | CASE_KW
                    | CASEX_KW
                    | CASEZ_KW
                    | REPEAT_KW
                    | WAIT_KW
            ) {
                return config.space_after_keyword;
            }
            true
        }
        _ if (is_binary_operator(prev) || is_binary_operator(cur))
            && (in_brackets(prev) || in_brackets(cur)) =>
        {
            spaced_in_source(prev, cur)
        }
        _ => true,
    }
}

/// Whether `node` is the value after the `:` of a conditional expression.
fn is_else_value(node: &SyntaxNode) -> bool {
    node.parent()
        .is_some_and(|p| p.kind() == CONDITIONAL_EXPR && p.last_child().as_ref() == Some(node))
}

/// How loosely a binary operator binds: the lower, the earlier an
/// expression breaks at it. `**` never breaks.
fn operator_class(kind: SyntaxKind) -> Option<u8> {
    Some(match kind {
        PIPE2 | ARROW | EQUIV => 1,
        AMP2 => 2,
        PIPE => 3,
        CARET | TILDE_CARET => 4,
        AMP => 5,
        EQ2 | NEQ | EQ3 | NEQ2 | EQ2_Q | NEQ_Q => 6,
        LT | LTE | GT | GTE => 7,
        SHL | SHR | ASHL | ASHR => 8,
        PLUS | MINUS => 9,
        STAR | SLASH | PERCENT => 10,
        _ => return None,
    })
}

/// The class of the operator of a binary expression.
fn binary_class(node: &SyntaxNode) -> Option<u8> {
    node.children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find_map(|t| operator_class(t.kind()))
}

/// Where a long line may break: binary operators (those between brackets
/// last), the `:` of conditional values (`c ? a : b`), the `or` and `,`
/// of a list of events and the `,` between the names of a declaration.
fn breakable_operator(token: &SyntaxToken, parent: &SyntaxNode) -> Option<Operator<Verilog>> {
    let kind = token.kind();
    match parent.kind() {
        CONDITIONAL_EXPR if kind == COLON => {
            let mut chain = parent.clone();
            while is_else_value(&chain) {
                chain = chain.parent()?;
            }
            Some(Operator {
                class: 0,
                after_only: true,
                chain,
            })
        }
        NET_DECL | DATA_DECL | PORT_DECL | PARAM_DECL | GENVAR_DECL | STRUCT_MEMBER
            if kind == COMMA =>
        {
            Some(Operator {
                class: 0,
                after_only: true,
                chain: parent.clone(),
            })
        }
        EVENT_CONTROL if matches!(kind, OR_KW | COMMA) => Some(Operator {
            class: 0,
            after_only: false,
            chain: parent.clone(),
        }),
        BINARY_EXPR => {
            let class = operator_class(kind)?;
            // `a + b - c` nests as `(a + b) - c`: one chain.
            let mut chain = parent.clone();
            while let Some(up) = chain
                .parent()
                .filter(|p| p.kind() == BINARY_EXPR && binary_class(p) == Some(class))
            {
                chain = up;
            }
            // An index or a range reads better whole.
            let last = if node_in_brackets(parent) {
                LAST_RESORT
            } else {
                0
            };
            Some(Operator {
                class: class | last,
                after_only: false,
                chain,
            })
        }
        _ => None,
    }
}

/// The element index of the first token of `node`'s first child node of
/// kind `kind`.
fn child_node(node: &SyntaxNode, an: &Analysis<Verilog>, kind: SyntaxKind) -> Option<usize> {
    node.children()
        .find(|c| c.kind() == kind)
        .and_then(|c| c.first_token())
        .and_then(|t| an.index.get(&t.text_range().start()).copied())
}

/// The anchors of a declaration: its type (after a direction or
/// `parameter`), the name it declares and its initial value.
fn declaration_anchors(
    node: &SyntaxNode,
    an: &Analysis<Verilog>,
    ctx: Context,
    (ty, name, default): (bool, bool, bool),
    add: &mut impl FnMut(Kind, Context, usize),
) {
    let keyword = child_token(
        node,
        an,
        &[
            INPUT_KW,
            OUTPUT_KW,
            INOUT_KW,
            REF_KW,
            PARAMETER_KW,
            LOCALPARAM_KW,
        ],
    );
    // A port's name is a direct child; a declaration's is in its first
    // declarator, with its initial value.
    let declarator = node.children().find(|c| c.kind() == DECLARATOR);
    let holder = declarator.as_ref().unwrap_or(node);
    let name_at = child_node(holder, an, NAME);
    if ty && keyword.is_some() {
        // Without a type, the name sits where the type would.
        if let Some(t) = child_node(node, an, DATA_TYPE).or(name_at) {
            add(Kind::PortType, ctx, t);
        }
    }
    if name && let Some(n) = name_at {
        add(Kind::Name, ctx, n);
    }
    if default && let Some(eq) = child_token(holder, an, &[EQ]) {
        add(Kind::InterfaceDefault, ctx, eq);
    }
}

fn anchors_of(
    node: &SyntaxNode,
    elems: &[Elem<Verilog>],
    an: &Analysis<Verilog>,
    line: &Line,
    config: &AlignConfig,
    add: &mut impl FnMut(Kind, Context, usize),
) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let ctx = context_in(&parent, config);
    match node.kind() {
        PORT => {
            let wants = (
                config.port_mode,
                config.port_colon,
                config.interface_default,
            );
            declaration_anchors(node, an, ctx, wants, add);
            true
        }
        PARAM_DECL if parent.kind() == PARAM_PORT_LIST => {
            let wants = (
                config.port_mode,
                config.generic_colon,
                config.interface_default,
            );
            declaration_anchors(node, an, ctx, wants, add);
            true
        }
        PARAM_DECL | PORT_DECL | NET_DECL | DATA_DECL | STRUCT_MEMBER => {
            // Port declarations, parameters and other declarations each
            // line up among themselves.
            let class = match node.kind() {
                NET_DECL => DATA_DECL,
                kind => kind,
            };
            let ctx = (ctx.0, ctx.1, Verilog::kind_to_raw(class).0);
            let d = config.declaration;
            declaration_anchors(node, an, ctx, (d, d, d), add);
            true
        }
        ENUM_MEMBER => {
            if config.declaration
                && let Some(eq) = child_token(node, an, &[EQ])
            {
                add(Kind::DeclDefault, ctx, eq);
            }
            true
        }
        CONTINUOUS_ASSIGN => {
            if config.assignment
                && let Some(op) = node
                    .children()
                    .find(|c| c.kind() == ASSIGN_EXPR)
                    .and_then(|a| child_token(&a, an, &[EQ]))
            {
                add(Kind::Assign, ctx, op);
            }
            true
        }
        BLOCKING_ASSIGN | NONBLOCKING_ASSIGN | COMPOUND_ASSIGN => {
            if config.assignment
                && let Some(op) = assignment_operator(node, an)
            {
                add(Kind::Assign, ctx, op);
            }
            true
        }
        CONNECTION => {
            if config.association
                && let Some(open) = child_token(node, an, &[LPAREN])
            {
                add(Kind::Arrow, ctx, open);
            }
            true
        }
        CASE_ITEM => {
            // Only when a statement follows on the same line.
            let Some(colon) = child_token(node, an, &[COLON])
                .filter(|&c| c + 1 < line.end && !elems[c + 1].is_comment())
            else {
                return true;
            };
            if config.case_choice {
                add(Kind::CaseArrow, ctx, colon + 1);
            }
            if config.case_choice
                && config.assignment
                && let Some(op) = statement_assignment(&elems[colon + 1], an)
            {
                add(Kind::AlternativeAssign, ctx, op);
            }
            true
        }
        _ => false,
    }
}

fn assignment_operator(node: &SyntaxNode, an: &Analysis<Verilog>) -> Option<usize> {
    node.children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|t| {
            matches!(
                t.kind(),
                EQ | LTE
                    | PLUS_EQ
                    | MINUS_EQ
                    | STAR_EQ
                    | SLASH_EQ
                    | PERCENT_EQ
                    | AMP_EQ
                    | PIPE_EQ
                    | CARET_EQ
                    | SHL_EQ
                    | SHR_EQ
                    | ASHL_EQ
                    | ASHR_EQ
            )
        })
        .and_then(|t| an.index.get(&t.text_range().start()).copied())
}

/// The operator of the assignment statement starting at `elem`.
fn statement_assignment(elem: &Elem<Verilog>, an: &Analysis<Verilog>) -> Option<usize> {
    let token = elem.syntax.as_ref()?.as_token()?.clone();
    let start = token.text_range().start();
    token
        .parent_ancestors()
        .take_while(|n| n.text_range().start() == start)
        .find(|n| {
            matches!(
                n.kind(),
                BLOCKING_ASSIGN | NONBLOCKING_ASSIGN | COMPOUND_ASSIGN
            )
        })
        .and_then(|stmt| assignment_operator(&stmt, an))
}
