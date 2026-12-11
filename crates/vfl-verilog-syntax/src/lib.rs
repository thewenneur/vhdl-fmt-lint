//! Lossless, error-tolerant Verilog and SystemVerilog lexer and parser.
//!
//! [`parse`] turns source text into a concrete syntax tree (a rowan green
//! tree) that holds every byte of the input, so printing the tree gives back
//! the input exactly. Parsing never fails: malformed input yields `ERROR`
//! nodes and [`SyntaxError`]s, and the rest of the file is still parsed.
//!
//! The preprocessor is not run as a separate pass. Compiler directives stay
//! in the tree as trivia tokens, and code in a conditional branch that is
//! not compiled (`` `ifdef `` of an undefined macro) becomes one `INACTIVE`
//! trivia token. Macro uses stay in the tree as they are written: a macro
//! is parsed as an expression where an expression goes, as an item or a
//! statement where those go, and as what its definition stands for when
//! that is a type, a dimension, a keyword or an operator.
//!
//! [`parse_expanded`] also parses the text with its macros expanded, for
//! what the code means: see [`Expanded`].
//!
//! The grammar covers Verilog (IEEE 1364) and the synthesizable part of
//! SystemVerilog (IEEE 1800): modules, interfaces, packages, programs,
//! types, functions, tasks, generate constructs, statements and
//! expressions. Classes, covergroups, properties, sequences, clocking
//! blocks, constraints and the like are kept as opaque runs of tokens, so
//! that testbench files still parse.
//!
//! ```
//! use vfl_verilog_syntax::{Standard, SyntaxKind, parse};
//!
//! let text = "module m(input logic a, output logic b); assign b = ~a; endmodule\n";
//! let parse = parse(text, Standard::Sv2017);
//! assert!(parse.errors().is_empty());
//! assert_eq!(parse.syntax().to_string(), text);
//! assert!(parse.syntax().descendants().any(|n| n.kind() == SyntaxKind::MODULE_DECL));
//! ```

mod grammar;
mod lexer;
mod parser;
pub mod summary;
mod syntax_kind;

use std::fmt;
use std::str::FromStr;

pub use lexer::{Predefined, Token, lex, predefine};
pub use parser::TokenSet;
pub use rowan::{GreenNode, TextRange, TextSize};
pub use syntax_kind::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, Verilog};
pub use vfl_syntax::{LineCol, LineIndex, SyntaxError};

/// A Verilog or SystemVerilog revision. It decides which words are
/// reserved; a `` `begin_keywords `` directive changes it for part of a
/// file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Standard {
    /// IEEE 1364-1995.
    Verilog1995,
    /// IEEE 1364-2001.
    Verilog2001,
    /// IEEE 1364-2005.
    Verilog2005,
    /// IEEE 1800-2005.
    Sv2005,
    /// IEEE 1800-2009.
    Sv2009,
    /// IEEE 1800-2012.
    Sv2012,
    /// IEEE 1800-2017.
    #[default]
    Sv2017,
    /// IEEE 1800-2023.
    Sv2023,
}

impl Standard {
    pub const ALL: [Standard; 8] = [
        Standard::Verilog1995,
        Standard::Verilog2001,
        Standard::Verilog2005,
        Standard::Sv2005,
        Standard::Sv2009,
        Standard::Sv2012,
        Standard::Sv2017,
        Standard::Sv2023,
    ];

    /// The name used in configuration files and by `` `begin_keywords ``.
    pub fn as_str(self) -> &'static str {
        match self {
            Standard::Verilog1995 => "1364-1995",
            Standard::Verilog2001 => "1364-2001",
            Standard::Verilog2005 => "1364-2005",
            Standard::Sv2005 => "1800-2005",
            Standard::Sv2009 => "1800-2009",
            Standard::Sv2012 => "1800-2012",
            Standard::Sv2017 => "1800-2017",
            Standard::Sv2023 => "1800-2023",
        }
    }

    /// Whether this is a SystemVerilog revision.
    pub fn is_systemverilog(self) -> bool {
        self >= Standard::Sv2005
    }
}

