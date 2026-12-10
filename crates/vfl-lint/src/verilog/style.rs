//! The style rules Verilog shares with VHDL: one unit per file, the file
//! header, prohibited constructs, nested comments, labels of generate
//! blocks, nesting, declarations of several names, hidden declarations,
//! the direction of ranges, magic numbers, `case` without `default`, and
//! `always_comb` instead of a list of signals.

use rustc_hash::FxHashSet;
use vfl_sema::{Edit, Fix, extra_codes};
use vfl_syntax::green_walk::{descendants_where, for_each_token};
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, TextRange, TextSize};

use super::procedures::{self, Model, Procedure};
use super::scope::{self, Kind, name_token, tokens};
use super::{Context, Unit, width};
use crate::{Finding, structure};

/// The rules that read the file as written: its comments and tokens.
pub fn text(ctx: &Context, enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    if enabled("style/file-header")
        && let Some(pattern) = ctx.header
    {
        let mut end = ctx.text.len();
        let mut found = false;
        for_each_token(ctx.root, |kind, range, _| {
            if !found && !kind.is_trivia() {
                (found, end) = (true, range.start().into());
            }
        });
        if !pattern.is_match(&ctx.text[..end]) {
            let first_line = ctx.text.find('\n').unwrap_or(ctx.text.len());
            let first_line = ctx.text[..first_line].trim_end_matches('\r').len();
            out.push(Finding::new(
                "style/file-header",
                TextRange::up_to(TextSize::from(first_line as u32)),
                "the file header does not match the configured pattern",
            ));
        }
    }
    let options = ctx.structure;
    let nested = enabled(structure::NESTED_COMMENT);
    let words = !(options.keywords.is_empty() && options.operators.is_empty());
    let attributes = !options.attributes.is_empty();
    let pragmas = !options.pragmas.is_empty();
    let prohibited = enabled(structure::PROHIBITED) && (words || attributes || pragmas);
    if !(nested || prohibited) {
        return;
    }
    for_each_token(ctx.root, |kind, range, text| match kind {
        K::LINE_COMMENT | K::BLOCK_COMMENT => {
            let inner = &text[2.min(text.len())..];
            if nested
                && kind == K::BLOCK_COMMENT
                && let Some(at) = inner.find("/*")
            {
                let start = range.start() + TextSize::from(2 + at as u32);
                out.push(Finding::new(
                    structure::NESTED_COMMENT,
                    TextRange::at(start, 2.into()),
                    "`/*` inside a block comment: block comments do not nest, so the first `*/` \
                     ends both",
                ));
            }
            if prohibited && pragmas {
                let inner = inner.trim_end_matches("*/");
                let range = TextRange::new(range.start() + TextSize::from(2), range.end());
                structure::pragma(inner, range, false, &options.pragmas, true, out);
            }
        }
        // `(* keep, mark_debug = "true" *)`.
        K::ATTRIBUTE if prohibited && attributes => {
            let inner = text.trim_start_matches("(*").trim_end_matches("*)");
            let mut offset = range.start() + TextSize::from(2);
            for part in inner.split(',') {
                let name = part.split('=').next().unwrap_or(part);
                if options
                    .attributes
                    .contains(&name.trim().to_ascii_lowercase())
                {
                    let lead = (name.len() - name.trim_start().len()) as u32;
                    out.push(Finding::new(
                        structure::PROHIBITED,
                        TextRange::at(offset + TextSize::from(lead), TextSize::of(name.trim())),
                        format!(
                            "the attribute `{}` is prohibited in this project",
                            name.trim()
                        ),
                    ));
                }
                offset += TextSize::of(part) + TextSize::from(1);
            }
        }
        _ if !prohibited || !words || kind.is_trivia() => {}
        _ if kind.is_keyword() => {
            if options.keywords.iter().any(|k| k == text) {
                out.push(Finding::new(
                    structure::PROHIBITED,
                    range,
                    format!("the keyword `{text}` is prohibited in this project"),
                ));
            }
        }
        _ => {
            let operator = text.starts_with(|c: char| c.is_ascii_punctuation() && c != '"');
            if operator
                && !matches!(kind, K::ESC_IDENT | K::SYSTEM_IDENT | K::BASED_NUMBER)
                && options.operators.iter().any(|o| o == text)
            {
                out.push(Finding::new(
                    structure::PROHIBITED,
                    range,
                    format!("the operator `{text}` is prohibited in this project"),
                ));
            }
        }
    });
}

