//! Verilog text that is not laid out token by token, moved with the code
//! around it: constructs kept as written (a `specify` block, a class) and
//! code in an `` `ifdef `` branch that is not compiled.
//!
//! A construct kept as written moves as one piece: its other lines move
//! as far as its first one did.
//!
//! Code that is not compiled is indented as the code after it (the
//! branch that is compiled instead, or what follows `` `endif ``, counting
//! the blocks and parentheses the branch leaves open or closes), keeping
//! the indentation of its lines relative to one another. When it reads as
//! whole items, statements or elements of a list (most `` `ifdef ``
//! branches do), it is formatted as such on its own, in one more layout
//! of its text. Only the white space at the start of lines and between
//! tokens changes; lines of directives keep their column, as they do in
//! code that is compiled.

use std::cell::Cell;

use vfl_config::{FormatConfig, Separator};
use vfl_verilog_syntax::SyntaxKind::*;
use vfl_verilog_syntax::{Options, Verilog};

use crate::elems::Elem;
use crate::lang::Lang;
use crate::layout::{Analysis, Line, column};
use crate::verify::lexical;

/// How deep branches that are not compiled are formatted inside one
/// another; deeper ones are only indented. Each level lays out the text
/// of the ones inside it once more.
const MAX_DEPTH: u8 = 8;

thread_local! {
    /// How many branches being formatted this one is in.
    static DEPTH: Cell<u8> = const { Cell::new(0) };
}

/// Moves or formats the elements kept as written, on the output lines
/// `spans` (first and last) or everywhere. Returns whether any changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn reindent(
    elems: &mut [Elem<Verilog>],
    an: &Analysis<Verilog>,
    lines: &[Line],
    line_of: &[usize],
    pads: &[u32],
    spans: Option<&[(usize, usize)]>,
    config: &FormatConfig,
    options: &Options,
) -> bool {
    let all = [(0, lines.len().saturating_sub(1))];
    let mut changes: Vec<(usize, String)> = Vec::new();
    for &(l0, l1) in spans.unwrap_or(&all) {
        let Some(range) = lines.get(l0..=l1).filter(|l| !l.is_empty()) else {
            continue;
        };
        for i in range[0].start..range[range.len() - 1].end {
            let elem = &elems[i];
            let inactive = elem.kind == INACTIVE;
            if !(inactive || elem.kind.is_node()) || !elem.text.contains('\n') {
                continue;
            }
            let line = &lines[line_of[i]];
            if line.verbatim {
                continue;
            }
            let text = if inactive {
                not_compiled(elem, &after(elems, an, lines, line_of, i), config, options)
            } else {
                let delta = column(line, i, elems, an, pads) as i64 - i64::from(elem.src_col);
                (delta != 0).then(|| {
                    let slots = slots(&elem.text, false, config, options);
                    shift(&elem.text, &slots, delta, config)
                })
            };
            if let Some(text) = text.filter(|t| *t != elem.text) {
                changes.push((i, text));
            }
        }
    }
    let changed = !changes.is_empty();
    for (i, text) in changes {
        elems[i].text = text;
    }
    changed
}

/// The code after code that is not compiled, which tells where that goes.
struct After {
    /// The indentation of its line.
    indent: u32,
    /// Whether it ends a block or closes parentheses.
    closes: bool,
    /// Whether it comes after the `` `endif ``, rather than being the
    /// branch compiled instead.
    past_endif: bool,
}

fn after(
    elems: &[Elem<Verilog>],
    an: &Analysis<Verilog>,
    lines: &[Line],
    line_of: &[usize],
    i: usize,
) -> After {
    let Some(k) = (i + 1..elems.len()).find(|&k| !elems[k].is_comment()) else {
        return After {
            indent: 0,
            closes: false,
            past_endif: true,
        };
    };
    let line = &lines[line_of[k]];
    After {
        indent: line.indent + line.hanging,
        closes: an.section[k] || Verilog::closes_bracket(&elems[k]),
        past_endif: elems[i + 1..k]
            .iter()
            .any(|e| e.kind == DIRECTIVE && e.text.starts_with("`endif")),
    }
}

/// How deep in blocks and parentheses the lines of code are, from where
/// the code starts: its first line, its outermost line, and the line that
/// would follow it. A line starting with `end` or `)` is as deep as the
/// line that opened what it closes.
struct Levels {
    first: i64,
    min: i64,
    end: i64,
}

