//! What the formatter needs to know about a language: how its syntax tree
//! is shaped, where its lines break, how its tokens are spaced and what
//! lines up. The engine (elements, layout, alignment, checks) is shared;
//! [`Vhdl`](vfl_syntax::Vhdl) and [`Verilog`](vfl_verilog_syntax::Verilog)
//! implement this trait. Everything is resolved at compile time.

use std::fmt::Debug;
use std::hash::Hash;

use vfl_config::{Case, FormatConfig, ListLayout, Separator};
use vfl_syntax::SyntaxError;

use crate::align::{Context, Kind};
use crate::elems::Elem;
use crate::layout::{Analysis, Line, Operator};

pub(crate) type Node<L> = rowan::SyntaxNode<L>;
pub(crate) type Token<L> = rowan::SyntaxToken<L>;
pub(crate) type Element<L> = rowan::SyntaxElement<L>;

pub(crate) trait Lang:
    rowan::Language<Kind: Copy + Eq + Hash + Debug> + Sized + 'static
{
    /// What parsing takes besides the text.
    type Std<'a>: Copy;

    const WHITESPACE: Self::Kind;
    const LPAREN: Self::Kind;
    const RPAREN: Self::Kind;
    const SEMI: Self::Kind;

    /// Whether `elem` opens brackets: the lines inside them are indented
    /// from the line that opens them.
    #[inline(always)]
    fn opens_bracket(elem: &Elem<Self>) -> bool {
        elem.is_token(Self::LPAREN)
    }

    /// Whether `elem` closes brackets [`opens_bracket`](Lang::opens_bracket)
    /// opens.
    #[inline(always)]
    fn closes_bracket(elem: &Elem<Self>) -> bool {
        elem.is_token(Self::RPAREN)
    }

    /// Whether a list opened on the line that closes the brackets before
    /// it (`#(...) (`) is indented from the line that opened those.
    const REBASES_BRACKETS: bool = false;

    /// Whether a line wider than `max_width` takes part in alignment.
    const ALIGNS_LONG_LINES: bool = true;

    /// The tree of `text`, and its syntax errors.
    fn parse(text: &str, std: Self::Std<'_>) -> (Node<Self>, Vec<SyntaxError>);

    /// The kind and length of each token of `text`.
    fn lex(text: &str, std: Self::Std<'_>) -> Vec<(Self::Kind, usize)>;

    /// Nodes that start their own line inside a container.
    fn is_item_kind(kind: Self::Kind) -> bool;

    /// Nodes of an item kind that are part of their container's header
    /// rather than items of it.
    fn in_header(_node: &Node<Self>) -> bool {
        false
    }

    /// Nodes whose items are indented one level deeper than the node.
    fn is_container(kind: Self::Kind) -> bool;

    /// Nodes whose items stay at the node's own indentation.
    fn is_flat_container(kind: Self::Kind) -> bool;

    /// Keywords that sit at their container's indentation on their own line.
    fn is_section_keyword(kind: Self::Kind, parent: Self::Kind) -> bool;

    /// Keywords that sit at their construct's indentation when they start a
    /// line, but need not start one.
    fn is_flush_keyword(_kind: Self::Kind, _parent: Self::Kind) -> bool {
        false
    }

    /// Comments, and what is laid out like them.
    fn is_comment(kind: Self::Kind) -> bool;

    /// Tokens after which the line ends.
    fn ends_line(kind: Self::Kind) -> bool;

    /// Tokens that always start a line.
    fn starts_line(_kind: Self::Kind) -> bool {
        false
    }

    /// Tokens whose lines keep the indentation they have in the source.
    fn keeps_column(_kind: Self::Kind) -> bool {
        false
    }

    /// Comment-like tokens kept as written, blanks at their end included:
    /// code that is not compiled, which may be nothing but blanks.
    fn keeps_blanks(_kind: Self::Kind) -> bool {
        false
    }

    /// Nodes kept as written, as one piece.
    fn is_chunk(kind: Self::Kind) -> bool;

    /// The case a token is written in.
    fn case_of(kind: Self::Kind, config: &FormatConfig) -> Case;

    /// Whether a space goes between `prev` and `cur` on the same line.
    fn space_between(prev: &Elem<Self>, cur: &Elem<Self>, config: &FormatConfig) -> bool;

    /// Whether element `i` stays on the line of the element before it,
    /// whatever else says.
    fn stays_on_line(_elems: &[Elem<Self>], _i: usize, _config: &FormatConfig) -> bool {
        false
    }

    /// Whether element `i` starts a line, besides what always does.
    #[inline(always)]
    fn breaks_before(_elems: &[Elem<Self>], _i: usize, _config: &FormatConfig) -> bool {
        false
    }

    /// Whether `elem` is the colon ending the label of a statement.
    fn ends_label(elem: &Elem<Self>) -> bool;

    /// Alternatives of a `case`, whose single simple statement may stay on
    /// the line of the choice.
    fn is_alternative(kind: Self::Kind) -> bool;

    fn is_simple_statement(kind: Self::Kind) -> bool;

    /// Whether statements may hold other statements outside containers
    /// (`if (a) x = 1;`), which [`nests_body`](Lang::nests_body) tells.
    const NESTS_BODIES: bool = false;

    /// Whether `child`, a statement, is the body of `parent`, indented one
    /// level deeper when it starts a line of its own.
    fn nests_body(_parent: Self::Kind, _child: Self::Kind) -> bool {
        false
    }

    /// Values whose continuation lines start under their first value.
    fn is_hanging(_node: &Node<Self>) -> bool {
        false
    }

    /// Lists whose continuation lines start under their first element
    /// when it is on the line of the bracket: `{a,` then `b}`.
    fn is_hanging_list(_kind: Self::Kind) -> bool {
        false
    }

    /// Whether the initial value of a declaration may hang, which moves
    /// once more with the name and the `=` of the declaration.
    const HANGS_INITIAL_VALUES: bool = false;

    /// Whether `token` opens a body that moves in with it when it starts a
    /// line (a VHDL `record`).
    fn opens_body(_token: &Token<Self>, _parent: &Node<Self>) -> bool {
        false
    }

    /// When the bracket `token` opens a list that can be laid out one element
    /// per line: how its elements are laid out.
    fn opens_list(
        token: &Token<Self>,
        parent: &Node<Self>,
        config: &FormatConfig,
    ) -> Option<ListLayout>;

    /// Separators between the elements of a list.
    fn is_separator(kind: Self::Kind) -> bool;

    /// Nodes that may be lists [`opens_list`](Lang::opens_list) accepts.
    fn is_list(kind: Self::Kind) -> bool;

    /// Where the separators of `list` (the parent of the `(` that
    /// [`opens_list`](Lang::opens_list)) go.
    fn separator(list: &Node<Self>, config: &FormatConfig) -> Separator;

    /// Whether the list element starting at `elem` may stay on the line of
    /// the one before it when the list is laid out one element per line.
    fn joins_previous_element(_elem: &Elem<Self>) -> bool {
        false
    }

    /// When `token`, in `parent`, is an operator an expression may be
    /// broken at when its line is too long: how.
    fn breakable_operator(_token: &Token<Self>, _parent: &Node<Self>) -> Option<Operator<Self>> {
        None
    }

    /// Applies the case of [`FormatConfig::declaration_case`] to the
    /// identifiers of `elems` declared in `root`, and to the references to
    /// them.
    fn apply_declaration_case(
        _elems: &mut [Elem<Self>],
        _root: &Node<Self>,
        _config: &FormatConfig,
    ) {
    }

    /// The `[format.blank_lines]` rule for the gap before the line starting
    /// with element `i`, and whether the gap is above the comment lines just
    /// above that line.
    fn blank_line_rule(
        _elems: &[Elem<Self>],
        _an: &Analysis<Self>,
        _i: usize,
        _config: &vfl_config::BlankLinesConfig,
    ) -> Option<(vfl_config::BlankLines, bool)> {
        None
    }

    /// Adds or drops the optional words after `end`.
    fn edit_end_clauses(
        elems: Vec<Elem<Self>>,
        _config: &FormatConfig,
        _std: Self::Std<'_>,
    ) -> Vec<Elem<Self>> {
        elems
    }

    /// Moves the lines of the elements kept as written with their first
    /// line, once the lines are laid out: those on the output lines
    /// `spans` (first and last), or all of them. Returns whether any
    /// changed.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn reindent_kept(
        _elems: &mut [Elem<Self>],
        _an: &Analysis<Self>,
        _lines: &[Line],
        _line_of: &[usize],
        _pads: &[u32],
        _spans: Option<&[(usize, usize)]>,
        _config: &FormatConfig,
        _std: Self::Std<'_>,
    ) -> bool {
        false
    }

    /// Adds the anchors of `node`, which begins `line`, if it is a construct
    /// that has any. Returns whether it was one.
    fn anchors_of(
        node: &Node<Self>,
        elems: &[Elem<Self>],
        an: &Analysis<Self>,
        line: &Line,
        config: &vfl_config::AlignConfig,
        add: &mut impl FnMut(Kind, Context, usize),
    ) -> bool;

    /// Whether anchors in a node of this kind align together with
    /// `scope = "block"`: a process, an architecture, an interface list...
    fn is_align_block(kind: Self::Kind) -> bool;

    /// An anchor in the middle of a line (a VHDL `when`).
    fn inline_anchor(
        _elem: &Elem<Self>,
        _config: &vfl_config::AlignConfig,
    ) -> Option<(Kind, Node<Self>)> {
        None
    }

    /// The text of a line comment after its marker, for `vfl: off`.
    fn comment_body(elem: &Elem<Self>) -> Option<&str>;

    /// The text of a token as formatting must preserve it.
    fn normalize(kind: Self::Kind, text: &str) -> String;

    /// Whether `token` is an `end` whose optional words the formatter may
    /// change.
    fn starts_end_tail(_token: &Token<Self>) -> bool {
        false
    }

    /// The same, from the token kind alone.
    fn lexical_end_tail(_kind: Self::Kind) -> bool {
        false
    }

    /// Whether a token of this kind, the `nth` after such an `end`, is one
    /// of its optional words.
    #[inline(always)]
    fn in_end_tail(kind: Self::Kind, _nth: usize) -> bool {
        kind != Self::SEMI
    }

    /// Whether a part of the file formatted alone can start at `token`,
    /// which starts a line: not when it may go to the line before it.
    #[inline(always)]
    fn cuts_before(_token: &Token<Self>) -> bool {
        true
    }

    /// Whether a part of the file can be formatted alone when it is cut
    /// inside `node`. `starts_line` tells whether a token starts its line.
    fn cuts_inside(node: &Node<Self>, starts_line: &dyn Fn(Option<Token<Self>>) -> bool) -> bool;
}