impl fmt::Display for Standard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownStandard(pub String);

impl fmt::Display for UnknownStandard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown Verilog standard `{}` (expected 1364-1995, 1364-2001, 1364-2005, \
             1800-2005, 1800-2009, 1800-2012, 1800-2017 or 1800-2023)",
            self.0
        )
    }
}

impl std::error::Error for UnknownStandard {}

impl FromStr for Standard {
    type Err = UnknownStandard;

    /// Accepts the `` `begin_keywords `` names (`1364-2005`, `1800-2017`),
    /// and `1995`, `2001`, `2005` for Verilog and `sv2005` ... `sv2023` for
    /// SystemVerilog.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "1364-1995" | "1995" => Standard::Verilog1995,
            "1364-2001" | "1364-2001-noconfig" | "2001" => Standard::Verilog2001,
            "1364-2005" | "2005" => Standard::Verilog2005,
            "1800-2005" | "sv2005" => Standard::Sv2005,
            "1800-2009" | "sv2009" => Standard::Sv2009,
            "1800-2012" | "sv2012" => Standard::Sv2012,
            "1800-2017" | "sv2017" => Standard::Sv2017,
            "1800-2023" | "sv2023" => Standard::Sv2023,
            _ => return Err(UnknownStandard(s.to_owned())),
        })
    }
}

/// Reads an included file, given the name written after `` `include ``.
pub type IncludeReader<'a> = &'a dyn Fn(&str) -> Option<String>;

/// How to parse a file, beyond its text.
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    pub standard: Standard,
    /// Macros defined before the file (`+define+` on a command line).
    pub defines: &'a [String],
    /// Reads an included file, given the name written after `` `include ``.
    /// Only the macros it defines are used, for `` `ifdef `` and to tell
    /// macros that take arguments from those that don't. Without it,
    /// included files are not read.
    pub include: Option<IncludeReader<'a>>,
    /// The macros of the headers that are in effect in every file.
    pub predefined: Option<&'a Predefined>,
}

/// The result of parsing a file: a syntax tree and the errors found.
#[derive(Debug, Clone, PartialEq)]
pub struct Parse {
    green: GreenNode,
    errors: Vec<SyntaxError>,
    includes: Vec<String>,
    missing_includes: Vec<(String, TextRange)>,
    undefined_macros: Vec<(String, TextRange)>,
    defined: Vec<String>,
    expanded: Option<std::sync::Arc<Expanded>>,
}

/// A file with its macro uses replaced by what they stand for: the code
/// the compiler sees. Its tree is not the file's text; [`Expanded::range`]
/// gives where in the file a range of it comes from. Each line of the
/// file is one line of it, so line numbers are the same in both, unless
/// included files are in place in it ([`parse_compiled`]): [`Expanded::included`]
/// then gives the file and the line of what comes from one.
#[derive(Debug, PartialEq)]
pub struct Expanded {
    green: GreenNode,
    text: String,
    map: Vec<lexer::Segment>,
    inclusions: Vec<lexer::Inclusion>,
    /// Where the lines of the text end, when included files are in place.
    newlines: Vec<u32>,
}

