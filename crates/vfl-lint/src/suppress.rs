//! Suppression comments.
//!
//! - `-- vfl-ignore rule-a, rule-b` at the end of a line silences those
//!   rules on that line; on a line of its own, on the next line of code.
//! - `-- vfl-ignore-file rule-a` anywhere silences them in the whole file.
//! - `-- vfl-ignore-start rule-a` silences them from that line to the
//!   `-- vfl-ignore-end rule-a` (a bare `vfl-ignore-end` ends every region),
//!   or to the end of the file without one.
//!
//! Verilog files write them in `//` and `/* */` comments. With
//! `verilator_pragmas` of `[verilog]`, the lines from a
//! `// verilator lint_off CODE` to its `lint_on` are silenced for the rules
//! that report what the Verilator message does; `lint_save` and
//! `lint_restore` keep and bring back what is switched off.
//!
//! Without rule ids every rule is silenced. A category (`naming`) silences
//! all its rules.

use vfl_syntax::green_walk::for_each_token;
use vfl_syntax::{LineIndex, SyntaxKind, SyntaxNode, TextRange, TextSize};

#[derive(Debug, Default)]
pub struct Suppressions {
    /// (zero-based line, rules; empty for all).
    lines: Vec<(u32, Vec<String>)>,
    file: Vec<Vec<String>>,
    /// (first line, last line, rules) of the Verilator regions.
    regions: Vec<(u32, u32, &'static [&'static str])>,
    /// (first line, last line, rule; empty for all) of the
    /// `vfl-ignore-start` regions.
    blocks: Vec<(u32, u32, String)>,
}

/// What a suppression comment covers.
#[derive(PartialEq)]
enum Reach {
    Line,
    File,
    Start,
    End,
}

impl Suppressions {
    pub fn new(root: &SyntaxNode, text: &str, index: &LineIndex) -> Self {
        let mut comments = Vec::new();
        for_each_token(root, |kind, range, text| {
            if kind == SyntaxKind::LINE_COMMENT {
                comments.extend(suppression(range, text.trim_start_matches('-')));
            }
        });
        Self::from_comments(comments.into_iter(), text, index, "--")
    }

    /// The suppressions of a Verilog file: `// vfl-ignore rule` and
    /// `/* vfl-ignore rule */`; with `pragmas`, Verilator's `lint_off`,
    /// `lint_on`, `lint_save` and `lint_restore` too.
    pub fn verilog(
        root: &vfl_verilog_syntax::SyntaxNode,
        text: &str,
        index: &LineIndex,
        pragmas: bool,
    ) -> Self {
        use vfl_verilog_syntax::SyntaxKind as K;
        let mut comments = Vec::new();
        let mut switches: Vec<(u32, Switch)> = Vec::new();
        for_each_token(root, |kind, range, text| {
            let body = match kind {
                K::LINE_COMMENT => text.trim_start_matches('/'),
                K::BLOCK_COMMENT => text.trim_start_matches("/*").trim_end_matches("*/"),
                _ => return,
            };
            comments.extend(suppression(range, body));
            if !pragmas {
                return;
            }
            let mut words = body.split_whitespace();
            if words.next() != Some("verilator") {
                return;
            }
            let line = index.line(range.start());
            match words.next() {
                Some("lint_off") => {
                    switches.extend(words.map(|code| (line, Switch::Off(code.to_owned()))));
                }
                Some("lint_on") => {
                    switches.extend(words.map(|code| (line, Switch::On(code.to_owned()))));
                }
                Some("lint_save") => switches.push((line, Switch::Save)),
                Some("lint_restore") => switches.push((line, Switch::Restore)),
                _ => {}
            }
        });
        let mut out = Self::from_comments(comments.into_iter(), text, index, "//");
        let mut open: Vec<(u32, String)> = Vec::new();
        let mut saved: Vec<Vec<String>> = Vec::new();
        for (line, switch) in switches {
            match switch {
                Switch::Off(code) => open.push((line, code)),
                Switch::On(code) => {
                    if let Some(at) = open.iter().rposition(|(_, c)| *c == code) {
                        let (first, code) = open.remove(at);
                        out.regions.push((first, line, verilator_rules(&code)));
                    }
                }
                Switch::Save => saved.push(open.iter().map(|(_, c)| c.clone()).collect()),
                // What was off at the `lint_save` is off again from here,
                // and nothing else: a restore without a save changes
                // nothing, as in Verilator.
                Switch::Restore => {
                    let Some(saved) = saved.pop() else {
                        continue;
                    };
                    for (first, code) in open.drain(..) {
                        out.regions.push((first, line, verilator_rules(&code)));
                    }
                    open.extend(saved.into_iter().map(|code| (line, code)));
                }
            }
        }
        // One never switched on again holds to the end of the file.
        for (first, code) in open {
            out.regions.push((first, u32::MAX, verilator_rules(&code)));
        }
        out
    }

