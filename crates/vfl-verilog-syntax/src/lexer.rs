//! The lexer: splits source text into tokens, trivia included, and runs the
//! parts of the preprocessor that decide which tokens the parser sees.
//!
//! Lexing never fails. Malformed input produces tokens that still cover every
//! byte, plus an error for each problem found.
//!
//! Directives become `DIRECTIVE` trivia. The lexer keeps the set of defined
//! macros (from `` `define ``, `` `undef ``, the options and included files)
//! to choose the compiled branch of `` `ifdef `` / `` `ifndef `` /
//! `` `elsif `` / `` `else ``; the other branches become `INACTIVE` trivia.
//!
//! Macro uses stay in the tokens as they are written. [`lex_expanded`]
//! gives, next to them, the tokens with each use replaced by what it
//! stands for (an [`Expansion`]). The lexer also says what kind of code
//! the macro of a use stands for (a [`Shape`]), so that the parser can
//! take `` logic `RANGE a; `` as written.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;

use crate::{IncludeReader, Options, Standard, SyntaxError, SyntaxKind};
use SyntaxKind::*;

/// One token: its kind and its length in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: SyntaxKind,
    pub len: TextSize,
}

/// What [`lex`] returns.
pub struct Lexed {
    /// Every token of the text, trivia included.
    pub tokens: Vec<Token>,
    pub errors: Vec<SyntaxError>,
    /// The names after `` `include ``, in order.
    pub includes: Vec<String>,
    /// The included files that were not found, each with the directive of
    /// the text that leads to it.
    pub missing_includes: Vec<(String, TextRange)>,
    /// The macros used that nothing defines, by name, each with the use
    /// in the text: of the macro itself, or of the macro whose expansion
    /// uses it.
    pub undefined_macros: Vec<(String, TextRange)>,
    /// The names the `` `define ``s of the text define, in order.
    pub defined: Vec<String>,
    /// What the macros used stand for, by token index, in order.
    pub(crate) shapes: Vec<(u32, Shape)>,
    /// The text with its macros expanded, when [`lex_expanded`] found
    /// uses to expand.
    pub(crate) expanded: Option<Expansion>,
}

/// A text with its macro uses replaced by what they stand for. Directives
/// and code that is not compiled stay, and each line of the text is still
/// one line: an expansion is on the line of its use.
pub(crate) struct Expansion {
    pub text: String,
    pub tokens: Vec<Token>,
    pub map: Vec<Segment>,
    /// The included files that are in place in the text, in order.
    pub inclusions: Vec<Inclusion>,
}

/// An included file in place in an expanded text: at `start..end` of the
/// text, or of the included file that holds it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Inclusion {
    pub start: u32,
    pub end: u32,
    /// The name after `` `include ``.
    pub name: String,
    /// The lines in the texts of this file and the files in place before
    /// it in the same text.
    pub lines_through: u32,
    /// The files it includes in turn.
    pub inner: Vec<Inclusion>,
}

impl Expansion {
    fn push(&mut self, kind: SyntaxKind, text: &str) {
        self.text.push_str(text);
        self.tokens.push(Token {
            kind,
            len: TextSize::from(text.len() as u32),
        });
    }

    /// A blank, unless the text ends with white space.
    fn blank(&mut self) {
        if self.tokens.last().is_some_and(|t| t.kind != WHITESPACE) {
            self.push(WHITESPACE, " ");
        }
    }

    fn segment(&mut self, original: usize, use_end: usize) {
        self.map.push(Segment {
            expanded: self.text.len() as u32,
            original: original as u32,
            use_end: use_end as u32,
        });
    }
}

/// From `expanded` on, the expanded text is the original text from
/// `original` on, or the expansion of the macro use at
/// `original..use_end`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Segment {
    pub expanded: u32,
    pub original: u32,
    /// The end of the macro use; 0 for text that is not an expansion.
    pub use_end: u32,
}

/// What a macro stands for, when that changes how its use is parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// One keyword or operator: `` `define BLK_BEGIN begin ``.
    Token(SyntaxKind),
    /// Dimensions: `` `define RANGE [7:0] ``.
    Dimension,
    /// A data type: `` `define T logic [3:0] ``.
    Type,
    /// A parameter port list: `` `define PARAMS #(parameter W = 8) ``.
    Params,
}

/// A macro: `` `define NAME(parameters) body ``.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Macro {
    /// The parameters with their defaults; `None` for a macro without
    /// a parameter list.
    params: Option<Vec<(String, Option<String>)>>,
    body: String,
}

/// The words a data type starts with.
const TYPE_WORDS: [&str; 22] = [
    "bit",
    "logic",
    "reg",
    "byte",
    "shortint",
    "int",
    "longint",
    "integer",
    "time",
    "shortreal",
    "real",
    "realtime",
    "string",
    "struct",
    "union",
    "enum",
    "wire",
    "tri",
    "signed",
    "unsigned",
    "var",
    "wand",
];

impl Macro {
    /// What the macro stands for, read off its body.
    fn shape(&self, standard: Standard) -> Option<Shape> {
        let body = self.body.trim();
        let first = body.as_bytes().first().copied()?;
        if is_ident_start(first) {
            let other = |c: char| !c.is_ascii() || !is_ident_continue(c as u8);
            let word = body.split(other).next().unwrap_or_default();
            let keyword = SyntaxKind::keyword(word, standard)?;
            if word.len() == body.len() {
                return (self.params.is_none()).then_some(Shape::Token(keyword));
            }
            // `logic [3:0]`, `struct packed {...}`, `logic signed`; but
            // `logic [3:0] name` is a declaration.
            let last = body.rsplit(other).next().unwrap_or_default();
            let ends = last.is_empty() && body.ends_with([']', '}'])
                || TYPE_WORDS.contains(&last)
                || matches!(last, "packed" | "signed" | "unsigned");
            return (TYPE_WORDS.contains(&word) && ends).then_some(Shape::Type);
        }
        if first == b'[' {
            return body.ends_with(']').then_some(Shape::Dimension);
        }
        if first == b'#' {
            let params = body[1..].trim_start().starts_with('(') && body.ends_with(')');
            return params.then_some(Shape::Params);
        }
        if self.params.is_some() {
            return None;
        }
        PUNCTUATION
            .iter()
            .find(|(text, _)| *text == body)
            .map(|&(_, kind)| Shape::Token(kind))
            // Brackets are matched by the parser as they are written.
            .filter(|shape| {
                !matches!(
                    shape,
                    Shape::Token(LPAREN | RPAREN | LBRACKET | RBRACKET | LBRACE | RBRACE)
                )
            })
    }

    /// The body with `arguments` in place of the parameters, `` `` `` and
    /// `` `" `` resolved, and without comments and line continuations.
    /// `None` when the arguments do not fit the parameters.
    fn substitute(&self, arguments: &[&str]) -> Option<String> {
        let params = self.params.as_deref().unwrap_or(&[]);
        // `` `F() `` gives one empty argument.
        if arguments.len() > params.len().max(1)
            || (params.is_empty() && arguments.iter().any(|a| !a.is_empty()))
        {
            return None;
        }
        let mut values = Vec::with_capacity(params.len());
        for (i, (_, default)) in params.iter().enumerate() {
            values.push(match (arguments.get(i), default) {
                (Some(argument), _) if !argument.is_empty() => *argument,
                (_, Some(default)) => default.as_str(),
                (Some(_), None) => "",
                (None, None) => return None,
            });
        }
        let body = self.body.as_str();
        let bytes = body.as_bytes();
        let mut out = String::with_capacity(body.len());
        let mut pos = 0;
        // Between `` `" `` and `` `" ``.
        let mut quoted = false;
        while pos < bytes.len() {
            let rest = &body[pos..];
            let c = bytes[pos];
            let len = match c {
                b'"' => string_len(rest),
                b'/' if rest.starts_with("//") => {
                    pos += rest.find(['\n', '\r']).unwrap_or(rest.len());
                    continue;
                }
                b'/' if rest.starts_with("/*") => {
                    pos += rest[2..].find("*/").map_or(rest.len(), |end| end + 4);
                    out.push(' ');
                    continue;
                }
                b'`' if rest.starts_with("``") => {
                    pos += 2;
                    continue;
                }
                b'`' if rest.starts_with("`\"") => {
                    out.push('"');
                    quoted = !quoted;
                    pos += 2;
                    continue;
                }
                // An escape in a string.
                b'\\' if quoted => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                b'`' if rest.starts_with("`\\`\"") => {
                    out.push_str("\\\"");
                    pos += 4;
                    continue;
                }
                // A line continuation.
                b'\\' if matches!(bytes.get(pos + 1), Some(b'\n' | b'\r') | None) => {
                    out.push(' ');
                    pos += 1;
                    continue;
                }
                // An escaped identifier, a macro name, a system name.
                b'\\' => rest.find(is_space_char).unwrap_or(rest.len()),
                b'`' | b'$' => 1 + ident_len(&rest[1..]),
                // The base and the digits of a number are not a name.
                b'\'' => {
                    let base = 1 + usize::from(matches!(bytes.get(pos + 1), Some(b's' | b'S')));
                    match bytes.get(pos + base) {
                        Some(b) if b"bodhBODH".contains(b) => {
                            base + 1 + ident_len(&rest[base + 1..])
                        }
                        _ => 1,
                    }
                }
                c if c.is_ascii_digit() => ident_len(rest),
                c if is_ident_start(c) => {
                    let len = ident_len(rest);
                    if let Some(i) = params.iter().position(|(name, _)| *name == rest[..len]) {
                        out.push_str(values[i]);
                        pos += len;
                        continue;
                    }
                    len
                }
                _ => rest.chars().next().map_or(1, char::len_utf8),
            };
            out.push_str(&rest[..len]);
            pos += len;
        }
        Some(out)
    }
}