impl Expanded {
    /// The root `SOURCE_FILE` node of the expanded text.
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }

    /// The expanded text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The segment that holds `offset`.
    fn segment(&self, offset: u32) -> lexer::Segment {
        let after = self.map.partition_point(|s| s.expanded <= offset);
        self.map[after.saturating_sub(1)]
    }

    /// Where `range` of the expanded text is in the file. What a macro
    /// expands to is at the use of the macro, as a whole.
    pub fn range(&self, range: TextRange) -> TextRange {
        let (start, end) = (u32::from(range.start()), u32::from(range.end()));
        let first = self.segment(start);
        let start = match first.use_end {
            0 => first.original + (start - first.expanded),
            _ => first.original,
        };
        if range.is_empty() {
            // A place in an expansion is after the use, unless it is
            // where the expansion starts.
            let after = first.use_end != 0 && u32::from(range.start()) > first.expanded;
            let at = if after { first.use_end } else { start };
            return TextRange::empty(at.into());
        }
        let last = self.segment(end - 1);
        let end = match last.use_end {
            0 => last.original + (end - last.expanded),
            use_end => use_end,
        };
        TextRange::new(start.into(), end.max(start).into())
    }

    /// The included file that `offset` of the expanded text comes from,
    /// when included files are in place ([`parse_compiled`]): its name as
    /// written after the innermost `` `include `` that leads to it, and
    /// the line of the file, from 0. `None` for the text of the file
    /// that was parsed.
    pub fn included(&self, offset: TextSize) -> Option<(&str, u32)> {
        let offset = u32::from(offset);
        // Lines from a place to another, in O(log n): this is asked for
        // each error, of a text that can be megabytes long.
        let at = |place: u32| self.newlines.partition_point(|&n| n < place) as u32;
        let (mut list, mut base, mut found) = (&self.inclusions, 0, None);
        loop {
            let next = list.partition_point(|i| base + i.end <= offset);
            let Some(file) = list.get(next).filter(|i| base + i.start <= offset) else {
                break;
            };
            let start = base + file.start;
            // The lines before, without those of the files in place there.
            let before = file.inner.partition_point(|i| start + i.end <= offset);
            let theirs = before
                .checked_sub(1)
                .map_or(0, |k| file.inner[k].lines_through);
            found = Some((file.name.as_str(), at(offset) - at(start) - theirs));
            (list, base) = (&file.inner, start);
        }
        found
    }

    /// Whether `range` of the expanded text is the file's text as
    /// written: no part of it comes from a macro.
    pub fn written(&self, range: TextRange) -> bool {
        self.macro_use(range).is_none()
    }

    /// The first macro use of the file that `range` of the expanded text
    /// holds a part of the expansion of.
    pub fn macro_use(&self, range: TextRange) -> Option<TextRange> {
        let (start, end) = (u32::from(range.start()), u32::from(range.end()));
        let first = self.map.partition_point(|s| s.expanded <= start);
        let last = self
            .map
            .partition_point(|s| s.expanded < end.max(start + 1));
        self.map[first.saturating_sub(1)..last]
            .iter()
            .find(|s| s.use_end != 0)
            .map(|s| TextRange::new(s.original.into(), s.use_end.into()))
    }
}

impl Parse {
    /// The root `SOURCE_FILE` node.
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }

    pub fn green(&self) -> &GreenNode {
        &self.green
    }

    /// Lexer and parser errors, sorted by position. With
    /// [`parse_expanded`], the parser errors are those of the code with
    /// its macros expanded.
    pub fn errors(&self) -> &[SyntaxError] {
        &self.errors
    }

    /// The code with its macros expanded, when [`parse_expanded`] found
    /// macro uses to expand.
    pub fn expanded(&self) -> Option<&Expanded> {
        self.expanded.as_deref()
    }

    /// The tree to read the meaning of the code from: with macros
    /// expanded when there is one, as written otherwise.
    pub fn expanded_syntax(&self) -> SyntaxNode {
        self.expanded()
            .map_or_else(|| self.syntax(), Expanded::syntax)
    }

    /// The included files that were not found, each with the range of the
    /// `` `include `` of the file that leads to it. Empty when included
    /// files are not read.
    pub fn missing_includes(&self) -> &[(String, TextRange)] {
        &self.missing_includes
    }

    /// The macros used that no `` `define `` before the use defines, in
    /// the file or in the files it includes: the name of each, and its
    /// use in the file or that of the macro whose expansion uses it.
    pub fn undefined_macros(&self) -> &[(String, TextRange)] {
        &self.undefined_macros
    }

    /// The names the `` `define ``s of the file define, in order.
    pub fn defined_macros(&self) -> &[String] {
        &self.defined
    }

    /// The names written after `` `include `` in the file, and in the files
    /// it includes when they were read, in order.
    pub fn includes(&self) -> &[String] {
        &self.includes
    }

    /// An indented dump of the tree, for tests and debugging.
    pub fn debug_tree(&self) -> String {
        debug_tree(&self.syntax())
    }
}