fn levels(body: &str, options: &Options) -> Levels {
    let options = Options {
        include: None,
        ..*options
    };
    let (mut depth, mut first, mut min) = (0i64, None, i64::MAX);
    let mut line_start = true;
    let mut prev = WHITESPACE;
    let mut pos = 0;
    for token in vfl_verilog_syntax::lex(body, &options).tokens {
        let len = usize::from(token.len);
        let piece = &body[pos..pos + len];
        pos += len;
        if token.kind == WHITESPACE {
            line_start |= piece.contains('\n');
            continue;
        }
        if Verilog::is_comment(token.kind) {
            // A directive ends its line.
            line_start |= piece.contains('\n') || token.kind != BLOCK_COMMENT;
            continue;
        }
        let (opens, closes) = match token.kind {
            // `wait fork;` and `disable fork;` open nothing.
            FORK_KW => (!matches!(prev, WAIT_KW | DISABLE_KW), false),
            BEGIN_KW | CASE_KW | CASEX_KW | CASEZ_KW | MODULE_KW | GENERATE_KW | LPAREN
            | LBRACE => (true, false),
            END_KW | JOIN_KW | JOIN_ANY_KW | JOIN_NONE_KW | ENDCASE_KW | ENDMODULE_KW
            | ENDGENERATE_KW | RPAREN | RBRACE => (false, true),
            _ => (false, false),
        };
        depth -= i64::from(closes);
        if line_start {
            first.get_or_insert(depth);
            min = min.min(depth);
            line_start = false;
        }
        depth += i64::from(opens);
        prev = token.kind;
    }
    Levels {
        first: first.unwrap_or(0),
        min: if first.is_some() { min } else { 0 },
        end: depth,
    }
}

/// The indentation of a line of text kept as written: where it is in the
/// text, and its width.
struct Slot {
    start: usize,
    end: usize,
    width: u32,
}

/// The indentation of each line of `text` that starts with a token, but
/// lines of directives, which keep their column. Lines in the middle of a
/// token (a comment, a string, a macro definition) are not among them.
/// `at_line_start` tells whether `text` starts a line.
fn slots(text: &str, at_line_start: bool, config: &FormatConfig, options: &Options) -> Vec<Slot> {
    let mut out = Vec::new();
    collect_slots(text, 0, at_line_start, config, options, &mut out);
    out
}

fn collect_slots(
    text: &str,
    offset: usize,
    at_line_start: bool,
    config: &FormatConfig,
    options: &Options,
    out: &mut Vec<Slot>,
) {
    let options = Options {
        include: None,
        ..*options
    };
    let tokens = vfl_verilog_syntax::lex(text, &options).tokens;
    let mut pos = 0;
    let mut line_start = at_line_start;
    for (n, token) in tokens.iter().enumerate() {
        let len = usize::from(token.len);
        let piece = &text[pos..pos + len];
        let next = tokens.get(n + 1).map(|t| t.kind);
        match token.kind {
            WHITESPACE => {
                let indent = piece.rfind('\n').map(|k| k + 1).or(line_start.then_some(0));
                if let (Some(k), Some(next)) = (indent, next)
                    && !Verilog::keeps_column(next)
                {
                    out.push(Slot {
                        start: offset + pos + k,
                        end: offset + pos + len,
                        width: width(&piece[k..], config),
                    });
                }
            }
            INACTIVE if len < text.len() => {
                collect_slots(piece, offset + pos, false, config, &options, out)
            }
            kind if line_start && !Verilog::keeps_column(kind) => out.push(Slot {
                start: offset + pos,
                end: offset + pos,
                width: 0,
            }),
            _ => {}
        }
        line_start = false;
        pos += len;
    }
}

/// The columns the white space `blanks` takes at the start of a line.
fn width(blanks: &str, config: &FormatConfig) -> u32 {
    let tab = config.indent.max(1);
    blanks.chars().fold(0, |col, c| match c {
        '\t' => (col / tab + 1) * tab,
        _ => col + 1,
    })
}

/// `text` with the indentation of each of `slots` changed by `delta`
/// columns, written as the formatter writes indentation.
fn shift(text: &str, slots: &[Slot], delta: i64, config: &FormatConfig) -> String {
    let tab = config.indent.max(1) as usize;
    let mut out = String::with_capacity(text.len() + slots.len() * delta.max(0) as usize);
    let mut last = 0;
    for slot in slots {
        out.push_str(&text[last..slot.start]);
        let width = (i64::from(slot.width) + delta).max(0) as usize;
        if config.use_tabs {
            out.extend(std::iter::repeat_n('\t', width / tab));
            out.extend(std::iter::repeat_n(' ', width % tab));
        } else {
            out.extend(std::iter::repeat_n(' ', width));
        }
        last = slot.end;
    }
    out.push_str(&text[last..]);
    out
}