/// Whether a based number has a base and no digits: the `8'h` of
/// `` 8'h`VALUE ``.
pub(crate) fn lacks_digits(number: &str) -> bool {
    let base = number.rsplit('\'').next().unwrap_or_default();
    base.len() == 1 + usize::from(base.starts_with(['s', 'S']))
}

fn is_space_char(c: char) -> bool {
    c.is_ascii() && is_space(c as u8)
}

/// The length of the identifier characters `text` starts with.
fn ident_len(text: &str) -> usize {
    text.bytes()
        .position(|c| !is_ident_continue(c))
        .unwrap_or(text.len())
}

/// The length of the string literal `text` starts with.
fn string_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut pos = 1;
    while pos < bytes.len() {
        match bytes[pos] {
            b'"' => return pos + 1,
            b'\\' => pos += 2,
            _ => pos += 1,
        }
    }
    text.len()
}

/// At `(`: the arguments of a macro up to the matching `)`, trimmed, and
/// the length of the list. Commas in brackets and strings do not
/// separate.
fn split_arguments(text: &str) -> Option<(Vec<&str>, usize)> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'(') {
        return None;
    }
    let mut arguments = Vec::new();
    let mut depth = 0u32;
    let mut start = 1;
    let mut pos = 0;
    while pos < bytes.len() {
        match bytes[pos] {
            b'"' => {
                pos += string_len(&text[pos..]);
                continue;
            }
            b'/' if text[pos..].starts_with("//") => {
                pos += text[pos..].find('\n').unwrap_or(text.len() - pos);
                continue;
            }
            b'/' if text[pos..].starts_with("/*") => {
                pos += text[pos + 2..]
                    .find("*/")
                    .map_or(text.len() - pos, |end| end + 4);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    arguments.push(text[start..pos].trim());
                    return Some((arguments, pos + 1));
                }
            }
            b',' if depth == 1 => {
                arguments.push(text[start..pos].trim());
                start = pos + 1;
            }
            _ => {}
        }
        pos += 1;
    }
    None
}

/// The macros that are defined before a file: those of the files given to
/// [`predefine`].
#[derive(Debug, Default)]
pub struct Predefined(Macros);

/// Reads the macros that `texts` define, in order, for
/// [`Options::predefined`]: headers that are in effect in every file.
pub fn predefine(texts: &[String], options: &Options) -> Predefined {
    let mut macros = initial_macros(options);
    for text in texts {
        let mut lexer = Lexer::new(text, options, macros, 1);
        lexer.run();
        macros = lexer.macros;
    }
    Predefined(macros)
}

/// The macros a file starts with: the predefined ones and the options'.
fn initial_macros(options: &Options) -> Macros {
    let mut macros = options.predefined.map(|p| p.0.clone()).unwrap_or_default();
    for define in options.defines {
        let (name, value) = define.split_once('=').unwrap_or((define, ""));
        let definition = Macro {
            params: None,
            body: value.to_owned(),
        };
        macros.insert(name.into(), Arc::new(definition));
    }
    macros
}

/// How deep included files are read, to stop on include cycles.
const MAX_INCLUDE_DEPTH: u32 = 16;

/// How many included files are read in all, so that a file included
/// several times on each level of a cycle does not take exponential time.
const MAX_INCLUDE_READS: u32 = 1024;

/// How deep macros used in macros are expanded, to stop on a macro that
/// uses itself.
const MAX_EXPANSION_DEPTH: u32 = 32;

/// How many bytes the macros of a file may expand to in all, so that
/// macros that double each other do not take exponential time. Uses past
/// it are not expanded.
const MAX_EXPANSION_BYTES: usize = 1 << 22;

/// How many bytes one macro use may expand to: one that makes more (macros
/// that repeat each other) is left as written.
const MAX_USE_BYTES: usize = 1 << 16;

/// Splits `text` into tokens. Concatenating the tokens gives back `text`.
pub fn lex(text: &str, options: &Options) -> Lexed {
    Lexer::new(text, options, initial_macros(options), 0).finish()
}

/// Like [`lex`], and expands the macro uses next to the tokens.
pub(crate) fn lex_expanded(text: &str, options: &Options) -> Lexed {
    let mut lexer = Lexer::new(text, options, initial_macros(options), 0);
    lexer.expand = true;
    lexer.finish()
}

/// Like [`lex_expanded`], and each included file that is read is in place
/// in the expanded text.
pub(crate) fn lex_compiled(text: &str, options: &Options) -> Lexed {
    let mut lexer = Lexer::new(text, options, initial_macros(options), 0);
    lexer.expand = true;
    lexer.in_place = true;
    lexer.finish()
}

/// Defined macros. Shared, so that the predefined ones are not copied for
/// each file.
type Macros = FxHashMap<Arc<str>, Arc<Macro>>;

/// A macro use and what it expands to.
struct Use {
    /// The index of the token of the macro's name.
    token: usize,
    /// Where the use ends: after the name or its arguments.
    end: usize,
    text: String,
    tokens: Vec<Token>,
    /// For an `` `include `` with its file in place: the name of the
    /// file and the files it includes in turn.
    file: Option<(String, Vec<Inclusion>)>,
}

/// One open `` `ifdef ``.
struct Conditional {
    /// Whether a branch was compiled already.
    taken: bool,
    /// Where the `` `ifdef `` is, for the "missing `` `endif ``" error.
    start: usize,
}

struct Lexer<'a> {
    text: &'a str,
    pos: usize,
    /// The keyword versions in effect, innermost last, and whether each is
    /// `1364-2001-noconfig`.
    standards: Vec<(Standard, bool)>,
    tokens: Vec<Token>,
    errors: Vec<SyntaxError>,
    macros: Macros,
    conditionals: Vec<Conditional>,
    includes: Vec<String>,
    missing_includes: Vec<(String, TextRange)>,
    undefined_macros: Vec<(String, TextRange)>,
    defined: Vec<String>,
    /// Lexing the expansion of a macro: the macros it uses that nothing
    /// defines.
    undefined_inner: Vec<String>,
    /// Lexing the expansion of a macro: a macro in it was not expanded,
    /// as it would be too deep or too long.
    exhausted: bool,
    shapes: Vec<(u32, Shape)>,
    /// Whether macro uses are expanded.
    expand: bool,
    /// Whether an included file is put in place of its `` `include ``,
    /// as a macro use is expanded.
    in_place: bool,
    uses: Vec<Use>,
    /// Lexing the expansion of a macro: this many macros deep.
    expansion_depth: u32,
    /// How many more bytes macros may expand to.
    expansion_left: usize,
    /// Where the macro use being expanded ends: the macros in its
    /// arguments are expanded with it.
    expanded_to: usize,
    include: Option<IncludeReader<'a>>,
    depth: u32,
    /// How many more included files may be read.
    reads_left: u32,
    /// Where the token being lexed starts.
    token_start: usize,
    /// Lexing an included file, of which only the macros and the names it
    /// includes are kept: tokens and errors are dropped, and the text that
    /// cannot hold a directive is skipped.
    skim: bool,
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_ident_continue(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c')
}