/// Whether a syntax error is an end label that names another construct
/// (`begin : a ... end : b`): the one error that leaves the tree whole,
/// so that the rules that need the meaning of the code still run.
pub fn is_label_mismatch(error: &SyntaxError) -> bool {
    error.message.starts_with(grammar::LABEL_MISMATCH)
}

/// Parses a whole file with no predefined macros, without reading included
/// files.
pub fn parse(text: &str, standard: Standard) -> Parse {
    parse_with(
        text,
        &Options {
            standard,
            ..Options::default()
        },
    )
}

/// Parses a whole file.
pub fn parse_with(text: &str, options: &Options) -> Parse {
    parse_lexed(text, options, lex(text, options), false)
}

/// Parses a whole file, and the file with its macros expanded when it
/// uses macros: see [`Parse::expanded`]. The tree of [`Parse::syntax`] is
/// the one [`parse_with`] gives, unless the file is a piece of code that
/// another file includes where it goes (the statements of a block, the
/// items of a `case`, the names of an `enum`, the ports of a module, the
/// items of a class): one that has no error as such a piece is parsed as
/// that piece, under the `SOURCE_FILE` node.
pub fn parse_expanded(text: &str, options: &Options) -> Parse {
    parse_lexed(text, options, lexer::lex_expanded(text, options), true)
}

/// Parses a whole file as a compiler reads it: like [`parse_expanded`],
/// and each included file that `options.include` reads is in place of its
/// `` `include `` in the expanded code, with its own macros expanded and
/// the files it includes in place too. [`Expanded::included`] tells which
/// file and line a place of the expanded code comes from, and
/// [`Expanded::range`] gives the `` `include `` of the file for it. An
/// error in an included file is reported at that `` `include ``, with
/// the name of the file and the line in its message.
pub fn parse_compiled(text: &str, options: &Options) -> Parse {
    parse_lexed(text, options, lexer::lex_compiled(text, options), true)
}

/// Whether `text`, which does not parse as a file, is as written a piece
/// of code that another file includes where it goes: see
/// [`parse_expanded`].
pub fn is_piece(text: &str, options: &Options) -> bool {
    let lexed = lex(text, options);
    let parse = || parse_tokens(text, &lexed.tokens, &lexed.shapes, options.standard, true);
    lexed.errors.is_empty() && parse().1.is_empty()
}

fn parse_lexed(text: &str, options: &Options, lexed: lexer::Lexed, pieces: bool) -> Parse {
    let standard = options.standard;
    let (green, mut parse_errors) =
        parse_tokens(text, &lexed.tokens, &lexed.shapes, standard, pieces);
    let expanded = lexed.expanded.map(|expansion| {
        let (green, errors) =
            parse_tokens(&expansion.text, &expansion.tokens, &[], standard, pieces);
        let newlines = match expansion.inclusions.is_empty() {
            true => Vec::new(),
            false => (expansion.text.match_indices('\n'))
                .map(|(i, _)| i as u32)
                .collect(),
        };
        let expanded = Expanded {
            green,
            text: expansion.text,
            map: expansion.map,
            newlines,
            inclusions: expansion.inclusions,
        };
        // The errors of the code that is compiled, where the file has it.
        parse_errors = errors;
        for error in &mut parse_errors {
            if let Some((file, line)) = expanded.included(error.range.start()) {
                let (message, line) = (&error.message, line + 1);
                error.message = format!("{message} (in the included file `{file}`, line {line})");
            } else if let Some(macro_use) = expanded.macro_use(error.range) {
                let name = text[macro_use]
                    .split(|c: char| {
                        !(c == '`' || c == '$' || c == '_' || c.is_ascii_alphanumeric())
                    })
                    .next()
                    .unwrap_or_default();
                error.message = format!("{} (in the expansion of `` {name} ``)", error.message);
            }
            error.range = expanded.range(error.range);
        }
        parse_errors.dedup();
        std::sync::Arc::new(expanded)
    });
    let mut errors = lexed.errors;
    errors.extend(parse_errors);
    errors.sort_by_key(|e| (e.range.start(), e.range.end()));
    Parse {
        green,
        errors,
        includes: lexed.includes,
        missing_includes: lexed.missing_includes,
        undefined_macros: lexed.undefined_macros,
        defined: lexed.defined,
        expanded,
    }
}