/// `style/one-unit-per-file`: the units of the file after the first.
pub fn file(units: &[SyntaxNode], enabled: &impl Fn(&str) -> bool, out: &mut Vec<Finding>) {
    if !enabled("style/one-unit-per-file") {
        return;
    }
    let top = |u: &&SyntaxNode| u.parent().is_some_and(|p| p.kind() == K::SOURCE_FILE);
    for name in units.iter().filter(top).filter_map(name_token).skip(1) {
        out.push(Finding::new(
            "style/one-unit-per-file",
            name.text_range(),
            format!(
                "`{}` is not the first unit of this file; give it its own file",
                scope::ident(&name)
            ),
        ));
    }
}

/// The rules that read the code of a unit.
pub fn unit(
    unit: &Unit,
    procedures: &[Procedure],
    enabled: &impl Fn(&str) -> bool,
    out: &mut Vec<Finding>,
) {
    let options = unit.ctx.structure;
    let labels = enabled(structure::MISSING_LABEL) && !options.labels.is_empty();
    let depth = enabled(structure::NESTING_DEPTH);
    let multiple = enabled(structure::MULTIPLE_DECLARATIONS);
    let direction = enabled(structure::RANGE_DIRECTION);
    let magic = enabled("style/magic-number");
    let others = enabled("style/case-others");
    if enabled(extra_codes::HIDDEN_DECLARATION) {
        hidden(unit, out);
    }
    if enabled("style/process-all") {
        for procedure in procedures {
            listed_signals(unit, procedure, out);
        }
    }
    if !(labels || depth || multiple || direction || magic || others) {
        return;
    }
    // What `verilog/case-default` reports is not reported again.
    let incomplete: FxHashSet<TextRange> = (out.iter())
        .filter(|f| others && f.rule == "verilog/case-default")
        .map(|f| f.range)
        .collect();
    let wanted = |kind: K| match kind {
        K::GENERATE_BLOCK => labels,
        K::PROCEDURE | K::FUNCTION_DECL | K::TASK_DECL => depth,
        K::DATA_DECL | K::NET_DECL | K::PORT_DECL | K::PARAM_DECL | K::GENVAR_DECL => multiple,
        K::DIMENSION => direction,
        K::LITERAL => magic,
        K::CASE_STMT => others,
        _ => false,
    };
    for node in descendants_where(&unit.node, wanted) {
        match node.kind() {
            K::GENERATE_BLOCK => missing_label(&node, &options.labels, out),
            K::PROCEDURE | K::FUNCTION_DECL | K::TASK_DECL => {
                nesting(&node, options.max_depth.max(1), out);
            }
            K::DIMENSION => range_direction(unit, &node, options.ascending, out),
            K::LITERAL => magic_number(unit, &node, out),
            K::CASE_STMT => case_others(unit, &node, &incomplete, out),
            _ => multiple_declaration(&node, out),
        }
    }
}

/// A generate block between `begin` and `end` that has no name.
fn missing_label(block: &SyntaxNode, statements: &[String], out: &mut Vec<Finding>) {
    let Some(begin) = tokens(block).find(|t| t.kind() == K::BEGIN_KW) else {
        return;
    };
    let construct = block.ancestors().skip(1).find(|a| {
        matches!(
            a.kind(),
            K::GENERATE_FOR | K::GENERATE_IF | K::GENERATE_CASE | K::GENERATE_BLOCK
        )
    });
    let (what, keyword) = match construct.map(|c| c.kind()) {
        Some(K::GENERATE_FOR) => ("loop", "for"),
        Some(K::GENERATE_IF) => ("if", "if"),
        Some(K::GENERATE_CASE) => ("case", "case"),
        _ => return,
    };
    // `begin : name`, or `name : begin`.
    let labelled = block
        .children()
        .any(|n| matches!(n.kind(), K::END_LABEL | K::LABEL));
    if labelled || !statements.iter().any(|s| s == what) {
        return;
    }
    out.push(Finding::new(
        structure::MISSING_LABEL,
        begin.text_range(),
        format!(
            "the block of this `{keyword}` generate has no label: tools make up the name of its \
             scope (`genblk1`)"
        ),
    ));
}

/// Whether a statement adds a level of nesting: an `if` that is not an
/// `else if`, a `case` or a loop.
fn nests(node: &SyntaxNode) -> bool {
    match node.kind() {
        K::IF_STMT => !node.parent().is_some_and(|p| p.kind() == K::ELSE_CLAUSE),
        K::CASE_STMT
        | K::FOR_STMT
        | K::FOREACH_STMT
        | K::WHILE_STMT
        | K::DO_WHILE_STMT
        | K::REPEAT_STMT
        | K::FOREVER_STMT => true,
        _ => false,
    }
}