fn is_based_digit(c: u8) -> bool {
    c.is_ascii_hexdigit() || matches!(c, b'_' | b'x' | b'X' | b'z' | b'Z' | b'?')
}

/// The keywords that `` `begin_keywords "1364-2001-noconfig" `` leaves
/// out of 1364-2001.
const CONFIG_KEYWORDS: [SyntaxKind; 10] = [
    CELL_KW,
    CONFIG_KW,
    DESIGN_KW,
    ENDCONFIG_KW,
    INCDIR_KW,
    INCLUDE_KW,
    INSTANCE_KW,
    LIBLIST_KW,
    LIBRARY_KW,
    USE_KW,
];

const TIME_UNITS: [&str; 6] = ["s", "ms", "us", "ns", "ps", "fs"];

/// Operators and delimiters, longest first within each first character.
const PUNCTUATION: &[(&str, SyntaxKind)] = &[
    ("<<<=", ASHL_EQ),
    (">>>=", ASHR_EQ),
    ("===", EQ3),
    ("!==", NEQ2),
    ("==?", EQ2_Q),
    ("!=?", NEQ_Q),
    ("<<<", ASHL),
    (">>>", ASHR),
    ("<<=", SHL_EQ),
    (">>=", SHR_EQ),
    ("<->", EQUIV),
    ("->>", DARROW),
    ("|->", PIPE_ARROW),
    ("|=>", PIPE_DARROW),
    ("&&&", AMP3),
    ("#-#", HASH_MINUS_HASH),
    ("#=#", HASH_EQ_HASH),
    ("##", HASH2),
    ("@@", AT2),
    ("::", COLON2),
    (":=", COLON_EQ),
    (":/", COLON_SLASH),
    ("+:", PLUS_COLON),
    ("-:", MINUS_COLON),
    ("++", PLUS2),
    ("--", MINUS2),
    ("**", STAR2),
    ("+=", PLUS_EQ),
    ("-=", MINUS_EQ),
    ("*=", STAR_EQ),
    ("/=", SLASH_EQ),
    ("%=", PERCENT_EQ),
    ("&=", AMP_EQ),
    ("|=", PIPE_EQ),
    ("^=", CARET_EQ),
    ("<=", LTE),
    (">=", GTE),
    ("==", EQ2),
    ("!=", NEQ),
    ("&&", AMP2),
    ("||", PIPE2),
    ("~&", TILDE_AMP),
    ("~|", TILDE_PIPE),
    ("~^", TILDE_CARET),
    ("^~", TILDE_CARET),
    ("->", ARROW),
    ("<<", SHL),
    (">>", SHR),
    (".*", DOT_STAR),
    ("(", LPAREN),
    (")", RPAREN),
    ("[", LBRACKET),
    ("]", RBRACKET),
    ("{", LBRACE),
    ("}", RBRACE),
    (";", SEMI),
    (",", COMMA),
    (".", DOT),
    (":", COLON),
    ("?", QUESTION),
    ("#", HASH),
    ("@", AT),
    ("=", EQ),
    ("+", PLUS),
    ("-", MINUS),
    ("*", STAR),
    ("/", SLASH),
    ("%", PERCENT),
    ("&", AMP),
    ("|", PIPE),
    ("^", CARET),
    ("~", TILDE),
    ("!", BANG),
    ("<", LT),
    (">", GT),
    ("'", TICK),
    ("$", DOLLAR),
];

impl<'a> Lexer<'a> {
    fn new(text: &'a str, options: &Options<'a>, macros: Macros, depth: u32) -> Self {
        let skim = depth > 0;
        Lexer {
            text,
            pos: 0,
            standards: vec![(options.standard, false)],
            tokens: Vec::with_capacity(if skim { 0 } else { text.len() / 4 }),
            errors: Vec::new(),
            macros,
            conditionals: Vec::new(),
            includes: Vec::new(),
            missing_includes: Vec::new(),
            undefined_macros: Vec::new(),
            defined: Vec::new(),
            undefined_inner: Vec::new(),
            exhausted: false,
            shapes: Vec::new(),
            expand: false,
            in_place: false,
            uses: Vec::new(),
            expansion_depth: 0,
            expansion_left: MAX_EXPANSION_BYTES,
            expanded_to: 0,
            include: options.include,
            depth,
            reads_left: MAX_INCLUDE_READS,
            token_start: 0,
            skim,
        }
    }

    fn finish(mut self) -> Lexed {
        self.run();
        let expanded = (!self.uses.is_empty()).then(|| self.expansion(false));
        Lexed {
            tokens: self.tokens,
            errors: self.errors,
            includes: self.includes,
            missing_includes: self.missing_includes,
            undefined_macros: self.undefined_macros,
            defined: self.defined,
            shapes: self.shapes,
            expanded,
        }
    }

    fn run(&mut self) {
        while self.pos < self.text.len() {
            if self.skim {
                self.skip_to_backtick_or_container();
                if self.pos == self.text.len() {
                    break;
                }
            }
            let start = self.pos;
            self.token_start = start;
            let kind = self.next_token();
            debug_assert!(self.pos > start, "lexer must make progress");
            // Skipping a branch pushes its tokens itself and moves `token_start`.
            self.push(kind, self.token_start);
        }
        for cond in std::mem::take(&mut self.conditionals) {
            self.error_at("`ifdef without `endif", cond.start, cond.start + 1);
        }
    }

    /// When skimming: past the text up to the next `` ` `` or the next
    /// token that may hold one (a string, a comment, an attribute or an
    /// escaped identifier). No other token holds a `` ` ``, nor starts
    /// before one of these characters and ends after it (`:/` ends where
    /// its `/` would), so the directives found are those lexing finds.
    fn skip_to_backtick_or_container(&mut self) {
        let rest = &self.bytes()[self.pos..];
        let next = |i: usize| rest.get(i + 1).copied();
        let skip = (0..rest.len())
            .find(|&i| match rest[i] {
                b'`' | b'"' | b'\\' => true,
                b'/' => matches!(next(i), Some(b'/' | b'*')),
                b'(' => next(i) == Some(b'*'),
                _ => false,
            })
            .unwrap_or(rest.len());
        // ASCII, so on a char boundary.
        self.pos += skip;
    }

    fn push(&mut self, kind: SyntaxKind, start: usize) {
        if self.skim {
            return;
        }
        if self.pos > start {
            self.tokens.push(Token {
                kind,
                len: TextSize::from((self.pos - start) as u32),
            });
        }
    }

    fn standard(&self) -> Standard {
        self.standards.last().expect("never empty").0
    }