/// The text of `elem`, code that is not compiled, with its lines indented
/// as the code `after` it tells. `None` when it stays as it is.
fn not_compiled(
    elem: &Elem<Verilog>,
    after: &After,
    config: &FormatConfig,
    options: &Options,
) -> Option<String> {
    let text = elem.text.as_str();
    // The rest of the directive's line, the lines of the branch, and the
    // blanks before the directive that ends it.
    let (first, last) = (text.find('\n')? + 1, text.rfind('\n')? + 1);
    let body = &text[first..last];
    // Lines after `vfl: off` are left alone.
    if body.is_empty()
        || body
            .as_bytes()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"vfl:"))
    {
        return None;
    }
    let context = context(elem);
    // A leading separator hangs left of the elements of its list.
    let leading = match context {
        Some(Context::Ports | Context::RoutinePorts | Context::Parameters) => {
            config.interface_separator
        }
        Some(
            Context::Connections
            | Context::ParameterValues
            | Context::EnumMembers
            | Context::Arguments
            | Context::Concatenation
            | Context::Pattern,
        ) => config.association_separator,
        _ => Separator::Trailing,
    };
    // The code after is as deep as the line that would follow this code,
    // or as its first line when it is compiled instead of it.
    let levels = levels(body, options);
    let level = match after.past_endif {
        true => levels.end - i64::from(after.closes),
        false => levels.first,
    };
    let indent = i64::from(after.indent) + (levels.min - level) * i64::from(config.indent);
    let target = Target {
        indent: indent.max(0) as u32,
        hanging: if leading == Separator::Leading { 2 } else { 0 },
    };
    let indented = indent_to(body, target, config, options);
    let body = indented.as_deref().unwrap_or(body);
    let formatted = context.and_then(|c| format_alone(body, c, target, config, options));
    let body = formatted.or(indented)?;
    Some(format!("{}{body}{}", &text[..first], &text[last..]))
}

/// Where code that is not compiled goes: the indentation of its least
/// indented line, and how far left of it a line starting with `,` hangs.
#[derive(Clone, Copy)]
struct Target {
    indent: u32,
    hanging: u32,
}

/// `body`, whole lines, with its least indented line of code at `target`.
/// `None` when it is there already.
fn indent_to(
    body: &str,
    target: Target,
    config: &FormatConfig,
    options: &Options,
) -> Option<String> {
    let slots = slots(body, true, config, options);
    let hanging = |s: &Slot| {
        if body[s.end..].starts_with(',') {
            target.hanging
        } else {
            0
        }
    };
    let current = slots.iter().map(|s| s.width + hanging(s)).min()?;
    let delta = i64::from(target.indent) - i64::from(current);
    (delta != 0).then(|| shift(body, &slots, delta, config))
}

/// What code that is not compiled is part of, which tells how it reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    File,
    /// Items of a module, an interface or a package, which end with the
    /// given keyword.
    Items(&'static str, &'static str),
    Statements,
    CaseItems,
    GenerateCaseItems,
    Members,
    EnumMembers,
    Ports,
    RoutinePorts,
    Parameters,
    Connections,
    ParameterValues,
    Arguments,
    Concatenation,
    Pattern,
}

/// The context of `elem`, when code like it there is whole items,
/// statements or elements of a list.
fn context(elem: &Elem<Verilog>) -> Option<Context> {
    let parent = elem.parent.as_ref()?;
    Some(match parent.kind() {
        SOURCE_FILE => Context::File,
        MODULE_DECL | PROGRAM_DECL | GENERATE_REGION | GENERATE_BLOCK => {
            Context::Items("module", "endmodule")
        }
        INTERFACE_DECL => Context::Items("interface", "endinterface"),
        PACKAGE_DECL => Context::Items("package", "endpackage"),
        BLOCK_STMT | FORK_STMT | FUNCTION_DECL | TASK_DECL => Context::Statements,
        CASE_STMT => Context::CaseItems,
        GENERATE_CASE => Context::GenerateCaseItems,
        STRUCT_TYPE => Context::Members,
        ENUM_TYPE => Context::EnumMembers,
        PORT_LIST if crate::verilog::is_header_ports(parent) => Context::Ports,
        PORT_LIST => Context::RoutinePorts,
        PARAM_PORT_LIST => Context::Parameters,
        INSTANCE => Context::Connections,
        PARAM_VALUES => Context::ParameterValues,
        ARG_LIST => Context::Arguments,
        CONCAT_EXPR => Context::Concatenation,
        ASSIGNMENT_PATTERN => Context::Pattern,
        _ => return None,
    })
}

/// A directive on a line of its own before and after the code formatted on
/// its own: lines of directives stay where they are, and nothing moves
/// across them.
const MARKER: &str = "`undef vfl_kept_";