/// The first statement of a block, function or task nested deeper than
/// `max`.
fn nesting(body: &SyntaxNode, max: usize, out: &mut Vec<Finding>) {
    for node in body.descendants().filter(nests) {
        let depth = (node.ancestors().take_while(|a| a != body))
            .filter(nests)
            .count();
        if depth <= max {
            continue;
        }
        let keyword = tokens(&node)
            .find(|t| t.kind().is_keyword())
            .map_or(node.text_range(), |t| t.text_range());
        out.push(Finding::new(
            structure::NESTING_DEPTH,
            keyword,
            format!(
                "statements nested {depth} deep (more than {max}): move the inner part to a \
                 function or flatten the conditions"
            ),
        ));
        return;
    }
}

/// A declaration of several names: `logic a, b;`.
fn multiple_declaration(node: &SyntaxNode, out: &mut Vec<Finding>) {
    let named = |n: &SyntaxNode| matches!(n.kind(), K::DECLARATOR | K::NAME);
    let names: Vec<SyntaxNode> = node.children().filter(named).collect();
    if let [first, .., last] = names.as_slice() {
        out.push(Finding::new(
            structure::MULTIPLE_DECLARATIONS,
            super::trimmed_range(first).cover(super::trimmed_range(last)),
            format!(
                "{} objects in one declaration: declare one per line",
                names.len()
            ),
        ));
    }
}

/// A packed dimension that goes the other way than the project's.
fn range_direction(unit: &Unit, dimension: &SyntaxNode, ascending: bool, out: &mut Vec<Finding>) {
    let packed = (dimension.parent()).is_some_and(|p| p.kind() == K::DATA_TYPE);
    if !packed || width::counts_down(unit, dimension) != Some(ascending) {
        return;
    }
    let (wrong, right) = if ascending {
        ("down", "up (`[0:7]`)")
    } else {
        ("up", "down (`[7:0]`)")
    };
    out.push(Finding::new(
        structure::RANGE_DIRECTION,
        dimension.text_range(),
        format!(
            "`{}` counts {wrong}: vectors in this project count {right}",
            dimension.text()
        ),
    ));
}

/// An integer literal in a statement, other than the allowed ones.
/// Declarations, parameter values and delays are where numbers get names
/// or are what they are.
fn magic_number(unit: &Unit, node: &SyntaxNode, out: &mut Vec<Finding>) {
    let Some(value) = width::literal_value(node) else {
        return;
    };
    if i64::try_from(value).is_ok_and(|v| unit.ctx.magic_allow.contains(&v)) {
        return;
    }
    let mut in_statement = false;
    for ancestor in node.ancestors().skip(1) {
        match ancestor.kind() {
            K::PARAM_DECL
            | K::DATA_DECL
            | K::NET_DECL
            | K::PORT_DECL
            | K::PORT
            | K::TYPEDEF_DECL
            | K::DATA_TYPE
            | K::DECLARATOR
            | K::PARAM_VALUES
            | K::DEFPARAM_DECL
            | K::DELAY => return,
            K::PROCEDURE
            | K::CONTINUOUS_ASSIGN
            | K::FUNCTION_DECL
            | K::TASK_DECL
            | K::GENERATE_FOR
            | K::GENERATE_IF
            | K::GENERATE_CASE
            | K::INSTANCE => in_statement = true,
            _ => {}
        }
        if ancestor == unit.node {
            break;
        }
    }
    if in_statement {
        out.push(Finding::new(
            "style/magic-number",
            node.text_range(),
            format!(
                "magic number `{}`; give it a name with a `localparam`",
                node.text()
            ),
        ));
    }
}