    fn bytes(&self) -> &'a [u8] {
        self.text.as_bytes()
    }

    fn peek(&self) -> u8 {
        self.peek_at(0)
    }

    fn peek_at(&self, n: usize) -> u8 {
        self.bytes().get(self.pos + n).copied().unwrap_or(0)
    }

    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn error_at(&mut self, message: &str, start: usize, end: usize) {
        if self.skim {
            return;
        }
        self.errors.push(SyntaxError::new(
            message,
            TextRange::new((start as u32).into(), (end as u32).into()),
        ));
    }

    /// Advances to the next char boundary at or after `pos`.
    fn advance_to(&mut self, pos: usize) {
        let mut pos = pos.min(self.text.len());
        while !self.text.is_char_boundary(pos) {
            pos += 1;
        }
        self.pos = pos;
    }

    fn eat_while(&mut self, f: impl Fn(u8) -> bool) {
        let mut pos = self.pos;
        while pos < self.text.len() && f(self.bytes()[pos]) {
            pos += 1;
        }
        self.advance_to(pos);
    }

    /// Skips spaces and tabs (not newlines).
    fn eat_blanks(&mut self) {
        self.eat_while(|c| c == b' ' || c == b'\t');
    }

    fn next_token(&mut self) -> SyntaxKind {
        let c = self.peek();
        if is_space(c) {
            self.eat_while(is_space);
            return WHITESPACE;
        }
        match c {
            b'/' if self.peek_at(1) == b'/' => {
                self.line_comment();
                LINE_COMMENT
            }
            b'/' if self.peek_at(1) == b'*' => self.block_comment(),
            b'(' if self.peek_at(1) == b'*' && self.at_attribute() => ATTRIBUTE,
            b'`' => self.backtick(),
            b'"' => self.string(),
            b'\\' => {
                self.pos += 1;
                self.eat_while(|c| !is_space(c));
                self.advance_to(self.pos);
                ESC_IDENT
            }
            b'$' if is_ident_continue(self.peek_at(1)) && self.peek_at(1) != b'$' => {
                self.pos += 1;
                self.eat_while(is_ident_continue);
                SYSTEM_IDENT
            }
            c if is_ident_start(c) => {
                let start = self.pos;
                self.eat_while(is_ident_continue);
                let word = &self.text[start..self.pos];
                let &(standard, noconfig) = self.standards.last().expect("never empty");
                match SyntaxKind::keyword(word, standard) {
                    Some(kind) if noconfig && CONFIG_KEYWORDS.contains(&kind) => IDENT,
                    Some(kind) => kind,
                    None => IDENT,
                }
            }
            c if c.is_ascii_digit() => self.number(),
            b'\'' => self.tick(),
            _ => self.punctuation(),
        }
    }

    fn line_comment(&mut self) {
        self.eat_while(|c| c != b'\n' && c != b'\r');
    }

    fn block_comment(&mut self) -> SyntaxKind {
        let start = self.pos;
        match self.text[self.pos + 2..].find("*/") {
            Some(end) => self.pos += 2 + end + 2,
            None => {
                self.pos = self.text.len();
                self.error_at("unterminated block comment", start, start + 2);
            }
        }
        BLOCK_COMMENT
    }

    /// `(* ... *)`, unless it is `(*)` as in `@(*)`. Consumes the attribute.
    fn at_attribute(&mut self) -> bool {
        let rest = &self.rest()[2..];
        if rest.trim_start_matches([' ', '\t']).starts_with(')') {
            return false;
        }
        match rest.find("*)") {
            // An attribute holds no `;`; this keeps a stray `(*` from
            // swallowing code.
            Some(end) if !rest[..end].contains(';') => {
                self.pos += 2 + end + 2;
                true
            }
            _ => false,
        }
    }

    fn string(&mut self) -> SyntaxKind {
        let start = self.pos;
        if self.rest().starts_with("\"\"\"") {
            match self.text[self.pos + 3..].find("\"\"\"") {
                Some(end) => self.pos += 3 + end + 3,
                None => {
                    self.pos = self.text.len();
                    self.error_at("unterminated string", start, start + 3);
                }
            }
            return STRING_LITERAL;
        }
        self.pos += 1;
        loop {
            match self.peek() {
                b'"' => {
                    self.pos += 1;
                    break;
                }
                b'\\' => {
                    // An escaped character, or a line continuation.
                    self.pos += 1;
                    if self.peek() == b'\r' && self.peek_at(1) == b'\n' {
                        self.pos += 1;
                    }
                    if self.pos < self.text.len() {
                        self.advance_to(self.pos + 1);
                    }
                }
                b'\n' | b'\r' | 0 if self.peek() != 0 || self.pos >= self.text.len() => {
                    self.error_at("unterminated string", start, start + 1);
                    break;
                }
                _ => self.advance_to(self.pos + 1),
            }
        }
        STRING_LITERAL
    }

    fn number(&mut self) -> SyntaxKind {
        self.eat_while(|c| c.is_ascii_digit() || c == b'_');
        let mut real = false;
        if self.peek() == b'.' && self.peek_at(1).is_ascii_digit() {
            self.pos += 1;
            self.eat_while(|c| c.is_ascii_digit() || c == b'_');
            real = true;
        }
        if matches!(self.peek(), b'e' | b'E') {
            let sign = usize::from(matches!(self.peek_at(1), b'+' | b'-'));
            if self.peek_at(1 + sign).is_ascii_digit() {
                self.pos += 1 + sign;
                self.eat_while(|c| c.is_ascii_digit() || c == b'_');
                real = true;
            }
        }
        // A time literal: `10ns`, `1.5ps`, `1step`.
        for unit in TIME_UNITS.iter().chain(&["step"]) {
            if self.rest().starts_with(unit) && !is_ident_continue(self.peek_at(unit.len())) {
                self.pos += unit.len();
                return TIME_LITERAL;
            }
        }
        if real {
            return REAL_NUMBER;
        }
        // A size before a base: `8'hFF`, `8 'h FF`.
        let save = self.pos;
        self.eat_blanks();
        if self.peek() == b'\'' && self.based_tail() {
            return BASED_NUMBER;
        }
        self.pos = save;
        INT_NUMBER
    }

    /// At `'`: consumes `'[s]base digits` if that is what follows.
    fn based_tail(&mut self) -> bool {
        let signed = usize::from(matches!(self.peek_at(1), b's' | b'S'));
        if !matches!(
            self.peek_at(1 + signed),
            b'b' | b'B' | b'o' | b'O' | b'd' | b'D' | b'h' | b'H'
        ) {
            return false;
        }
        let save = self.pos;
        self.pos += 2 + signed;
        let base_end = self.pos;
        self.eat_blanks();
        // `` 8'h`VALUE ``: the digits come from a macro.
        if self.peek() == b'`' && is_ident_start(self.peek_at(1)) {
            self.pos = base_end;
            return true;
        }
        if !is_based_digit(self.peek()) {
            self.pos = save;
            return false;
        }
        self.eat_while(is_based_digit);
        true
    }

    fn tick(&mut self) -> SyntaxKind {
        if self.based_tail() {
            return BASED_NUMBER;
        }
        if matches!(self.peek_at(1), b'0' | b'1' | b'x' | b'X' | b'z' | b'Z')
            && !is_ident_continue(self.peek_at(2))
        {
            self.pos += 2;
            return UNBASED_UNSIZED;
        }
        self.pos += 1;
        TICK
    }

    fn punctuation(&mut self) -> SyntaxKind {
        let rest = self.rest();
        for &(text, kind) in PUNCTUATION {
            if rest.starts_with(text) {
                // `:/` followed by `/` or `*` is `:` then a comment.
                if kind == COLON_SLASH && matches!(self.peek_at(2), b'/' | b'*') {
                    continue;
                }
                self.pos += text.len();
                return kind;
            }
        }
        // A byte order mark, as Windows editors and Vivado write one.
        if self.pos == 0 && rest.starts_with('\u{feff}') {
            self.pos += '\u{feff}'.len_utf8();
            return WHITESPACE;
        }
        let start = self.pos;
        self.advance_to(self.pos + 1);
        let end = self.pos;
        self.error_at("unexpected character", start, end);
        ERROR_TOKEN
    }

    // ---- The preprocessor ------------------------------------------------

    /// At `` ` ``: a directive or a macro use.
    fn backtick(&mut self) -> SyntaxKind {
        let start = self.pos;
        if !is_ident_start(self.peek_at(1)) {
            self.pos += 1;
            // `` `" `` and ` `` ` only mean something in macro bodies.
            self.error_at("unexpected `` ` ``", start, self.pos);
            return ERROR_TOKEN;
        }
        self.pos += 1;
        self.eat_while(is_ident_continue);
        let name = &self.text[start + 1..self.pos];
        match name {
            "define" => {
                self.define();
                DIRECTIVE
            }
            "undef" => {
                if let Some(name) = self.directive_word() {
                    self.macros.remove(name);
                }
                DIRECTIVE
            }
            "undefineall" => {
                self.macros.clear();
                DIRECTIVE
            }
            "include" => {
                self.include_directive();
                DIRECTIVE
            }
            "ifdef" | "ifndef" => {
                let defined = self.condition();
                let compiled = defined == (name == "ifdef");
                self.conditionals.push(Conditional {
                    taken: compiled,
                    start,
                });
                if !compiled {
                    self.skip_branch(true);
                }
                DIRECTIVE
            }
            "elsif" => {
                let defined = self.condition();
                match self.conditionals.last_mut() {
                    None => self.error_at("`elsif without `ifdef", start, self.pos),
                    Some(cond) if cond.taken => self.skip_branch(false),
                    Some(cond) => {
                        if defined {
                            cond.taken = true;
                        } else {
                            self.skip_branch(true);
                        }
                    }
                }
                DIRECTIVE
            }
            "else" => {
                match self.conditionals.last_mut() {
                    None => self.error_at("`else without `ifdef", start, self.pos),
                    Some(cond) if cond.taken => self.skip_branch(false),
                    Some(cond) => cond.taken = true,
                }
                DIRECTIVE
            }
            "endif" => {
                if self.conditionals.pop().is_none() {
                    self.error_at("`endif without `ifdef", start, self.pos);
                }
                DIRECTIVE
            }
            "begin_keywords" => {
                let save = self.pos;
                self.eat_blanks();
                if self.peek() == b'"' {
                    let s = self.pos;
                    self.string();
                    let quoted = &self.text[s + 1..self.pos];
                    let version = quoted.strip_suffix('"').unwrap_or(quoted).trim();
                    match version.parse::<Standard>() {
                        Ok(std) => {
                            let noconfig = version.ends_with("-noconfig");
                            self.standards.push((std, noconfig));
                        }
                        Err(_) => {
                            self.error_at("unknown keyword version", s, self.pos);
                            let current = *self.standards.last().expect("never empty");
                            self.standards.push(current);
                        }
                    }
                } else {
                    self.pos = save;
                    self.error_at("expected a version string", start, self.pos);
                }
                DIRECTIVE
            }
            "end_keywords" => {
                if self.standards.len() > 1 {
                    self.standards.pop();
                } else {
                    self.error_at("`end_keywords without `begin_keywords", start, self.pos);
                }
                DIRECTIVE
            }
            "resetall"
            | "celldefine"
            | "endcelldefine"
            | "nounconnected_drive"
            | "delay_mode_distributed"
            | "delay_mode_path"
            | "delay_mode_unit"
            | "delay_mode_zero"
            | "endprotect"
            | "endprotected" => DIRECTIVE,
            "protect" | "protected" => {
                self.skip_protected(&["`endprotected", "`endprotect"]);
                DIRECTIVE
            }
            "pragma" => {
                self.skip_to_end_of_line();
                let line = &self.text[start..self.pos];
                if line.contains("begin_protected") {
                    self.skip_protected(&["end_protected"]);
                }
                DIRECTIVE
            }
            "timescale"
            | "default_nettype"
            | "unconnected_drive"
            | "line"
            | "default_decay_time"
            | "default_trireg_strength" => {
                self.skip_to_end_of_line();
                DIRECTIVE
            }
            "__FILE__" | "__LINE__" => MACRO_REF,
            _ => match self.macros.get(name).cloned() {
                Some(definition) => {
                    if !self.skim {
                        self.macro_use(&definition, start);
                    }
                    if definition.params.is_some() {
                        MACRO_CALL
                    } else {
                        MACRO_REF
                    }
                }
                None => {
                    if self.expansion_depth > 0 {
                        self.undefined_inner.push(name.to_owned());
                    } else if !self.skim {
                        let range = TextRange::new((start as u32).into(), (self.pos as u32).into());
                        self.undefined_macros.push((name.to_owned(), range));
                    }
                    MACRO_CALL
                }
            },
        }
    }

    /// After the name of a defined macro, which starts at `start`: notes
    /// what the macro stands for and what the use expands to.
    fn macro_use(&mut self, definition: &Macro, start: usize) {
        if self.expansion_depth == 0
            && let Some(shape) = definition.shape(self.standard())
        {
            self.shapes.push((self.tokens.len() as u32, shape));
        }
        if !self.expand || start < self.expanded_to {
            return;
        }
        let (arguments, end) = match &definition.params {
            None => (Vec::new(), self.pos),
            Some(_) => {
                let rest = self.rest();
                let blank = rest.len() - rest.trim_start().len();
                match split_arguments(&rest[blank..]) {
                    Some((arguments, len)) => (arguments, self.pos + blank + len),
                    None => return,
                }
            }
        };
        let Some(text) = definition.substitute(&arguments) else {
            return;
        };
        let budget = match self.expansion_depth {
            0 => self.expansion_left.min(MAX_USE_BYTES),
            _ => self.expansion_left,
        };
        if self.expansion_depth >= MAX_EXPANSION_DEPTH || text.len() > budget {
            self.exhausted = true;
            return;
        }
        let options = Options {
            standard: self.standard(),
            defines: &[],
            include: self.include,
            predefined: None,
        };
        let macros = std::mem::take(&mut self.macros);
        let mut inner = Lexer::new(&text, &options, macros, self.depth);
        // In an included file that is put in place, too.
        inner.skim = false;
        inner.standards = vec![*self.standards.last().expect("never empty")];
        inner.expand = true;
        inner.expansion_depth = self.expansion_depth + 1;
        inner.expansion_left = budget - text.len();
        inner.reads_left = self.reads_left;
        inner.run();
        self.expansion_left -= budget - inner.expansion_left;
        self.reads_left = inner.reads_left;
        self.includes.append(&mut inner.includes);
        if self.expansion_depth > 0 {
            self.undefined_inner.append(&mut inner.undefined_inner);
            self.exhausted |= inner.exhausted;
        } else {
            let range = TextRange::new((start as u32).into(), (end as u32).into());
            let undefined = inner.undefined_inner.drain(..);
            self.undefined_macros
                .extend(undefined.map(|name| (name, range)));
        }
        // All of a use is expanded, or none of it.
        let expansion = (!inner.exhausted).then(|| inner.expansion(true));
        self.macros = inner.macros;
        let Some(expansion) = expansion else { return };
        self.expanded_to = end;
        self.uses.push(Use {
            token: self.tokens.len(),
            end,
            text: expansion.text,
            tokens: expansion.tokens,
            file: None,
        });
    }

    /// The text with each macro use replaced by its expansion. `flat` for
    /// the expansion of a macro itself, which goes on one line: without
    /// its comments and directives.
    fn expansion(&self, flat: bool) -> Expansion {
        let mut out = Expansion {
            text: String::with_capacity(self.text.len()),
            tokens: Vec::with_capacity(self.tokens.len()),
            map: Vec::new(),
            inclusions: Vec::new(),
        };
        let mut uses = self.uses.iter().peekable();
        let mut offset = 0;
        let mut index = 0;
        // Whether the next token continues the original text where the
        // last one left it.
        let mut verbatim = false;
        // After an expansion: the blank that keeps it apart from the next
        // token is still to write, unless they make one number.
        let mut after_use = false;
        while index < self.tokens.len() {
            let token = self.tokens[index];
            let end = offset + usize::from(token.len);
            if let Some(u) = uses.next_if(|u| u.token == index) {
                out.segment(offset, u.end);
                // `` 8'h`VALUE ``: the digits of the number before.
                let digits = out.tokens.last().is_some_and(|t| {
                    let start = out.text.len() - usize::from(t.len);
                    t.kind == BASED_NUMBER && lacks_digits(&out.text[start..])
                }) && !u.text.is_empty()
                    && u.text.bytes().all(is_based_digit);
                if digits {
                    let last = out.tokens.last_mut().expect("checked above");
                    last.len += TextSize::from(u.text.len() as u32);
                    out.text.push_str(&u.text);
                } else {
                    out.blank();
                    let start = out.text.len() as u32;
                    out.text.push_str(&u.text);
                    out.tokens.extend_from_slice(&u.tokens);
                    if let Some((name, inner)) = &u.file {
                        let before = out.inclusions.last().map_or(0, |i| i.lines_through);
                        out.inclusions.push(Inclusion {
                            start,
                            end: out.text.len() as u32,
                            name: name.clone(),
                            lines_through: before + u.text.matches('\n').count() as u32,
                            inner: inner.clone(),
                        });
                    }
                }
                // The lines of the use, for the line numbers after it.
                let lines = self.text[offset..u.end].matches('\n').count();
                if lines > 0 && !flat {
                    out.push(WHITESPACE, &"\n".repeat(lines));
                }
                while index < self.tokens.len() && offset < u.end {
                    offset += usize::from(self.tokens[index].len);
                    index += 1;
                }
                while uses.next_if(|u| u.token < index).is_some() {}
                verbatim = false;
                after_use = true;
                continue;
            }
            let text = &self.text[offset..end];
            if after_use {
                after_use = false;
                // `` `W'd1 ``, `` `W 'd1 ``: the size of the number that
                // follows.
                let blank = token.kind == WHITESPACE && !text.contains('\n');
                let base = self.tokens.get(index + usize::from(blank));
                let base_end = match base {
                    Some(base) if blank => end + usize::from(base.len),
                    _ => end,
                };
                let sized = base.is_some_and(|t| t.kind == BASED_NUMBER)
                    && self.text[if blank { end } else { offset }..].starts_with('\'')
                    && out.tokens.last().is_some_and(|t| t.kind == INT_NUMBER);
                if sized {
                    let size = out.tokens.pop().expect("checked above");
                    let number = &self.text[offset..base_end];
                    out.segment(offset, 0);
                    out.text.push_str(number);
                    out.tokens.push(Token {
                        kind: BASED_NUMBER,
                        len: size.len + TextSize::from(number.len() as u32),
                    });
                    verbatim = true;
                    offset = base_end;
                    index += 1 + usize::from(blank);
                    continue;
                }
                out.blank();
            }
            if flat
                && matches!(
                    token.kind,
                    WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DIRECTIVE
                )
            {
                out.blank();
            } else if flat && text.contains('\n') {
                out.push(token.kind, &text.replace(['\n', '\r'], " "));
            } else {
                if !verbatim {
                    out.segment(offset, 0);
                    verbatim = true;
                }
                out.push(token.kind, text);
            }
            offset = end;
            index += 1;
        }
        // A blank that starts or ends the expansion of a macro is not
        // part of it: `` 8'h`VALUE ``.
        if flat && out.tokens.last().is_some_and(|t| t.kind == WHITESPACE) {
            out.tokens.pop();
            out.text.pop();
        }
        out
    }

    /// Up to the end of the line or a comment, whichever comes first.
    fn skip_to_end_of_line(&mut self) {
        let rest = self.rest();
        let mut end = rest.find(['\n', '\r']).unwrap_or(rest.len());
        for comment in ["//", "/*"] {
            if let Some(i) = rest[..end].find(comment) {
                end = end.min(i);
            }
        }
        // Keep trailing blanks out of the directive.
        let end = rest[..end].trim_end_matches([' ', '\t']).len();
        self.pos += end;
    }

    /// The identifier after a directive, consumed with the blanks before it.
    fn directive_word(&mut self) -> Option<&'a str> {
        let save = self.pos;
        self.eat_blanks();
        let start = self.pos;
        if self.peek() == b'\\' {
            self.eat_while(|c| !is_space(c));
        } else {
            self.eat_while(is_ident_continue);
        }
        if self.pos == start {
            self.pos = save;
            self.error_at("expected a macro name", save, save);
            return None;
        }
        Some(&self.text[start..self.pos])
    }

    /// `` `define NAME[(args)] body ``, with `\` line continuations.
    fn define(&mut self) {
        let Some(name) = self.directive_word() else {
            return;
        };
        let has_args = self.peek() == b'(';
        let bytes = self.bytes();
        let mut pos = self.pos;
        while pos < bytes.len() {
            match bytes[pos] {
                b'\\' if bytes.get(pos + 1) == Some(&b'\n') => pos += 2,
                b'\\' if bytes.get(pos + 1) == Some(&b'\r') => {
                    pos += 2;
                    if bytes.get(pos) == Some(&b'\n') {
                        pos += 1;
                    }
                }
                b'\n' | b'\r' => break,
                // A block comment in the body can span lines.
                b'/' if bytes.get(pos + 1) == Some(&b'*') => {
                    pos = match self.text[pos + 2..].find("*/") {
                        Some(end) => pos + 2 + end + 2,
                        None => {
                            self.error_at("unterminated block comment", pos, pos + 2);
                            bytes.len()
                        }
                    };
                }
                // A line comment ends the body, unless it ends with a line
                // continuation as most tools accept. White space after the
                // `\` does not count, whatever it is: the formatter drops it.
                b'/' if bytes.get(pos + 1) == Some(&b'/') => {
                    let end = self.text[pos..]
                        .find(['\n', '\r'])
                        .map_or(bytes.len(), |e| pos + e);
                    let comment = &self.text[pos..end];
                    if comment.trim_end().ends_with('\\') {
                        // At the end of the file, the line break the
                        // formatter ends it with would be continued. Below
                        // catches a `\` right at the end.
                        if end == bytes.len() && !comment.ends_with('\\') {
                            self.error_at("line continuation at the end of the file", pos, end);
                        }
                        pos = end;
                        if bytes.get(pos) == Some(&b'\r') {
                            pos += 1;
                        }
                        if bytes.get(pos) == Some(&b'\n') {
                            pos += 1;
                        }
                    } else {
                        break;
                    }
                }
                _ => pos += 1,
            }
        }
        let body = &self.text[self.pos..pos];
        let mut end = body.trim_end_matches([' ', '\t']).len();
        if body[..end].ends_with('\\') && matches!(bytes.get(pos), None | Some(b'\n' | b'\r')) {
            if end == body.len() && pos == bytes.len() {
                self.error_at("line continuation at the end of the file", pos - 1, pos);
            }
            // The blanks between a `\` and the end of the line are kept in
            // the directive, so that formatting cannot make it a line
            // continuation.
            end = body.len();
        }
        let (params, value) = match split_arguments(&body[..end]) {
            Some((params, len)) if has_args => {
                let param = |p: &&str| match p.split_once('=') {
                    Some((name, default)) => {
                        (name.trim().to_owned(), Some(default.trim().to_owned()))
                    }
                    None => (p.to_string(), None),
                };
                let params = params.iter().filter(|p| !p.is_empty()).map(param);
                (Some(params.collect()), &body[len..end])
            }
            // An unterminated parameter list.
            None if has_args => (Some(Vec::new()), ""),
            _ => (None, &body[..end]),
        };
        let definition = Macro {
            params,
            body: value.to_owned(),
        };
        self.advance_to(self.pos + end);
        if self.depth == 0 && self.expansion_depth == 0 {
            self.defined.push(name.to_owned());
        }
        self.macros.insert(name.into(), Arc::new(definition));
    }

    fn include_directive(&mut self) {
        let save = self.pos;
        self.eat_blanks();
        let name = match self.peek() {
            b'"' => {
                let start = self.pos;
                self.string();
                // An unterminated name has no closing quote.
                let quoted = &self.text[start + 1..self.pos];
                Some(quoted.strip_suffix('"').unwrap_or(quoted).to_owned())
            }
            b'<' => match self.rest().find(['>', '\n']) {
                Some(end) if self.rest().as_bytes()[end] == b'>' => {
                    let start = self.pos;
                    self.pos += end + 1;
                    Some(self.text[start + 1..self.pos - 1].to_owned())
                }
                _ => None,
            },
            // `` `include `FILE ``: the name comes from a macro.
            b'`' if is_ident_start(self.peek_at(1)) => {
                let name_start = self.pos + 1;
                self.pos += 1;
                self.eat_while(is_ident_continue);
                let definition = self.macros.get(&self.text[name_start..self.pos]);
                let mut arguments = Vec::new();
                if self.peek() == b'(' {
                    // Its arguments, on the same line.
                    let rest = self.rest();
                    let line = rest.find('\n').unwrap_or(rest.len());
                    if let Some(close) = rest[..line].rfind(')') {
                        if let Some((list, _)) = split_arguments(&rest[..close + 1]) {
                            arguments = list;
                        }
                        self.pos += close + 1;
                    }
                }
                let value = definition.and_then(|d| d.substitute(&arguments));
                let value = value.as_deref().map_or("", str::trim);
                let quoted = value.len() >= 2
                    && (value.starts_with('"') && value.ends_with('"')
                        || value.starts_with('<') && value.ends_with('>'));
                if !quoted {
                    return;
                }
                Some(value[1..value.len() - 1].to_owned())
            }
            _ => None,
        };
        if name.is_none() {
            self.pos = save;
            self.error_at("expected a file name", save, save);
        }
        let Some(name) = name else { return };
        self.includes.push(name.clone());
        if self.depth >= MAX_INCLUDE_DEPTH || self.reads_left == 0 {
            return;
        }
        let Some(read) = self.include else { return };
        let directive = TextRange::new((self.token_start as u32).into(), (self.pos as u32).into());
        let Some(text) = read(&name) else {
            self.missing_includes.push((name, directive));
            return;
        };
        self.reads_left -= 1;
        let options = Options {
            standard: self.standard(),
            defines: &[],
            include: self.include,
            predefined: None,
        };
        // In place: lexed in full, as the text it is included in. Not in
        // the expansion of a macro, which is one line.
        let mut in_place = self.in_place && self.expansion_depth == 0;
        if in_place && text.len() > self.expansion_left {
            let message = format!("`{name}` is not put in place: the included files are too long");
            self.error_at(&message, self.token_start, self.pos);
            in_place = false;
        }
        let macros = std::mem::take(&mut self.macros);
        let mut inner = Lexer::new(&text, &options, macros, self.depth + 1);
        inner.reads_left = self.reads_left;
        if in_place {
            inner.skim = false;
            inner.expand = true;
            inner.in_place = true;
            inner.expansion_left = self.expansion_left - text.len();
        }
        inner.run();
        if in_place {
            self.expansion_left = inner.expansion_left;
            let expansion = inner.expansion(false);
            self.uses.push(Use {
                token: self.tokens.len(),
                end: self.pos,
                text: expansion.text,
                tokens: expansion.tokens,
                file: Some((name.clone(), expansion.inclusions)),
            });
            // What is wrong in the file is reported where it is included.
            for error in inner.errors.drain(..) {
                let message = format!("{} (in the included file `{name}`)", error.message);
                self.errors.push(SyntaxError::new(message, directive));
            }
            let undefined = inner.undefined_macros.drain(..);
            self.undefined_macros
                .extend(undefined.map(|(name, _)| (name, directive)));
        }
        self.reads_left = inner.reads_left;
        self.macros = inner.macros;
        self.includes.append(&mut inner.includes);
        // A file that an included file does not find is reported where
        // this text includes the latter.
        let missing = inner.missing_includes.into_iter();
        self.missing_includes
            .extend(missing.map(|(name, _)| (name, directive)));
    }

    /// The condition after `` `ifdef ``, `` `ifndef `` or `` `elsif ``:
    /// whether it holds as if it were an `` `ifdef ``.
    fn condition(&mut self) -> bool {
        let save = self.pos;
        self.eat_blanks();
        if self.peek() == b'(' {
            // IEEE 1800-2023: `` `ifdef (A && !B) ``.
            let start = self.pos;
            let mut depth = 0;
            while self.pos < self.text.len() {
                match self.peek() {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            self.pos += 1;
                            break;
                        }
                    }
                    b'\n' => break,
                    _ => {}
                }
                self.advance_to(self.pos + 1);
            }
            let expr = &self.text[start..self.pos];
            return Condition::new(expr, &self.macros).eval();
        }
        self.pos = save;
        match self.directive_word() {
            Some(name) => self.macros.contains_key(name),
            None => false,
        }
    }

    /// Skips a branch that is not compiled, as one `INACTIVE` token, up to
    /// the `` `endif `` that closes it, or the next `` `elsif `` or
    /// `` `else `` if `to_next_branch`. The directive found is lexed next.
    fn skip_branch(&mut self, to_next_branch: bool) {
        // The directive that opened the branch is its own token.
        self.push(DIRECTIVE, self.token_start);
        let start = self.pos;
        let bytes = self.bytes();
        let mut pos = self.pos;
        let mut depth = 0u32;
        while pos < bytes.len() {
            match bytes[pos] {
                b'/' if bytes.get(pos + 1) == Some(&b'/') => {
                    while pos < bytes.len() && bytes[pos] != b'\n' {
                        pos += 1;
                    }
                }
                b'/' if bytes.get(pos + 1) == Some(&b'*') => {
                    pos = match self.text[pos + 2..].find("*/") {
                        Some(end) => pos + 2 + end + 2,
                        None => bytes.len(),
                    };
                }
                // A string ends where it does in code that is compiled
                // (`"""` strings too), so that the lines of a branch lexed
                // alone hold the same tokens. Its errors do not count.
                b'"' => {
                    self.pos = pos;
                    let errors = self.errors.len();
                    self.string();
                    self.errors.truncate(errors);
                    pos = self.pos;
                }
                b'`' => {
                    let word_start = pos + 1;
                    let mut end = word_start;
                    while end < bytes.len() && is_ident_continue(bytes[end]) {
                        end += 1;
                    }
                    match &self.text[word_start..end] {
                        "ifdef" | "ifndef" => depth += 1,
                        "endif" if depth == 0 => break,
                        "endif" => depth -= 1,
                        "elsif" | "else" if depth == 0 && to_next_branch => break,
                        _ => {}
                    }
                    pos = end;
                    continue;
                }
                _ => pos += 1,
            }
        }
        self.advance_to(pos);
        self.push(INACTIVE, start);
        self.token_start = self.pos;
    }

    /// Skips encrypted text after a protection directive, up to the line
    /// holding one of `ends`, as one `INACTIVE` token.
    fn skip_protected(&mut self, ends: &[&str]) {
        self.push(DIRECTIVE, self.token_start);
        let start = self.pos;
        let rest = self.rest();
        let end = ends
            .iter()
            .filter_map(|e| rest.find(e))
            .min()
            .map(|i| rest[..i].rfind('\n').map_or(0, |nl| nl + 1));
        let end = end.unwrap_or_else(|| {
            let directive = self.token_start;
            self.error_at("protected text without its end", directive, start);
            rest.len()
        });
        self.advance_to(self.pos + end);
        self.push(INACTIVE, start);
        self.token_start = self.pos;
    }
}

