//! Checks of statements and their neighbors: a step that breaks a run of
//! similar assignments or associations, branches that repeat a condition
//! or a body, associations that look swapped, testbench processes that
//! restart, and waits with no timeout.

use rustc_hash::FxHashMap;
use vfl_syntax::green_walk::ChildTokens;
use vfl_syntax::{SyntaxKind, SyntaxNode, TextRange, TextSize};

use super::{Hazards, call_args, canonical, fingerprint};
use crate::decl::DeclKind;
use crate::diagnostic::{Edit, Fix, codes};
use crate::rtl::reset::{if_branches, process_body};

/// An element of a run: `q(2) <= d(1)` is `(q, 2, d, 1)`.
struct Step {
    range: TextRange,
    target: String,
    at: i64,
    source: String,
    from: i64,
    /// The range of the source's index, `j` of `s(j)`.
    index: TextRange,
    text: String,
}

/// The name and static index of `x(3)`, and the index's range.
fn indexed(node: &SyntaxNode) -> Option<(String, i64, TextRange)> {
    let node = super::super::unparen(node);
    if node.kind() != SyntaxKind::CALL_EXPR {
        return None;
    }
    let prefix = node.children().next()?;
    if prefix.kind() != SyntaxKind::NAME {
        return None;
    }
    let [index] = call_args(&node).try_into().ok()?;
    let index = super::super::unparen(&index);
    if index.kind() != SyntaxKind::LITERAL {
        return None;
    }
    let token = index.first_token()?;
    if token.kind() != SyntaxKind::DECIMAL_LITERAL {
        return None;
    }
    Some((
        canonical(&prefix),
        token.text().parse().ok()?,
        token.text_range(),
    ))
}

/// A formal with a number: `d2` is `(d, 2)`, `d(2)` too.
fn numbered(node: &SyntaxNode) -> Option<(String, i64)> {
    if let Some((name, at, _)) = indexed(node) {
        return Some((name, at));
    }
    if node.kind() != SyntaxKind::NAME {
        return None;
    }
    let text = canonical(node);
    let digits = text.len() - text.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits == text.len() {
        return None;
    }
    let (name, number) = text.split_at(text.len() - digits);
    Some((name.to_string(), number.parse().ok()?))
}

/// The single value of an assignment: `x` in `q <= x;`.
fn single_value(statement: &SyntaxNode) -> Option<SyntaxNode> {
    match statement.kind() {
        SyntaxKind::VARIABLE_ASSIGN_STMT => statement.children().nth(1),
        SyntaxKind::SIGNAL_ASSIGN_STMT => {
            let waveform = statement
                .children()
                .find(|n| n.kind() == SyntaxKind::WAVEFORM)?;
            let mut elements = waveform.children();
            let element = elements.next()?;
            if elements.next().is_some() || element.has_child(|k| k == SyntaxKind::AFTER_KW) {
                return None;
            }
            element.children().next()
        }
        _ => None,
    }
}

/// Words of an identifier that say nothing about which signal it is.
const NOISE: &[&str] = &[
    "s", "sig", "i", "o", "in", "out", "r", "reg", "d", "q", "w", "wire", "int", "n", "p",
];

fn words(name: &str) -> Vec<String> {
    name.to_ascii_lowercase()
        .split('_')
        .filter(|w| !w.is_empty() && !NOISE.contains(w))
        .map(str::to_string)
        .collect()
}

/// Whether an actual's name says it is for a formal: the formal's words
/// are all in it.
fn fits(actual: &str, formal: &str) -> bool {
    let formal = words(formal);
    let actual = words(actual);
    !formal.is_empty() && formal.iter().all(|w| actual.contains(w))
}

