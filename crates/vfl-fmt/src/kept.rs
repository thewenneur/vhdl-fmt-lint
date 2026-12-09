//! Verilog text that is not laid out token by token, moved with the code
//! around it: constructs kept as written (a `specify` block, a class) and
//! code in an `` `ifdef `` branch that is not compiled.
//!
//! A construct kept as written moves as one piece: its other lines move
//! as far as its first one did.
//!
//! Code that is not compiled is indented as the code after it, keeping
//! the indentation of its lines relative to one another. When it reads as
//! whole items, statements, ports or connections (most `` `ifdef ``
//! branches do), it is formatted as such on its own. Only the white space
//! at the start of lines and between tokens changes; lines of directives
//! keep their column, as they do in code that is compiled.

use std::cell::Cell;

use vfl_config::{FormatConfig, LineEnding, Separator};
use vfl_verilog_syntax::SyntaxKind::*;
use vfl_verilog_syntax::{Options, Verilog};

use crate::elems::Elem;
use crate::lang::Lang;
use crate::layout::{Analysis, Line, column};
use crate::verify::lexical;

/// Branches larger than this are only indented, not formatted.
const MAX_FORMATTED: usize = 256 * 1024;

/// How deep branches that are not compiled are formatted inside one
/// another; deeper ones are only indented.
const MAX_DEPTH: u8 = 2;

thread_local! {
    /// How many branches being formatted this one is in.
    static DEPTH: Cell<u8> = const { Cell::new(0) };
}

pub(crate) fn reindent(
    elems: &mut [Elem<Verilog>],
    an: &Analysis<Verilog>,
    lines: &[Line],
    line_of: &[usize],
    pads: &[u32],
    config: &FormatConfig,
    options: &Options,
) {
    let mut changes: Vec<(usize, String)> = Vec::new();
    for (i, elem) in elems.iter().enumerate() {
        let inactive = elem.kind == INACTIVE;
        if !(inactive || elem.kind.is_node()) || !elem.text.contains('\n') {
            continue;
        }
        let line = &lines[line_of[i]];
        if line.verbatim {
            continue;
        }
        let text = if inactive {
            // As the code after it, or inside what that code closes.
            let next = (i + 1..elems.len()).find(|&k| !elems[k].is_comment());
            let target = next.map_or(0, |k| {
                let closes = an.section[k] || Verilog::closes_bracket(&elems[k]);
                let line = &lines[line_of[k]];
                line.indent + line.hanging + if closes { config.indent } else { 0 }
            });
            not_compiled(elem, target, config, options)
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
    for (i, text) in changes {
        elems[i].text = text;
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
/// by `target` columns. `None` when it stays as it is.
fn not_compiled(
    elem: &Elem<Verilog>,
    target: u32,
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
        Some(Context::Ports | Context::Parameters) => config.interface_separator,
        Some(Context::Connections | Context::ParameterValues) => config.association_separator,
        _ => Separator::Trailing,
    };
    let target = Target {
        indent: target,
        hanging: if leading == Separator::Leading { 2 } else { 0 },
    };
    let indented = indent_to(body, target, config, options);
    let body = indented.as_deref().unwrap_or(body);
    let formatted = context.and_then(|c| format_stable(body, c, target, config, options));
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
    Members,
    Ports,
    Parameters,
    Connections,
    ParameterValues,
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
        STRUCT_TYPE => Context::Members,
        // Not the ports of a function.
        PORT_LIST if crate::verilog::is_header_ports(parent) => Context::Ports,
        PARAM_PORT_LIST => Context::Parameters,
        INSTANCE => Context::Connections,
        PARAM_VALUES => Context::ParameterValues,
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
        Context::Members => ("typedef struct {".to_owned(), "} vfl_kept_;".to_owned()),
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
fn format_stable(
    body: &str,
    context: Context,
    target: Target,
    config: &FormatConfig,
    options: &Options,
) -> Option<String> {
    let depth = DEPTH.get();
    if body.len() > MAX_FORMATTED || depth >= MAX_DEPTH {
        return None;
    }
    DEPTH.set(depth + 1);
    let once = format_alone(body, context, target, config, options);
    let twice = once
        .as_deref()
        .and_then(|once| format_alone(once, context, target, config, options));
    DEPTH.set(depth);
    once.filter(|once| twice.as_ref() == Some(once))
}

fn format_alone(
    body: &str,
    context: Context,
    target: Target,
    config: &FormatConfig,
    options: &Options,
) -> Option<String> {
    let config = FormatConfig {
        line_ending: LineEnding::Lf,
        ..config.clone()
    };
    let out =
        crate::format_with::<Verilog>(&wrap(body, context, options), &config, *options).ok()?;
    // The lines between the two markers.
    let start = out.find(MARKER)? + MARKER.len() + 1;
    let end = out.rfind(MARKER)?;
    let formatted = out.get(start..end)?;
    let formatted = indent_to(formatted, target, &config, options).unwrap_or(formatted.to_owned());
    (lexical::<Verilog>(&formatted, *options) == lexical::<Verilog>(body, *options))
        .then_some(formatted)
}