    /// The suppressions of a vendor file: `# vfl-ignore rule` (or `//`), in
    /// the comments at `comments`.
    pub fn hash_comments(comments: &[TextRange], text: &str, index: &LineIndex) -> Self {
        let comments = comments
            .iter()
            .filter_map(|range| suppression(*range, text[*range].trim_start_matches(['#', '/'])));
        Self::from_comments(comments, text, index, "#")
    }

    /// The comments, by range, that start with `vfl-ignore`.
    fn from_comments(
        comments: impl Iterator<Item = (TextRange, String)>,
        text: &str,
        index: &LineIndex,
        comment: &str,
    ) -> Self {
        let mut out = Suppressions::default();
        // (first line, rule; empty for all) of the regions not ended yet.
        let mut open: Vec<(u32, String)> = Vec::new();
        for (range, body) in comments {
            let body = body.trim();
            let Some(rest) = body.strip_prefix("vfl-ignore") else {
                continue;
            };
            let (reach, rest) = [
                ("-file", Reach::File),
                ("-start", Reach::Start),
                ("-end", Reach::End),
            ]
            .into_iter()
            .find_map(|(suffix, reach)| rest.strip_prefix(suffix).map(|r| (reach, r)))
            .unwrap_or((Reach::Line, rest));
            if !(rest.is_empty() || rest.starts_with([' ', '\t', ':'])) {
                continue;
            }
            let rest = rest.trim_start_matches(':');
            // `rule : justification`: rule ids never hold a `:`.
            let rest = rest.split(':').next().unwrap_or_default();
            let rules: Vec<String> = rest
                .split([',', ' ', '\t'])
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .take_while(|r| !r.starts_with(comment))
                .map(str::to_owned)
                .collect();
            match reach {
                Reach::File => {
                    out.file.push(rules);
                    continue;
                }
                Reach::Start => {
                    let line = index.line(range.start());
                    if rules.is_empty() {
                        open.push((line, String::new()));
                    }
                    open.extend(rules.into_iter().map(|rule| (line, rule)));
                    continue;
                }
                Reach::End => {
                    let line = index.line(range.start());
                    let (ended, still): (Vec<_>, Vec<_>) = open
                        .drain(..)
                        .partition(|(_, rule)| rules.is_empty() || rules.contains(rule));
                    open = still;
                    out.blocks
                        .extend(ended.into_iter().map(|(first, rule)| (first, line, rule)));
                    continue;
                }
                Reach::Line => {}
            }
            let start = range.start();
            let line = index.line(start);
            let line_start = line_start(text, start);
            let alone = text[line_start..usize::from(start)].trim().is_empty();
            let target = if alone {
                next_code_line(text, usize::from(range.end()), index, comment)
            } else {
                Some(line)
            };
            if let Some(target) = target {
                out.lines.push((target, rules));
            }
        }
        // One never ended holds to the end of the file.
        out.blocks.extend(
            open.into_iter()
                .map(|(first, rule)| (first, u32::MAX, rule)),
        );
        out
    }

    /// Whether `rule` is silenced on zero-based `line`.
    pub fn suppressed(&self, rule: &str, line: u32) -> bool {
        self.file.iter().any(|rules| matches(rules, rule))
            || self
                .lines
                .iter()
                .any(|(l, rules)| *l == line && matches(rules, rule))
            || self.regions.iter().any(|(first, last, rules)| {
                (*first..=*last).contains(&line) && rules.contains(&rule)
            })
            || self.blocks.iter().any(|(first, last, r)| {
                (*first..=*last).contains(&line)
                    && (r.is_empty() || matches(std::slice::from_ref(r), rule))
            })
    }
}

/// A Verilator comment that switches messages.
enum Switch {
    Off(String),
    On(String),
    Save,
    Restore,
}