impl Hazards<'_, '_, '_> {
    // ---- sema/broken-sequence --------------------------------------------------

    /// Runs of assignments `t(i) <= s(j)` among the statements of `node`.
    pub(super) fn statement_sequence(&mut self, node: &SyntaxNode) {
        let mut run: Vec<Step> = Vec::new();
        for child in node.children() {
            let step = matches!(
                child.kind(),
                SyntaxKind::SIGNAL_ASSIGN_STMT | SyntaxKind::VARIABLE_ASSIGN_STMT
            )
            .then(|| {
                let (target, at, _) = indexed(&child.children().next()?)?;
                let (source, from, index) = indexed(&single_value(&child)?)?;
                Some(Step {
                    range: child.text_range(),
                    target,
                    at,
                    source,
                    from,
                    index,
                    text: self.text(&child).trim_end_matches(';').trim().to_string(),
                })
            })
            .flatten();
            match step {
                Some(step)
                    if run
                        .last()
                        .is_none_or(|l| l.target == step.target && l.source == step.source) =>
                {
                    run.push(step)
                }
                Some(step) => {
                    self.sequence(std::mem::take(&mut run));
                    run.push(step);
                }
                None => self.sequence(std::mem::take(&mut run)),
            }
        }
        self.sequence(run);
    }

    /// Runs of associations `f2 => x(2)` in an association list.
    pub(super) fn association_sequence(&mut self, list: &SyntaxNode) {
        let mut groups: FxHashMap<(String, String), Vec<Step>> = FxHashMap::default();
        let mut order = Vec::new();
        for element in list
            .children()
            .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
        {
            if !element.has_child(|k| k == SyntaxKind::ARROW) {
                continue;
            }
            let mut parts = element.children();
            let (Some(formal), Some(actual)) = (parts.next(), parts.next()) else {
                continue;
            };
            let (Some((target, at)), Some((source, from, index))) =
                (numbered(&formal), indexed(&actual))
            else {
                continue;
            };
            let key = (target.clone(), source.clone());
            if !groups.contains_key(&key) {
                order.push(key.clone());
            }
            groups.entry(key).or_default().push(Step {
                range: element.text_range(),
                target,
                at,
                source,
                from,
                index,
                text: self.text(&element).trim().to_string(),
            });
        }
        for key in order {
            if let Some(run) = groups.remove(&key) {
                self.sequence(run);
            }
        }
    }

    /// Reports the one step of a run whose offset between target and
    /// source index differs from all the others, when at least three agree.
    fn sequence(&mut self, run: Vec<Step>) {
        if run.len() < 4 {
            return;
        }
        let mut counts: FxHashMap<i64, usize> = FxHashMap::default();
        for s in &run {
            *counts.entry(s.at - s.from).or_default() += 1;
        }
        let Some((&offset, &count)) = counts.iter().max_by_key(|(_, c)| **c) else {
            return;
        };
        if count != run.len() - 1 || count < 3 {
            return;
        }
        let Some(odd) = run.iter().find(|s| s.at - s.from != offset) else {
            return;
        };
        let expected = odd.at - offset;
        let fix = Fix {
            title: format!("Change to `{}({expected})`", odd.source),
            edits: vec![Edit {
                range: odd.index,
                text: expected.to_string(),
            }],
            safe: false,
        };
        self.report_fix(
            codes::BROKEN_SEQUENCE,
            odd.range,
            format!(
                "`{}` breaks the pattern of its {count} neighbors (`{}` index i goes with `{}` \
                 index i{}): `{}({expected})` expected",
                odd.text,
                odd.target,
                odd.source,
                match offset {
                    0 => String::new(),
                    o if o > 0 => format!(" - {o}"),
                    o => format!(" + {}", -o),
                },
                odd.source
            ),
            fix,
        );
    }

    /// Removing the `elsif` branch of `condition`, up to the next `elsif`,
    /// `else` or `end`.
    fn branch_removal(&self, node: &SyntaxNode, condition: &SyntaxNode) -> Option<Fix> {
        use SyntaxKind::*;
        let tokens: Vec<_> = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .collect();
        let at = condition.text_range().start();
        let elsif = tokens
            .iter()
            .rev()
            .find(|t| t.text_range().end() <= at && t.kind() == ELSIF_KW)?;
        let next = tokens.iter().find(|t| {
            t.text_range().start() >= at && matches!(t.kind(), ELSIF_KW | ELSE_KW | END_KW)
        })?;
        let text = self.c.text;
        // From the start of a line when only spaces come before.
        let line_start = |offset: TextSize| {
            let o = usize::from(offset);
            let start = text[..o].rfind('\n').map_or(0, |i| i + 1);
            if text[start..o].trim().is_empty() {
                TextSize::from(start as u32)
            } else {
                offset
            }
        };
        Some(Fix {
            title: "Remove the branch".into(),
            edits: vec![Edit {
                range: TextRange::new(
                    line_start(elsif.text_range().start()),
                    line_start(next.text_range().start()),
                ),
                text: String::new(),
            }],
            safe: false,
        })
    }

    // ---- sema/unreachable-branch, sema/branch-clone -------------------------------------------------------

    pub(super) fn if_clones(&mut self, node: &SyntaxNode) {
        let branches = if_branches(node);
        // A condition that repeats an earlier one: its branch never runs.
        let mut seen: Vec<(u64, TextRange)> = Vec::new();
        for (condition, _) in branches.iter().filter(|_| self.h.unreachable_branch) {
            let Some(condition) = condition else {
                continue;
            };
            let key = fingerprint([condition]);
            if let Some((_, first)) = seen.iter().find(|(k, _)| *k == key) {
                let line = self.line(*first);
                let message = format!(
                    "this condition is the same as the one on line {line}, so its branch \
                     never runs"
                );
                match self.branch_removal(node, condition) {
                    Some(fix) => self.report_fix(
                        codes::UNREACHABLE_BRANCH,
                        condition.text_range(),
                        message,
                        fix,
                    ),
                    None => self.report(codes::UNREACHABLE_BRANCH, condition.text_range(), message),
                }
            } else {
                seen.push((key, condition.text_range()));
            }
        }
        // Every branch, `else` included, doing the same.
        if self.h.branch_clone
            && branches.len() >= 2
            && branches.last().is_some_and(|(c, _)| c.is_none())
        {
            let bodies: Vec<u64> = branches.iter().map(|(_, s)| fingerprint(s)).collect();
            if !branches[0].1.is_empty() && bodies.iter().all(|b| *b == bodies[0]) {
                let start = node.text_range().start();
                self.report(
                    codes::BRANCH_CLONE,
                    TextRange::new(start, start + vfl_syntax::TextSize::from(2)),
                    "every branch of this `if` does the same thing: the conditions change nothing"
                        .into(),
                );
            }
        }
    }

    /// Neighboring alternatives of a `case` with the same statements.
    pub(super) fn case_clones(&mut self, node: &SyntaxNode) {
        let alternatives: Vec<SyntaxNode> = node
            .children()
            .filter(|n| n.kind() == SyntaxKind::CASE_ALTERNATIVE)
            .collect();
        // A decoder table (one alternative a line) repeats on purpose.
        let one_liners = alternatives
            .iter()
            .filter(|a| !self.text(a).contains('\n'))
            .count();
        if one_liners > 3 {
            return;
        }
        // The body of each alternative (`None` for nothing or `null`), and
        // whether it is `others`.
        let alternatives: Vec<(SyntaxNode, Option<u64>, bool)> = alternatives
            .into_iter()
            .map(|a| {
                let others = a
                    .children()
                    .find(|n| n.kind() == SyntaxKind::CHOICES)
                    .is_some_and(|c| c.has_child(|k| k == SyntaxKind::OTHERS_KW));
                let body: Vec<SyntaxNode> = a
                    .children()
                    .filter(|n| super::super::is_statement(n.kind()))
                    .collect();
                let empty = match body.as_slice() {
                    [] => true,
                    [one] => one.kind() == SyntaxKind::NULL_STMT,
                    _ => false,
                };
                let body = (!empty).then(|| fingerprint(&body));
                (a, body, others)
            })
            .collect();
        for pair in alternatives.windows(2) {
            let [(_, first, first_others), (second, body, others)] = pair else {
                continue;
            };
            if *first_others || *others || body.is_none() || first != body {
                continue;
            }
            let choices = second
                .children()
                .find(|n| n.kind() == SyntaxKind::CHOICES)
                .map_or(second.text_range(), |c| c.text_range());
            self.report(
                codes::BRANCH_CLONE,
                choices,
                "these choices do the same as the alternative above: merge them \
                 (`when a | b =>`), or check that one of the two is not a copy left unchanged"
                    .into(),
            );
        }
    }

    // ---- sema/process-restarts -------------------------------------------------------

    pub(super) fn process_restarts(&mut self, node: &SyntaxNode) {
        use SyntaxKind::*;
        if node.has_child(|k| k == SENSITIVITY_LIST)
            || node.children().any(|n| n.kind() == SENSITIVITY_LIST)
        {
            return;
        }
        let body = process_body(node);
        let Some(last) = body.last() else {
            return;
        };
        let timed = vfl_syntax::green_walk::descendants_where(node, |k| k == WAIT_STMT)
            .iter()
            .any(|w| w.has_child(|k| k == FOR_KW));
        if !timed {
            return;
        }
        let stops = match last.kind() {
            // `wait;`
            WAIT_STMT => !last.has_child(|k| matches!(k, UNTIL_KW | ON_KW | FOR_KW)),
            PROCEDURE_CALL_STMT => last
                .children()
                .next()
                .and_then(|n| crate::resolver::mark_token(&n))
                .is_some_and(|t| {
                    matches!(
                        t.text().to_ascii_lowercase().as_str(),
                        "stop" | "finish" | "end_simulation" | "std_stop"
                    )
                }),
            // `loop ... end loop;` with no scheme never ends.
            LOOP_STMT => !last.has_child(|k| matches!(k, WHILE_KW | FOR_KW)),
            ASSERT_STMT | REPORT_STMT => canonical(last).contains("failure"),
            _ => false,
        };
        if stops {
            return;
        }
        // A clock or toggle generator restarts on purpose: it only
        // assigns one signal and waits.
        let mut targets = Vec::new();
        let mut only_assignments = true;
        for statement in &body {
            match statement.kind() {
                SIGNAL_ASSIGN_STMT => {
                    if let Some(t) = statement.children().next() {
                        let t = canonical(&t);
                        if !targets.contains(&t) {
                            targets.push(t);
                        }
                    }
                }
                WAIT_STMT
                    if statement.has_child(|k| k == FOR_KW)
                        && !statement.has_child(|k| matches!(k, UNTIL_KW | ON_KW)) => {}
                _ => only_assignments = false,
            }
        }
        if only_assignments && targets.len() <= 1 && last.kind() == WAIT_STMT {
            return;
        }
        // Waits only on signals, and a process that loops on purpose
        // (`while true loop`), are left alone too: only processes driven
        // by time are checked.
        let start = node.text_range().start();
        let label = node
            .children()
            .find(|n| n.kind() == LABEL)
            .map(|l| l.text_range());
        let range =
            label.unwrap_or_else(|| TextRange::new(start, start + vfl_syntax::TextSize::from(7)));
        // `wait;` after the last statement, on a line of its own.
        let text = self.c.text;
        let end = crate::extra::trimmed(last).end();
        let start = crate::extra::trimmed(last).start();
        let line = text[..usize::from(start)].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = text[line..usize::from(start)]
            .chars()
            .take_while(|c| c.is_whitespace())
            .collect();
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let also = wrap_in_loop(text, &body[0], end, &indent, newline, node)
            .into_iter()
            .collect();
        self.out.push(crate::diagnostic::Diagnostic {
            code: codes::PROCESS_RESTARTS,
            file: self.c.file,
            range,
            message: "this process has no sensitivity list and does not end with `wait;`, \
             `std.env.stop` or an endless loop: after its last statement it starts over and \
             plays its stimuli again"
                .into(),
            fix: Some(Fix {
                title: "End it with `wait;`".into(),
                edits: vec![Edit {
                    range: TextRange::empty(end),
                    text: format!("{newline}{indent}wait;"),
                }],
                safe: false,
            }),
            also,
        });
    }

    // ---- sema/unbounded-wait ------------------------------------------------------

    pub(super) fn unbounded_wait(&mut self, node: &SyntaxNode) {
        use SyntaxKind::*;
        if !node.has_child(|k| matches!(k, UNTIL_KW | ON_KW)) || node.has_child(|k| k == FOR_KW) {
            return;
        }
        if self.c.rtl != Some(false) {
            return;
        }
        // A clocked wait, `wait until rising_edge(clk)`, always ends.
        if node
            .children()
            .find(|n| n.kind() != LABEL)
            .is_some_and(|c| super::is_edge(&c))
        {
            return;
        }
        // In a procedure, the caller decides.
        if node.ancestors().any(|a| a.kind() == SUBPROGRAM_BODY) {
            return;
        }
        let message = "this `wait` has no timeout: if the design never answers, the simulation \
             hangs without a message; add `for <time>` and check the condition after it"
            .to_string();
        match self.wait_timeout(node) {
            Some(fix) => self.report_fix(codes::UNBOUNDED_WAIT, node.text_range(), message, fix),
            None => self.report(codes::UNBOUNDED_WAIT, node.text_range(), message),
        }
    }

    /// Adds `for <timeout>` to a `wait` and, on the next line, an `assert`
    /// of what it waits for: its condition, or an event on its signals.
    fn wait_timeout(&self, node: &SyntaxNode) -> Option<Fix> {
        use SyntaxKind::*;
        let options = self.h.unbounded_wait.as_ref()?;
        let text = self.c.text;
        let semi = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SEMI)?
            .text_range()
            .start();
        // The condition follows `until`; without one, any event on the
        // signals of `on` ends the wait.
        let until = node
            .children_with_tokens()
            .skip_while(|e| e.kind() != UNTIL_KW)
            .find_map(|e| e.into_node());
        let condition = match until {
            Some(cond) => self.text(&cond).trim().to_string(),
            None => node
                .children()
                .find(|n| n.kind() == SENSITIVITY_LIST)?
                .children()
                .map(|n| format!("{}'event", self.text(&n).trim()))
                .collect::<Vec<_>>()
                .join(" or "),
        };
        // One line, for the message; a comment inside would swallow the rest.
        if condition.contains("--") {
            return None;
        }
        let condition = condition.split_whitespace().collect::<Vec<_>>().join(" ");
        let at = TextSize::from(text[..usize::from(semi)].trim_end().len() as u32);
        let nl = crate::branches::newline(text, semi);
        let indent = crate::branches::line_indent(text, node.text_range().start());
        let message = options
            .message
            .replace("{condition}", &condition)
            .replace('"', "\"\"");
        let end = semi + TextSize::from(1);
        Some(Fix {
            title: format!("Add a {} timeout and an `assert`", options.timeout),
            edits: vec![
                Edit {
                    range: TextRange::empty(at),
                    text: format!(" for {}", options.timeout),
                },
                Edit {
                    range: TextRange::empty(end),
                    text: format!(
                        "{nl}{indent}assert {condition} report \"{message}\" severity error;"
                    ),
                },
            ],
            safe: false,
        })
    }

    // ---- sema/swapped-association ---------------------------------------------------

    pub(super) fn swapped(&mut self, list: &SyntaxNode) {
        let mut pairs: Vec<(String, String, TextRange, TextRange)> = Vec::new();
        for element in list
            .children()
            .filter(|n| n.kind() == SyntaxKind::ASSOCIATION_ELEMENT)
        {
            if !element.has_child(|k| k == SyntaxKind::ARROW) {
                continue;
            }
            let mut parts = element.children();
            let (Some(formal), Some(actual)) = (parts.next(), parts.next()) else {
                continue;
            };
            if formal.kind() != SyntaxKind::NAME || actual.kind() != SyntaxKind::NAME {
                continue;
            }
            // Only objects: a constant or a literal is chosen on purpose.
            if !self.named(&actual).is_some_and(|(_, d)| {
                matches!(
                    d.kind,
                    DeclKind::Signal | DeclKind::Port { .. } | DeclKind::Variable
                )
            }) {
                continue;
            }
            pairs.push((
                canonical(&formal),
                canonical(&actual),
                element.text_range(),
                crate::extra::trimmed(&actual),
            ));
        }
        for i in 0..pairs.len() {
            for j in i + 1..pairs.len() {
                let (fa, aa, _, xa) = &pairs[i];
                let (fb, ab, range, xb) = &pairs[j];
                if fits(aa, fb) && fits(ab, fa) && !fits(aa, fa) && !fits(ab, fb) {
                    let fix = Fix {
                        title: "Swap the two actuals".into(),
                        edits: vec![
                            Edit {
                                range: *xa,
                                text: self.c.text[std::ops::Range::<usize>::from(*xb)].to_string(),
                            },
                            Edit {
                                range: *xb,
                                text: self.c.text[std::ops::Range::<usize>::from(*xa)].to_string(),
                            },
                        ],
                        safe: false,
                    };
                    self.report_fix(
                        codes::SWAPPED_ASSOCIATION,
                        *range,
                        format!(
                            "`{fa} => {aa}` and `{fb} => {ab}` look swapped: each actual's \
                             name fits the other formal"
                        ),
                        fix,
                    );
                }
            }
        }
    }
}