/// A `case` without a `default` item.
fn case_others(
    unit: &Unit,
    case: &SyntaxNode,
    incomplete: &FxHashSet<TextRange>,
    out: &mut Vec<Finding>,
) {
    let Some(keyword) =
        tokens(case).find(|t| matches!(t.kind(), K::CASE_KW | K::CASEZ_KW | K::CASEX_KW))
    else {
        return;
    };
    let Some(first) = case.children().find(|n| n.kind() == K::CASE_ITEM) else {
        return;
    };
    if procedures::has_default(case) || incomplete.contains(&keyword.text_range()) {
        return;
    }
    let mut finding = Finding::new(
        "style/case-others",
        keyword.text_range(),
        format!("`{}` without a `default`", keyword.text()),
    );
    // `default: ;` before `endcase`, indented as the other items. Not for
    // a `unique` or `priority` case, which reports a value no item takes.
    let text = unit.ctx.text;
    let line_start = |offset: usize| text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let checked =
        tokens(case).any(|t| matches!(t.kind(), K::UNIQUE_KW | K::UNIQUE0_KW | K::PRIORITY_KW));
    if let Some(end) = tokens(case)
        .find(|t| t.kind() == K::ENDCASE_KW)
        .filter(|_| !checked)
    {
        let end = usize::from(end.text_range().start());
        let start = line_start(end);
        let item = usize::from(first.text_range().start());
        let item_start = line_start(item);
        if text[start..end].trim().is_empty() && text[item_start..item].trim().is_empty() {
            let newline = if text[..start].ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            finding = finding.with_fix(Fix {
                title: "Add `default: ;`".into(),
                edits: vec![Edit {
                    range: TextRange::empty(TextSize::from(start as u32)),
                    text: format!("{}default: ;{newline}", &text[item_start..item]),
                }],
                safe: true,
            });
        }
    }
    out.push(finding);
}

/// A declaration in a function, task or block with the name of one
/// declared around it.
fn hidden(unit: &Unit, out: &mut Vec<Finding>) {
    let what = |kind: Kind| {
        Some(match kind {
            Kind::Port(_) | Kind::HeaderPort => "port",
            Kind::Net => "net",
            Kind::Var => "variable",
            Kind::Param => "parameter",
            Kind::LocalParam => "`localparam`",
            Kind::Genvar => "genvar",
            Kind::Type => "type",
            Kind::EnumMember => "name of an `enum`",
            Kind::Function => "function",
            Kind::Task => "task",
            _ => return None,
        })
    };
    for decl in &unit.scope.decls {
        if decl.region == unit.node || what(decl.kind).is_none() {
            continue;
        }
        let inner = decl.region.text_range();
        // The nearest declaration around it.
        let outer = (unit.scope.named(&decl.name))
            .filter(|o| {
                let region = o.region.text_range();
                region != inner && region.contains_range(inner)
            })
            .filter_map(|o| Some((o, what(o.kind)?)))
            .min_by_key(|(o, _)| o.region.text_range().len());
        if let Some((outer, what)) = outer {
            out.push(Finding::new(
                extra_codes::HIDDEN_DECLARATION,
                decl.range,
                format!(
                    "`{}` hides the {what} `{}` declared at line {}",
                    decl.name,
                    decl.name,
                    unit.ctx.line(outer.range.start())
                ),
            ));
        }
    }
}

/// `style/process-all`: a combinational `always` block that lists its
/// signals, or in SystemVerilog one with `@*`, instead of `always_comb`.
fn listed_signals(unit: &Unit, procedure: &Procedure, out: &mut Vec<Finding>) {
    let (Model::Combinational { listed }, Some(event)) = (procedure.model, &procedure.event) else {
        return;
    };
    let systemverilog = unit.ctx.systemverilog;
    if procedure.keyword.kind() != K::ALWAYS_KW || !(listed || systemverilog) {
        return;
    }
    // A block that waits is not combinational logic, and `always_comb`
    // may not wait; one that makes a latch on purpose is `always_latch`.
    let waits = procedure.node.descendants().any(|n| match n.kind() {
        K::DELAY | K::WAIT_STMT => true,
        K::EVENT_CONTROL => n != *event,
        _ => false,
    });
    let latch =
        || (procedure.body.as_ref()).is_some_and(|b| procedures::infers_latch(unit, procedure, b));
    if waits || systemverilog && latch() {
        return;
    }
    let whole = procedure.keyword.text_range().cover(event.text_range());
    let (message, title, edit) = match (listed, systemverilog) {
        (true, true) => (
            "this combinational `always` block lists its signals: `always_comb` cannot leave \
             one out",
            "Use `always_comb`",
            (whole, "always_comb"),
        ),
        (true, false) => (
            "this combinational `always` block lists its signals: `always @*` cannot leave one \
             out",
            "Use `@*`",
            (event.text_range(), "@*"),
        ),
        (false, _) => (
            "`always @*` in SystemVerilog: `always_comb` also runs once at time zero, and tools \
             check that it makes no latch and that nothing else drives what it assigns",
            "Use `always_comb`",
            (whole, "always_comb"),
        ),
    };
    out.push(
        Finding::new("style/process-all", whole, message).with_fix(Fix {
            title: title.into(),
            edits: vec![Edit {
                range: edit.0,
                text: edit.1.into(),
            }],
            safe: false,
        }),
    );
}