/// The rules that report what the Verilator message `code` does; none for
/// a message vfl has no rule for.
fn verilator_rules(code: &str) -> &'static [&'static str] {
    match code {
        "WIDTH" | "WIDTHEXPAND" | "WIDTHTRUNC" | "WIDTHCONCAT" => {
            &["sema/width-mismatch", "sema/comparison-width"]
        }
        "CASEINCOMPLETE" => &["verilog/case-default"],
        "CASEOVERLAP" => &["sema/duplicate-choice"],
        "CASEWITHX" => &["sema/dont-care-compare"],
        "CASEX" => &["verilog/casex"],
        "CMPCONST" | "UNSIGNED" => &["sema/constant-condition"],
        "SELRANGE" => &["sema/index-range"],
        "UNOPT" | "UNOPTFLAT" => &["sema/combinational-loop"],
        "DEFPARAM" => &["verilog/defparam"],
        "STMTDLY" | "ASSIGNDLY" => &["sema/synthesis-delay"],
        "INFINITELOOP" => &["sema/infinite-loop"],
        "GENUNNAMED" => &["style/missing-label"],
        "VARHIDDEN" => &["sema/hidden-declaration"],
        "ASCRANGE" | "LITENDIAN" => &["style/range-direction"],
        "BLKSEQ" => &["verilog/blocking-in-clocked"],
        "COMBDLY" => &["verilog/nonblocking-in-combinational"],
        "BLKANDNBLK" => &["verilog/mixed-assignments"],
        "MULTIDRIVEN" => &["verilog/multiple-drivers"],
        "IMPLICIT" => &["verilog/implicit-net"],
        "UNUSED" => &[
            "sema/unused-signal",
            "sema/unused-variable",
            "sema/unused-port",
            "sema/unread-signal",
            "sema/unused-generic",
            "sema/unused-constant",
        ],
        "UNUSEDSIGNAL" => &[
            "sema/unused-signal",
            "sema/unused-variable",
            "sema/unused-port",
            "sema/unread-signal",
        ],
        "UNUSEDPARAM" => &["sema/unused-generic", "sema/unused-constant"],
        "UNUSEDGENVAR" => &["sema/unused-variable"],
        "UNDRIVEN" => &["sema/undriven-signal"],
        "LATCH" => &["sema/inferred-latch"],
        "PINMISSING" => &["verilog/unconnected-input"],
        "DECLFILENAME" => &["style/file-name"],
        "MODDUP" => &["sema/duplicate-unit"],
        "SYNCASYNCNET" => &["sema/mixed-reset"],
        _ => &[],
    }
}

/// Whether `rule` is one of `rules`, or in one of their categories
/// (`naming`, `style/*`); every rule if `rules` is empty.
pub fn matches(rules: &[String], rule: &str) -> bool {
    rules.is_empty()
        || rules.iter().any(|r| {
            r == rule
                || rule
                    .strip_prefix(r.trim_end_matches("/*"))
                    .is_some_and(|rest| rest.starts_with('/'))
        })
}

fn line_start(text: &str, offset: TextSize) -> usize {
    text[..usize::from(offset)].rfind('\n').map_or(0, |i| i + 1)
}

/// A comment's body, when it is a suppression: only those are copied.
fn suppression(range: TextRange, body: &str) -> Option<(TextRange, String)> {
    let body = body.trim();
    body.starts_with("vfl-ignore")
        .then(|| (range, body.to_owned()))
}