/// `sema/process-restarts`: wraps the statements of a process in an
/// endless `loop ... end loop;`, one indent deeper, so that repeating is
/// explicit. `None` when the first statement shares its line with code.
fn wrap_in_loop(
    text: &str,
    first: &SyntaxNode,
    end: TextSize,
    indent: &str,
    newline: &str,
    process: &SyntaxNode,
) -> Option<Fix> {
    let start = usize::from(crate::extra::trimmed(first).start());
    let line = text[..start].rfind('\n').map_or(0, |i| i + 1);
    if !text[line..start].chars().all(char::is_whitespace) {
        return None;
    }
    // One level = the body's indent minus the process's.
    let p = usize::from(process.text_range().start());
    let p_line = text[..p].rfind('\n').map_or(0, |i| i + 1);
    let outer = text[p_line..p].len() - text[p_line..p].trim_start().len();
    let unit = match indent.get(outer..) {
        Some(u) if !u.is_empty() && indent.chars().all(|c| c == ' ' || c == '\t') => u,
        _ => "  ",
    };
    let at = |i: usize| TextRange::empty(TextSize::from(i as u32));
    let mut edits = vec![Edit {
        range: at(line),
        text: format!("{indent}loop{newline}{unit}"),
    }];
    let end = usize::from(end);
    let mut i = line;
    while let Some(n) = text[i..end].find('\n') {
        i += n + 1;
        if !matches!(text.as_bytes().get(i), Some(b'\n' | b'\r')) {
            edits.push(Edit {
                range: at(i),
                text: unit.to_string(),
            });
        }
    }
    edits.push(Edit {
        range: at(end),
        text: format!("{newline}{indent}end loop;"),
    });
    Some(Fix {
        title: "Wrap it in a `loop`".into(),
        edits,
        safe: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_fit() {
        assert!(fits("s_din_b", "din_b"));
        assert!(!fits("s_din_b", "din_a"));
        assert!(fits("rx_data", "data"));
        assert!(!fits("i", "clk"));
    }
}