/// A 1800-2023 `` `ifdef `` condition: macro names with `!`, `&&`, `||`,
/// `->`, `<->` and parentheses.
struct Condition<'t> {
    tokens: Vec<&'t str>,
    pos: usize,
    macros: &'t Macros,
}

impl<'t> Condition<'t> {
    fn new(text: &'t str, macros: &'t Macros) -> Self {
        let mut tokens = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if is_space(c) {
                i += 1;
            } else if is_ident_continue(c) {
                let s = i;
                while i < bytes.len() && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                tokens.push(&text[s..i]);
            } else {
                let len = ["<->", "&&", "||", "->"]
                    .iter()
                    .find(|op| text[i..].starts_with(*op))
                    .map_or(1, |op| op.len());
                let len = (i + len..=text.len())
                    .find(|&e| text.is_char_boundary(e))
                    .unwrap_or(text.len())
                    - i;
                tokens.push(&text[i..i + len]);
                i += len;
            }
        }
        Condition {
            tokens,
            pos: 0,
            macros,
        }
    }

    fn eval(&mut self) -> bool {
        self.implication()
    }

    fn peek(&self) -> &'t str {
        self.tokens.get(self.pos).copied().unwrap_or("")
    }

    fn implication(&mut self) -> bool {
        let lhs = self.or();
        match self.peek() {
            "->" => {
                self.pos += 1;
                let rhs = self.implication();
                !lhs || rhs
            }
            "<->" => {
                self.pos += 1;
                let rhs = self.implication();
                lhs == rhs
            }
            _ => lhs,
        }
    }

    fn or(&mut self) -> bool {
        let mut value = self.and();
        while self.peek() == "||" {
            self.pos += 1;
            value |= self.and();
        }
        value
    }

    fn and(&mut self) -> bool {
        let mut value = self.not();
        while self.peek() == "&&" {
            self.pos += 1;
            value &= self.not();
        }
        value
    }

    fn not(&mut self) -> bool {
        match self.peek() {
            "!" => {
                self.pos += 1;
                !self.not()
            }
            "(" => {
                self.pos += 1;
                let value = self.implication();
                if self.peek() == ")" {
                    self.pos += 1;
                }
                value
            }
            "" => false,
            name => {
                self.pos += 1;
                self.macros.contains_key(name)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn kinds(text: &str, std: Standard) -> Vec<(SyntaxKind, &str)> {
        let lexed = lex(
            text,
            &Options {
                standard: std,
                ..Options::default()
            },
        );
        let mut pos = 0;
        let mut out = Vec::new();
        for t in &lexed.tokens {
            let len = usize::from(t.len);
            out.push((t.kind, &text[pos..pos + len]));
            pos += len;
        }
        assert_eq!(pos, text.len());
        out.retain(|(k, _)| *k != WHITESPACE);
        out
    }

    /// Found by fuzzing: an unterminated file name (or keyword version)
    /// ending in a multi-byte character panicked.
    #[test]
    fn unterminated_quoted_names() {
        let lexed = lex("`include \"a®", &Options::default());
        assert_eq!(lexed.includes, ["a®"]);
        let lexed = lex("`begin_keywords \"1364-2005®", &Options::default());
        assert!(!lexed.errors.is_empty());
    }

    /// Found by fuzzing: a macro body ending in `\` at the end of the file,
    /// or before blanks, became a line continuation once formatted.
    #[test]
    fn backslash_at_the_end_of_a_define() {
        let lexed = lex("`define A x \\", &Options::default());
        assert_eq!(lexed.errors.len(), 1, "{:?}", lexed.errors);
        let text = "`define A x \\  \nwire b;\n";
        let toks = kinds(text, Standard::default());
        assert_eq!(toks[0], (DIRECTIVE, "`define A x \\  "), "{toks:?}");
    }

    /// Found by fuzzing: a comment in a macro body ending in `\` and blanks
    /// at the end of the file, or in `\` and a form feed, was continued
    /// once formatted.
    #[test]
    fn backslash_and_blanks_ending_a_comment_in_a_define() {
        for text in ["`define F//\\ ", "`define F // x \\\t"] {
            let lexed = lex(text, &Options::default());
            assert_eq!(lexed.errors.len(), 1, "{text:?}: {:?}", lexed.errors);
        }
        let lexed = lex("`define F//\\", &Options::default());
        assert_eq!(lexed.errors.len(), 1, "{:?}", lexed.errors);
        let toks = kinds("`define A//\\\x0c\nwire b;\n", Standard::default());
        assert_eq!(
            toks[0],
            (DIRECTIVE, "`define A//\\\x0c\nwire b;"),
            "{toks:?}"
        );
    }

    /// Found by fuzzing: protected text with no end ran to the end of the
    /// file with no error, so the file was formatted.
    #[test]
    fn unterminated_protected_text() {
        let lexed = lex("`protected\nabc", &Options::default());
        assert_eq!(lexed.errors.len(), 1, "{:?}", lexed.errors);
        let lexed = lex("`protected\nabc\n`endprotected\n", &Options::default());
        assert!(lexed.errors.is_empty());
    }

    /// Found by fuzzing: a block comment left open in a macro body ran to
    /// the end of the file with no error, so the file was formatted.
    #[test]
    fn unterminated_comment_in_a_define() {
        let lexed = lex("`define A /* x", &Options::default());
        assert_eq!(lexed.errors.len(), 1);
        assert_eq!(lexed.errors[0].message, "unterminated block comment");
    }

    /// Found by fuzzing: a file that includes itself twice took
    /// exponential time.
    #[test]
    fn include_cycles_read_a_bounded_number_of_files() {
        let text = "`include \"a.vh\"\n`include \"a.vh\"\n";
        let reads = std::cell::Cell::new(0u32);
        let read = |_: &str| {
            reads.set(reads.get() + 1);
            Some(text.to_owned())
        };
        let lexed = lex(
            text,
            &Options {
                include: Some(&read),
                ..Options::default()
            },
        );
        assert_eq!(reads.get(), MAX_INCLUDE_READS);
        assert!(lexed.includes.len() <= 2 * MAX_INCLUDE_READS as usize + 2);
    }

    /// Found by fuzzing: a 2 KB file that includes itself took 1024 times
    /// as long as lexing it (about 0.2 s, in each standard). Included files
    /// are now skimmed for their directives.
    #[test]
    fn included_files_are_skimmed() {
        let body = "module m; wire [7:0] x = 8'hff; /* c */ assign y = \"s\" + (a) ÿ;\n";
        let text = format!("`include \"a.vh\"\n{}`include \"a.vh\"\n", body.repeat(30));
        let reads = std::cell::Cell::new(0u32);
        let read = |_: &str| {
            reads.set(reads.get() + 1);
            Some(text.clone())
        };
        let options = Options {
            include: Some(&read),
            ..Options::default()
        };
        let lexed = lex(&text, &options);
        assert_eq!(reads.get(), MAX_INCLUDE_READS);
        let alone = lex(&text, &Options::default());
        assert_eq!(lexed.tokens, alone.tokens);
        assert_eq!(lexed.errors, alone.errors);
    }

    /// The macros and included names a file leaves, lexed as the main
    /// file or skimmed as an included one.
    fn effects(text: &str, skim: bool) -> (Vec<(String, bool)>, Vec<String>) {
        let has_args = |(name, m): (Arc<str>, Arc<Macro>)| (name.to_string(), m.params.is_some());
        let read = |name: &str| Some(format!("`define FROM_{name}\n"));
        let options = Options {
            include: Some(&read),
            ..Options::default()
        };
        let mut lexer = Lexer::new(text, &options, Macros::default(), u32::from(skim));
        lexer.run();
        let mut macros: Vec<_> = lexer.macros.into_iter().map(has_args).collect();
        macros.sort();
        (macros, lexer.includes)
    }

    /// Included files are skimmed: the directives found must be those
    /// lexing them finds.
    #[test]
    fn skimming_finds_the_same_directives() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
        let mut texts: Vec<String> = [
            "a \\x`define B\n`define A(x) x`include \"i\"",
            "\"`define S\" /* `define C */ // `define L\n(* a = \"`x\" *) `define D",
            "@(*) `define E (*) `define F *) x :/`define G\n:// `define H\n",
            "`ifdef A `define X `else `define Y `endif `include <j> `undef Y\n",
            "\"\"\"`define T\"\"\" 8'h`define N\n$x`define M `include `F(1)\n",
            "\"unterminated `define U\n/* `define V",
        ]
        .map(str::to_owned)
        .to_vec();
        for path in walk(&dir) {
            texts.push(String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned());
        }
        for text in &texts {
            assert_eq!(effects(text, true), effects(text, false), "{text}");
        }
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            match entry.file_type().unwrap().is_dir() {
                true => out.extend(walk(&path)),
                false => out.push(path),
            }
        }
        out
    }

    #[test]
    fn numbers() {
        let toks = kinds(
            "8'hFF 'b10 4 'sd 3 12 1.5 1e3 10ns 1step '0 'x 8'(a) '{",
            Standard::Sv2017,
        );
        let ks: Vec<_> = toks.iter().map(|t| t.0).collect();
        assert_eq!(
            ks,
            [
                BASED_NUMBER,
                BASED_NUMBER,
                BASED_NUMBER,
                INT_NUMBER,
                REAL_NUMBER,
                REAL_NUMBER,
                TIME_LITERAL,
                TIME_LITERAL,
                UNBASED_UNSIZED,
                UNBASED_UNSIZED,
                INT_NUMBER,
                TICK,
                LPAREN,
                IDENT,
                RPAREN,
                TICK,
                LBRACE
            ]
        );
    }

    #[test]
    fn attributes_but_not_star_events() {
        let toks = kinds("(* full_case *) @(*) @( * )", Standard::Sv2017);
        assert_eq!(toks[0].0, ATTRIBUTE);
        assert_eq!(toks[2].0, LPAREN);
        assert_eq!(toks[3].0, STAR);
    }

    #[test]
    fn inactive_branches() {
        let text =
            "`define A\n`ifdef A\na\n`else\nb\n`endif\n`ifndef A x `elsif B y `else z `endif";
        let toks = kinds(text, Standard::Sv2017);
        let significant: Vec<_> = toks
            .iter()
            .filter(|t| !t.0.is_trivia())
            .map(|t| t.1)
            .collect();
        assert_eq!(significant, ["a", "z"]);
        assert!(toks.iter().any(|t| t.0 == INACTIVE && t.1.contains('b')));
    }

    #[test]
    fn macros_with_and_without_arguments() {
        let text = "`define W 8\n`define F(x) x\n`W `F `U";
        let toks = kinds(text, Standard::Sv2017);
        let ks: Vec<_> = toks
            .iter()
            .filter(|t| !t.0.is_trivia())
            .map(|t| t.0)
            .collect();
        assert_eq!(ks, [MACRO_REF, MACRO_CALL, MACRO_CALL]);
    }

    #[test]
    fn keywords_follow_begin_keywords() {
        let text = "logic `begin_keywords \"1364-2005\" logic `end_keywords logic";
        let toks = kinds(text, Standard::Sv2017);
        let ks: Vec<_> = toks
            .iter()
            .filter(|t| !t.0.is_trivia())
            .map(|t| t.0)
            .collect();
        assert_eq!(ks, [LOGIC_KW, IDENT, LOGIC_KW]);
    }

    #[test]
    fn condition_expressions() {
        let mut macros = Macros::default();
        let definition = Macro {
            params: None,
            body: String::new(),
        };
        macros.insert("A".into(), Arc::new(definition));
        assert!(Condition::new("(A && !B)", &macros).eval());
        assert!(!Condition::new("(B || !A)", &macros).eval());
        assert!(Condition::new("(B -> A)", &macros).eval());
    }

    #[test]
    fn define_with_continuation() {
        let text = "`define M(a) \\\n  a + 1\nx";
        let toks = kinds(text, Standard::Sv2017);
        assert_eq!(toks[0].0, DIRECTIVE);
        assert_eq!(toks[0].1, "`define M(a) \\\n  a + 1");
        assert_eq!(toks[1].1, "x");
    }
}