/// The first line after the one holding `from` that is not blank or a comment.
fn next_code_line(text: &str, from: usize, index: &LineIndex, comment: &str) -> Option<u32> {
    let mut offset = text[from..].find('\n').map(|i| from + i + 1)?;
    while offset < text.len() {
        let end = text[offset..]
            .find('\n')
            .map_or(text.len(), |i| offset + i + 1);
        let trimmed = text[offset..end].trim();
        if !trimmed.is_empty() && !trimmed.starts_with(comment) {
            return Some(index.line(TextSize::from(offset as u32)));
        }
        offset = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use vfl_syntax::{Standard, parse};

    fn suppressions(text: &str) -> Suppressions {
        let parse = parse(text, Standard::Vhdl2008);
        Suppressions::new(&parse.syntax(), text, &LineIndex::new(text))
    }

    #[test]
    fn same_line_next_line_and_file() {
        let text = "entity e is end; -- vfl-ignore style/tabs\n\
                    -- vfl-ignore naming\n\
                    \n\
                    architecture a of e is begin end;\n\
                    -- vfl-ignore-file sema/unused-signal\n";
        let s = suppressions(text);
        assert!(s.suppressed("style/tabs", 0));
        assert!(!s.suppressed("style/line-length", 0));
        assert!(s.suppressed("naming/signal", 3));
        assert!(!s.suppressed("naming/signal", 2));
        assert!(s.suppressed("sema/unused-signal", 0));
    }

    #[test]
    fn justification_after_a_colon() {
        let s = suppressions("signal x : bit; -- vfl-ignore style/tabs, naming : kept for style\n");
        assert!(s.suppressed("style/tabs", 0));
        assert!(s.suppressed("naming/signal", 0));
        // The words of the justification are not rules.
        assert_eq!(s.lines[0].1, ["style/tabs", "naming"]);
    }

    fn verilog(text: &str, pragmas: bool) -> Suppressions {
        let parse = vfl_verilog_syntax::parse(text, vfl_verilog_syntax::Standard::Sv2017);
        Suppressions::verilog(&parse.syntax(), text, &LineIndex::new(text), pragmas)
    }

    #[test]
    fn verilog_block_comments() {
        let text = "module m;
                    /* vfl-ignore sema/unused-signal */
                    wire a;
                    wire b; /* vfl-ignore naming */
                    /* vfl-ignore-file style/tabs */
                    endmodule
";
        let s = verilog(text, false);
        assert!(s.suppressed("sema/unused-signal", 2));
        assert!(!s.suppressed("sema/unused-signal", 3));
        assert!(s.suppressed("naming/signal", 3));
        assert!(s.suppressed("style/tabs", 0));
    }

    #[test]
    fn verilator_regions_are_read_when_asked() {
        let text = "module m;
                    // verilator lint_off WIDTH
                    assign a = b;
                    /* verilator lint_on WIDTH */
                    assign c = d;
                    // verilator lint_off UNUSED
                    // verilator lint_off NOSUCHCODE
                    wire e;
                    endmodule
";
        let s = verilog(text, true);
        assert!(s.suppressed("sema/width-mismatch", 2));
        assert!(s.suppressed("sema/comparison-width", 2));
        assert!(!s.suppressed("verilog/implicit-net", 2));
        assert!(!s.suppressed("sema/width-mismatch", 4));
        // Never switched on again: to the end of the file.
        assert!(s.suppressed("sema/unused-signal", 7));
        assert!(!s.suppressed("sema/unused-signal", 4));
        assert!(!s.suppressed("verilog/default-nettype", 7));
        let s = verilog(text, false);
        assert!(!s.suppressed("sema/width-mismatch", 2));
    }

    #[test]
    fn verilator_restore_ends_what_was_switched_off_since_the_save() {
        let text = "module m;
                    // verilator lint_off UNUSED
                    // verilator lint_save
                    // verilator lint_off WIDTH
                    assign a = b;
                    // verilator lint_on UNUSED
                    // verilator lint_restore
                    assign c = d;
                    // verilator lint_restore
                    wire e;
                    endmodule
";
        let s = verilog(text, true);
        assert!(s.suppressed("sema/width-mismatch", 4));
        assert!(!s.suppressed("sema/width-mismatch", 7));
        // Switched on after the save: off again after the restore, and a
        // restore with nothing saved changes nothing.
        assert!(s.suppressed("sema/unused-signal", 4));
        assert!(s.suppressed("sema/unused-signal", 7));
        assert!(s.suppressed("sema/unused-signal", 9));
    }

    #[test]
    fn start_end_regions() {
        let text = "signal a : bit;\n\
                    -- vfl-ignore-start naming, style/tabs : generated block\n\
                    signal b : bit;\n\
                    -- vfl-ignore-end naming\n\
                    signal c : bit;\n\
                    -- vfl-ignore-end\n\
                    signal d : bit;\n\
                    -- vfl-ignore-start\n\
                    signal e : bit;\n";
        let s = suppressions(text);
        assert!(!s.suppressed("naming/signal", 0));
        assert!(s.suppressed("naming/signal", 2));
        assert!(s.suppressed("style/tabs", 2));
        assert!(!s.suppressed("sema/unused-signal", 2));
        // `naming` ended, `style/tabs` until the bare end.
        assert!(!s.suppressed("naming/signal", 4));
        assert!(s.suppressed("style/tabs", 4));
        assert!(!s.suppressed("style/tabs", 6));
        // Never ended, without rules: everything to the end of the file.
        assert!(s.suppressed("anything/at-all", 8));
        assert!(!s.suppressed("anything/at-all", 6));
        // The justification words are not rules, and the start is no line ignore.
        assert!(s.lines.is_empty());
        assert_eq!(s.blocks.len(), 3);
    }

    #[test]
    fn verilog_start_end_regions() {
        let text = "module m;\n// vfl-ignore-start sema/unused-signal\nwire a;\n/* vfl-ignore-end */\nwire b;\nendmodule\n";
        let s = verilog(text, false);
        assert!(s.suppressed("sema/unused-signal", 2));
        assert!(!s.suppressed("sema/unused-signal", 4));
    }

    #[test]
    fn bare_ignore_silences_everything() {
        let s = suppressions("signal x : bit; -- vfl-ignore\n");
        assert!(s.suppressed("anything/at-all", 0));
        let s = suppressions("-- vfl-ignored is not a directive\nx");
        assert!(!s.suppressed("anything/at-all", 1));
    }
}