/// `body` between what makes it a file: the start of a construct of its
/// context, and the end of it.
fn wrap(body: &str, context: Context, options: &Options) -> String {
    let lexed = vfl_verilog_syntax::lex(
        body,
        &Options {
            include: None,
            ..*options
        },
    );
    let mut code = lexed
        .tokens
        .iter()
        .map(|t| t.kind)
        .filter(|&k| k != WHITESPACE && !Verilog::is_comment(k));
    let first = code.next();
    let last = code.next_back().or(first);
    // In a list, the code may start or end with a `,`: an element goes
    // before or after it. One without what the others line up.
    let named = first == Some(DOT) || (first == Some(COMMA) && code.next() == Some(DOT));
    let element = match context {
        Context::Connections | Context::ParameterValues if named => ".vfl_kept_",
        _ => "vfl_kept_",
    };
    let before = if first == Some(COMMA) { element } else { "" };
    let after = if last == Some(COMMA) { element } else { "" };
    let (open, close) = match context {
        Context::File => (String::new(), String::new()),
        Context::Items(keyword, end) => (format!("{keyword} vfl_kept_;"), end.to_owned()),
        Context::Statements => (
            "module vfl_kept_;\ntask vfl_kept_;".to_owned(),
            "endtask\nendmodule".to_owned(),
        ),
        Context::CaseItems => (
            "module vfl_kept_;\ninitial\ncase (vfl_kept_)".to_owned(),
            "endcase\nendmodule".to_owned(),
        ),
        Context::GenerateCaseItems => (
            "module vfl_kept_;\ncase (vfl_kept_)".to_owned(),
            "endcase\nendmodule".to_owned(),
        ),
        Context::Members => ("typedef struct {".to_owned(), "} vfl_kept_;".to_owned()),
        Context::EnumMembers => (
            format!("typedef enum {{\n{before}"),
            format!("{after}\n}} vfl_kept_;"),
        ),
        Context::RoutinePorts => (
            format!("module vfl_kept_;\ntask vfl_kept_ (\n{before}"),
            format!("{after}\n);\nendtask\nendmodule"),
        ),
        Context::Arguments => (
            format!("module vfl_kept_;\ninitial vfl_kept_ (\n{before}"),
            format!("{after}\n);\nendmodule"),
        ),
        Context::Concatenation => (
            format!("module vfl_kept_;\ninitial vfl_kept_ = {{\n{before}"),
            format!("{after}\n}};\nendmodule"),
        ),
        Context::Pattern => (
            format!("module vfl_kept_;\ninitial vfl_kept_ = '{{\n{before}"),
            format!("{after}\n}};\nendmodule"),
        ),
        Context::Ports => (
            format!("module vfl_kept_ (\n{before}"),
            format!("{after}\n);\nendmodule"),
        ),
        Context::Parameters => (
            format!("module vfl_kept_ #(\n{before}"),
            format!("{after}\n) ();\nendmodule"),
        ),
        Context::Connections => (
            format!("module vfl_kept_;\nvfl_kept_ vfl_kept_ (\n{before}"),
            format!("{after}\n);\nendmodule"),
        ),
        Context::ParameterValues => (
            format!("module vfl_kept_;\nvfl_kept_ #(\n{before}"),
            format!("{after}\n) vfl_kept_ ();\nendmodule"),
        ),
    };
    format!("{open}\n{MARKER}\n{body}{MARKER}\n{close}\n")
}

/// `body` formatted as what `context` holds, at `target` columns. `None`
/// when it does not read as that, or when formatting it would not give
/// the same text the next time.
fn format_alone(
    body: &str,
    context: Context,
    target: Target,
    config: &FormatConfig,
    options: &Options,
) -> Option<String> {
    let depth = DEPTH.get();
    if depth >= MAX_DEPTH {
        return None;
    }
    DEPTH.set(depth + 1);
    let once = laid_out(body, context, config, options);
    // Moved, its lines may no longer break where they would there.
    let moved = once
        .as_deref()
        .and_then(|once| indent_to(once, target, config, options));
    let stable = match &moved {
        Some(moved) => laid_out(moved, context, config, options).is_some_and(|twice| {
            indent_to(&twice, target, config, options).unwrap_or(twice) == *moved
        }),
        None => true,
    };
    DEPTH.set(depth);
    let formatted = moved.or(once).filter(|_| stable)?;
    (lexical::<Verilog>(&formatted, *options) == lexical::<Verilog>(body, *options))
        .then_some(formatted)
}

/// `body` laid out between what makes it a file. The whole file checks
/// the tokens of the result, so this does not parse it again.
fn laid_out(
    body: &str,
    context: Context,
    config: &FormatConfig,
    options: &Options,
) -> Option<String> {
    let wrapped = wrap(body, context, options);
    let root = crate::parse_valid::<Verilog>(&wrapped, *options).ok()?;
    let all = Some(0..wrapped.len());
    let out = crate::lay_out(&wrapped, &root, config, *options, all, true)
        .ok()??
        .raw;
    // The lines between the two markers.
    let start = out.find(MARKER)? + MARKER.len() + 1;
    let end = out.rfind(MARKER)?;
    out.get(start..end).map(str::to_owned)
}