/// Parses the tokens of a whole text. With `pieces`, one that is not a
/// file of design units and has no error as a piece of one (the
/// statements of a block, the items of a `case`, the names of an `enum`,
/// the ports of a module, the items of a class, in a file that another
/// includes there) is parsed as that piece.
fn parse_tokens(
    text: &str,
    tokens: &[Token],
    shapes: &[(u32, lexer::Shape)],
    standard: Standard,
    pieces: bool,
) -> (GreenNode, Vec<SyntaxError>) {
    use grammar::Entry;
    let parse = |entry| {
        let mut parser = parser::Parser::new(text, tokens, shapes, standard);
        parser.file(entry);
        parser.finish()
    };
    let (green, errors) = parse(Entry::File);
    if errors.is_empty() || !pieces {
        return (green, errors);
    }
    // A file with a design unit is no piece of one: its errors are
    // errors, and it is parsed once, as most files with errors are.
    let unit = |kind| {
        matches!(
            kind,
            SyntaxKind::MODULE_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::PROGRAM_DECL
                | SyntaxKind::PACKAGE_DECL
                | SyntaxKind::CLASS_DECL
                | SyntaxKind::PRIMITIVE_DECL
        )
    };
    let root = SyntaxNode::new_root(green.clone());
    if root.children().any(|n| unit(n.kind())) {
        return (green, errors);
    }
    // "expected item, found `rand`".
    let found = |e: &SyntaxError, word: &str| {
        let message = e.message.strip_suffix('`');
        message.is_some_and(|m| m.strip_suffix(word).is_some_and(|m| m.ends_with("found `")))
    };
    let class_words = grammar::CLASS_ITEM_WORDS;
    if (errors.iter()).any(|e| class_words.iter().any(|word| found(e, word))) {
        return parse(Entry::ClassItems);
    }
    let pieces = [
        Entry::Statements,
        Entry::CaseItems,
        Entry::List,
        Entry::Ports,
    ];
    for entry in pieces {
        let (green, piece_errors) = parse(entry);
        if piece_errors.is_empty() {
            return (green, piece_errors);
        }
    }
    (green, errors)
}

/// An indented dump of a subtree: one line per node or token.
pub fn debug_tree(node: &SyntaxNode) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let mut indent = 0;
    for event in node.preorder_with_tokens() {
        match event {
            rowan::WalkEvent::Enter(element) => {
                let _ = match &element {
                    rowan::NodeOrToken::Node(n) => {
                        writeln!(out, "{:indent$}{:?}@{:?}", "", n.kind(), n.text_range())
                    }
                    rowan::NodeOrToken::Token(t) => writeln!(
                        out,
                        "{:indent$}{:?}@{:?} {:?}",
                        "",
                        t.kind(),
                        t.text_range(),
                        t.text()
                    ),
                };
                indent += 2;
            }
            rowan::WalkEvent::Leave(_) => indent -= 2,
        }
    }
    out
}

/// Whether `path` names a Verilog or SystemVerilog source by its
/// extension (`.v`, `.vh`, `.sv`, `.svh`), and if so which. Projects
/// configure their own extensions; this is the default.
pub fn default_standard_for_extension(extension: &str) -> Option<Standard> {
    match extension.to_ascii_lowercase().as_str() {
        "v" | "vh" | "vlg" | "verilog" => Some(Standard::Verilog2005),
        "sv" | "svh" | "svi" | "svp" => Some(Standard::Sv2017),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_round_trips_through_its_name() {
        for std in Standard::ALL {
            assert_eq!(std.as_str().parse::<Standard>(), Ok(std));
        }
    }

    #[test]
    fn standards_are_ordered_by_age() {
        assert!(Standard::Verilog2005 < Standard::Sv2005);
        assert!(!Standard::Verilog2005.is_systemverilog());
        assert!(Standard::Sv2005.is_systemverilog());
    }
}
