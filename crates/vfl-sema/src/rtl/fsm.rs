//! State machines: a `case` on a signal or variable of an enumeration
//! type, whose alternatives assign literals of that type to it or to a
//! next-state object. Reports states no transition reaches, and states
//! nothing but a reset leaves.

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_syntax::green_walk::{ChildTokens, descendants_where};
use vfl_syntax::{SyntaxKind, SyntaxNode, TextRange, TextSize};

use super::Checker;
use crate::decl::{DeclId, DeclKind, Target, TypeDef};
use crate::diagnostic::{Diagnostic, Edit, Fix, codes};
use crate::resolver::mark_token;

/// A `case` on a state whose `when others` takes states no choice names.
struct CaseGap {
    ty: DeclId,
    state: DeclId,
    /// Its `case` keyword.
    keyword: TextRange,
    /// The positions of the states, in the type.
    missing: Vec<usize>,
    /// `A | B`, the missing states.
    choices: String,
    /// The alternative for them, when `when others` starts its line.
    branch: Option<Edit>,
}

/// One alternative of a `case` on the state.
struct Alternative {
    range: TextRange,
    /// The literals it names, with the range of each choice.
    choices: Vec<(usize, TextRange)>,
}

impl Checker<'_> {
    /// The enumeration type of an object, with its literals, when it is
    /// declared in the project rather than a standard library.
    fn user_enum(&self, id: DeclId) -> Option<(DeclId, &[String])> {
        let mut mark = self.decl(id)?.subtype?;
        for _ in 0..32 {
            let decl = self.decl(mark)?;
            match decl.kind {
                DeclKind::Type => break,
                DeclKind::Subtype => mark = decl.subtype?,
                _ => return None,
            }
        }
        let decl = self.decl(mark)?;
        if self.ctx.files[decl.file as usize].builtin {
            return None;
        }
        match decl.type_def.as_deref()? {
            TypeDef::Enum(literals)
                if literals.len() > 1 && literals.iter().any(|l| !l.starts_with('\'')) =>
            {
                Some((mark, literals))
            }
            _ => None,
        }
    }

    /// The index of the literal of `ty` a name denotes.
    fn literal_of(&self, name: &SyntaxNode, ty: DeclId, literals: &[String]) -> Option<usize> {
        if name.kind() != SyntaxKind::NAME {
            return None;
        }
        let token = mark_token(name)?;
        let r = &self.result.refs[*self.refs_at.get(&token.text_range())?];
        r.targets.iter().find_map(|t| match t {
            Target::Decl(id) => self
                .decl(*id)
                .filter(|d| d.kind == DeclKind::EnumLiteral && d.subtype == Some(ty))
                .and_then(|d| literals.iter().position(|l| *l == d.name)),
            Target::Library(_) => None,
        })
    }

    /// A state object: a signal or variable of this unit.
    fn state_object(&self, name: &SyntaxNode) -> Option<DeclId> {
        if name.kind() != SyntaxKind::NAME {
            return None;
        }
        let id = self.target(&mark_token(name)?)?;
        (id.unit == self.unit
            && matches!(self.decl(id)?.kind, DeclKind::Signal | DeclKind::Variable))
        .then_some(id)
    }

    pub(super) fn state_machines(&mut self, root: &SyntaxNode) {
        let mut machines: FxHashMap<DeclId, Vec<SyntaxNode>> = FxHashMap::default();
        let mut gaps = Vec::new();
        for case in std::mem::take(&mut self.cases) {
            let Some(selector) = case.children().find(|n| n.kind() != SyntaxKind::LABEL) else {
                continue;
            };
            if let Some(id) = self.state_object(&selector)
                && self.user_enum(id).is_some()
            {
                gaps.extend(self.case_gap(&case, id));
                machines.entry(id).or_default().push(case);
            }
        }
        self.missing_states(gaps);
        if machines.is_empty() {
            return;
        }
        let assignments: Vec<SyntaxNode> = root
            .descendants()
            .filter(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::SIGNAL_ASSIGN_STMT
                        | SyntaxKind::VARIABLE_ASSIGN_STMT
                        | SyntaxKind::SELECTED_ASSIGN_STMT
                )
            })
            .collect();
        let mut machines: Vec<(DeclId, Vec<SyntaxNode>)> = machines.into_iter().collect();
        machines.sort_by_key(|(id, _)| *id);
        for (state, cases) in machines {
            self.machine(root, state, &cases, &assignments);
        }
    }

    /// The target of an assignment.
    fn assignment_target(node: &SyntaxNode) -> Option<SyntaxNode> {
        let selected = node.kind() == SyntaxKind::SELECTED_ASSIGN_STMT;
        node.children_with_tokens()
            .skip_while(|e| selected && e.kind() != SyntaxKind::SELECT_KW)
            .filter_map(|e| e.into_node())
            .find(|n| n.kind() != SyntaxKind::LABEL)
    }

    fn machine(
        &mut self,
        root: &SyntaxNode,
        state: DeclId,
        cases: &[SyntaxNode],
        assignments: &[SyntaxNode],
    ) -> Option<()> {
        use SyntaxKind::*;
        let (ty, literals) = self.user_enum(state)?;
        let count = literals.len();

        // The alternatives, and which one each state takes in each case.
        let mut alternatives: Vec<Alternative> = Vec::new();
        // For each alternative, the states that take it.
        let mut takers: Vec<Vec<usize>> = Vec::new();
        for case in cases {
            let mut taken = vec![false; count];
            let mut others = None;
            for alternative in case.children().filter(|n| n.kind() == CASE_ALTERNATIVE) {
                let choices = alternative.children().find(|n| n.kind() == CHOICES)?;
                let mut named = Vec::new();
                for element in choices.children_with_tokens() {
                    match element {
                        rowan::NodeOrToken::Token(t) if t.kind() == OTHERS_KW => {
                            others = Some(alternatives.len());
                        }
                        rowan::NodeOrToken::Token(_) => {}
                        rowan::NodeOrToken::Node(n) => {
                            // Ranges and anything else are not followed.
                            let literal = self.literal_of(&n, ty, literals)?;
                            named.push((literal, n.text_range()));
                        }
                    }
                }
                let mut states = Vec::new();
                for &(literal, _) in &named {
                    if !taken[literal] {
                        taken[literal] = true;
                        states.push(literal);
                    }
                }
                takers.push(states);
                alternatives.push(Alternative {
                    range: alternative.text_range(),
                    choices: named,
                });
            }
            if let Some(others) = others {
                takers[others].extend((0..count).filter(|&s| !taken[s]));
            }
        }

        // The state object and the next-state objects assigned in the
        // alternatives.
        let mut group: FxHashSet<DeclId> = [state].into_iter().collect();
        let in_alternative = |r: TextRange| alternatives.iter().any(|a| a.range.contains_range(r));
        for assignment in assignments {
            if in_alternative(assignment.text_range())
                && let Some(id) =
                    Self::assignment_target(assignment).and_then(|t| self.state_object(&t))
                && self.user_enum(id).is_some_and(|(t, _)| t == ty)
            {
                group.insert(id);
            }
        }

        // Every assignment to the group: a literal, or another member.
        let mut accounted: FxHashSet<TextRange> = FxHashSet::default();
        let mut assigned: Vec<(TextRange, usize)> = Vec::new();
        for assignment in assignments {
            let Some(target) = Self::assignment_target(assignment) else {
                continue;
            };
            if self
                .state_object(&target)
                .is_none_or(|id| !group.contains(&id))
            {
                continue;
            }
            accounted.insert(mark_token(&target)?.text_range());
            let mut values = Vec::new();
            for n in assignment.children().skip_while(|n| *n != target).skip(1) {
                if n.kind() != DELAY_MECHANISM {
                    Self::assigned_values(&n, &mut values);
                }
            }
            for value in values {
                if let Some(literal) = self.literal_of(&value, ty, literals) {
                    assigned.push((assignment.text_range(), literal));
                } else if self
                    .state_object(&value)
                    .is_none_or(|v| !group.contains(&v))
                {
                    return None;
                }
            }
        }
        // Written any other way (a procedure, an aggregate, a port map):
        // the transitions are not known.
        for r in &self.result.refs {
            if r.access.writes()
                && !accounted.contains(&r.range)
                && r.targets
                    .iter()
                    .any(|t| matches!(t, Target::Decl(id) if group.contains(id)))
            {
                return None;
            }
        }

        // Transitions.
        let mut edges: Vec<FxHashSet<usize>> = vec![FxHashSet::default(); count];
        let mut any_edge = false;
        let mut roots: Vec<usize> = Vec::new();
        let mut global: Vec<usize> = Vec::new();
        for (range, literal) in assigned {
            let innermost = alternatives
                .iter()
                .enumerate()
                .filter(|(_, a)| a.range.contains_range(range))
                .min_by_key(|(_, a)| a.range.len());
            match innermost {
                Some((index, _)) => {
                    any_edge = true;
                    for &from in &takers[index] {
                        edges[from].insert(literal);
                    }
                }
                None if self.reset_ranges.iter().any(|r| r.contains_range(range)) => {
                    roots.push(literal)
                }
                // Assigned outside the `case`: possibly from any state.
                None => global.push(literal),
            }
        }
        if !any_edge {
            return None;
        }

        // The initial value, or the first literal.
        let decl = self.decl(state)?;
        let initial = match root.covering_element(decl.full_range) {
            rowan::NodeOrToken::Node(n) => n
                .ancestors()
                .find(|n| matches!(n.kind(), SIGNAL_DECL | VARIABLE_DECL))
                .and_then(|d| {
                    d.children_with_tokens()
                        .skip_while(|e| e.kind() != COLON_EQ)
                        .find_map(|e| e.into_node())
                })
                .and_then(|v| self.literal_of(&v, ty, literals)),
            rowan::NodeOrToken::Token(_) => None,
        }
        .unwrap_or(0);

        let mut reached = vec![false; count];
        let mut stack: Vec<usize> = std::iter::once(initial)
            .chain(roots.iter().copied())
            .chain(global.iter().copied())
            .collect();
        while let Some(s) = stack.pop() {
            if std::mem::replace(&mut reached[s], true) {
                continue;
            }
            stack.extend(edges[s].iter().copied().filter(|&t| !reached[t]));
        }

        let type_name = self
            .decl(ty)
            .map(|d| d.spelling.clone())
            .unwrap_or_default();
        let state_name = decl.spelling.clone();
        let spelling = |literal: usize| -> String {
            self.decl(ty)
                .and_then(|d| d.members.as_ref())
                .and_then(|m| m.get(&literals[literal]).first().copied())
                .and_then(|id| self.decl(id))
                .map_or_else(|| literals[literal].clone(), |d| d.spelling.clone())
        };
        let mut reported: FxHashSet<usize> = FxHashSet::default();
        let mut diags = Vec::new();
        for alternative in &alternatives {
            for &(literal, range) in &alternative.choices {
                if !reported.insert(literal) {
                    continue;
                }
                if !reached[literal] {
                    diags.push(Diagnostic {
                        code: codes::FSM_UNREACHABLE_STATE,
                        file: self.file,
                        range,
                        message: format!(
                            "no transition of `{state_name}` reaches state `{}` of `{type_name}`",
                            spelling(literal)
                        ),
                        fix: None,
                        also: Vec::new(),
                    });
                } else if global.is_empty() && edges[literal].iter().all(|&t| t == literal) {
                    diags.push(Diagnostic {
                        code: codes::FSM_STUCK_STATE,
                        file: self.file,
                        range,
                        message: format!(
                            "`{state_name}` never leaves state `{}` once there, except by a reset",
                            spelling(literal)
                        ),
                        fix: None,
                        also: Vec::new(),
                    });
                }
            }
        }
        self.diags.extend(diags);
        Some(())
    }

    /// The states of its type that a `case` on a state leaves to its `when
    /// others`, when it has one (without, `sema/incomplete-case` reports
    /// them).
    fn case_gap(&self, case: &SyntaxNode, state: DeclId) -> Option<CaseGap> {
        use SyntaxKind::*;
        let (ty, literals) = self.user_enum(state)?;
        if !descendants_where(case, |k| k == ERROR).is_empty() {
            return None;
        }
        let mut named = vec![false; literals.len()];
        let mut others = None;
        for alternative in case.children().filter(|n| n.kind() == CASE_ALTERNATIVE) {
            let choices = alternative.children().find(|n| n.kind() == CHOICES)?;
            for element in choices.children_with_tokens() {
                match element {
                    rowan::NodeOrToken::Token(t) if t.kind() == OTHERS_KW => {
                        others = Some(alternative.clone())
                    }
                    rowan::NodeOrToken::Token(_) => {}
                    // Ranges and anything else are not followed.
                    rowan::NodeOrToken::Node(n) => named[self.literal_of(&n, ty, literals)?] = true,
                }
            }
        }
        let others = others?;
        let missing: Vec<usize> = (0..literals.len()).filter(|&l| !named[l]).collect();
        if missing.is_empty() {
            return None;
        }
        // One `when` naming the missing states, before `when others`,
        // doing what `when others` does, so the design is unchanged (one
        // alternative, not a copy per state, which `sema/branch-clone`
        // would report).
        let text = &self.ctx.files[self.file as usize].text;
        let when = usize::from(others.text_range().start());
        let line = text[..when].rfind('\n').map_or(0, |i| i + 1);
        let arrow = others.child_token(|k| k == ARROW)?.text_range().end();
        let body = text[usize::from(arrow)..usize::from(others.text_range().end())].trim_end();
        let choices = missing
            .iter()
            .map(|&l| self.literal_spelling_of(ty, literals, l))
            .collect::<Vec<_>>()
            .join(" | ");
        let branch = text[line..when].trim().is_empty().then(|| {
            let newline = if text[..line].ends_with("\r\n") {
                "\r\n"
            } else {
                "\n"
            };
            Edit {
                range: TextRange::empty(TextSize::from(line as u32)),
                text: format!("{}when {choices} =>{body}{newline}", &text[line..when]),
            }
        });
        Some(CaseGap {
            ty,
            state,
            keyword: case.child_token(|k| k == CASE_KW)?.text_range(),
            missing,
            choices,
            branch,
        })
    }

    /// The literal of `ty` at `position`, as declared.
    fn literal_spelling_of(&self, ty: DeclId, literals: &[String], position: usize) -> String {
        self.literal_decl(ty, literals, position)
            .and_then(|id| self.decl(id))
            .map_or_else(|| literals[position].clone(), |d| d.spelling.clone())
    }

    fn literal_decl(&self, ty: DeclId, literals: &[String], position: usize) -> Option<DeclId> {
        self.decl(ty)?
            .members
            .as_ref()?
            .get(&literals[position])
            .first()
            .copied()
    }

    /// `sema/fsm-missing-state`: reported on each missing state's literal
    /// when its type is declared in this file, else on each `case`.
    fn missing_states(&mut self, gaps: Vec<CaseGap>) {
        let mut by_type: FxHashMap<DeclId, Vec<CaseGap>> = FxHashMap::default();
        for gap in gaps {
            by_type.entry(gap.ty).or_default().push(gap);
        }
        let mut by_type: Vec<_> = by_type.into_iter().collect();
        by_type.sort_by_key(|(ty, _)| *ty);
        for (ty, gaps) in by_type {
            self.type_gaps(ty, &gaps);
        }
    }

    fn type_gaps(&mut self, ty: DeclId, gaps: &[CaseGap]) -> Option<()> {
        let type_decl = self.decl(ty)?;
        let (_, literals) = self.user_enum(gaps[0].state)?;
        let type_name = type_decl.spelling.clone();
        let state_name = |id: DeclId| {
            self.decl(id)
                .map_or_else(String::new, |d| d.spelling.clone())
        };
        let branch_fix = |gaps: &[&CaseGap]| {
            let edits: Vec<Edit> = gaps.iter().filter_map(|g| g.branch.clone()).collect();
            (!edits.is_empty()).then(|| Fix {
                title: match gaps {
                    [one] => format!("Add `when {}`, doing what `when others` does", one.choices),
                    _ => format!(
                        "Add `when` alternatives for the missing states to the {} `case`s, doing what their `when others` does",
                        gaps.len()
                    ),
                },
                edits,
                safe: true,
            })
        };
        if type_decl.file != self.file {
            // The literals are in another file: on the `case`.
            let mut diags = Vec::new();
            for gap in gaps {
                let names: Vec<String> = gap
                    .missing
                    .iter()
                    .map(|&l| format!("`{}`", self.literal_spelling_of(ty, literals, l)))
                    .collect();
                let states = if names.len() == 1 { "state" } else { "states" };
                diags.push(Diagnostic {
                    code: codes::FSM_MISSING_STATE,
                    file: self.file,
                    range: gap.keyword,
                    message: format!(
                        "`when others` takes {states} {} of `{type_name}`: give every state its own `when`",
                        names.join(", ")
                    ),
                    fix: branch_fix(&[gap]),
                    also: Vec::new(),
                });
            }
            self.diags.extend(diags);
            return Some(());
        }
        let text = &self.ctx.files[self.file as usize].text;
        let mut missing: Vec<usize> = gaps
            .iter()
            .flat_map(|g| g.missing.iter().copied())
            .collect();
        missing.sort_unstable();
        missing.dedup();
        // Each missing state with its declaration and whether nothing names
        // it, when the type is declared in this unit, which then sees
        // every use of it.
        let mut states = Vec::new();
        for l in missing {
            let id = self.literal_decl(ty, literals, l)?;
            let unused = ty.unit == self.unit
                && !self.result.refs.iter().any(|r| {
                    r.targets
                        .iter()
                        .any(|t| matches!(t, Target::Decl(d) if *d == id))
                });
            states.push((l, self.decl(id)?, unused));
        }
        let unused: Vec<TextRange> = states
            .iter()
            .filter(|(_, _, unused)| *unused)
            .map(|(_, d, _)| d.range)
            .collect();
        // `'high`, `'pos` and the encoding change: unsafe.
        let removal = |ranges: &[TextRange], title: String| {
            self.literal_removal(type_decl, ranges).map(|edits| Fix {
                title,
                edits,
                safe: false,
            })
        };
        let remove_all = (unused.len() > 1)
            .then(|| {
                removal(
                    &unused,
                    format!(
                        "Remove the {} unused states from `{type_name}`",
                        unused.len()
                    ),
                )
            })
            .flatten();
        let mut diags = Vec::new();
        for (l, decl, is_unused) in states {
            let cases: Vec<&CaseGap> = gaps.iter().filter(|g| g.missing.contains(&l)).collect();
            let lines: Vec<String> = cases
                .iter()
                .map(|g| {
                    format!(
                        "`{}` at line {}",
                        state_name(g.state),
                        self.ctx.line_of(self.file, g.keyword.start())
                    )
                })
                .collect();
            let message = format!(
                "state `{}` has no `when` of its own: `when others` takes it in the `case` on {}",
                decl.spelling,
                lines.join(", ")
            );
            let mut also = Vec::new();
            if is_unused {
                let name = &text[std::ops::Range::<usize>::from(decl.range)];
                also.extend(removal(
                    &[decl.range],
                    format!("Remove the unused state `{name}` from `{type_name}`"),
                ));
                also.extend(remove_all.clone());
            }
            diags.push(Diagnostic {
                code: codes::FSM_MISSING_STATE,
                file: self.file,
                range: decl.range,
                message,
                fix: branch_fix(&cases),
                also,
            });
        }
        self.diags.extend(diags);
        Some(())
    }

    /// The edits that remove the literals at `removed` from the list of an
    /// enumeration type declared in this file: each one up to the next
    /// literal, and the trailing ones from the end of the last kept one.
    fn literal_removal(&self, ty: &crate::decl::Decl, removed: &[TextRange]) -> Option<Vec<Edit>> {
        if removed.is_empty() {
            return None;
        }
        let root = self.ctx.files[self.file as usize].syntax();
        let list: Vec<TextRange> = match root.covering_element(ty.full_range) {
            rowan::NodeOrToken::Node(n) => n
                .descendants()
                .find(|n| n.kind() == SyntaxKind::ENUM_TYPE_DEF)?
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| {
                    matches!(
                        t.kind(),
                        SyntaxKind::IDENT | SyntaxKind::EXT_IDENT | SyntaxKind::CHAR_LITERAL
                    )
                })
                .map(|t| t.text_range())
                .collect(),
            rowan::NodeOrToken::Token(_) => return None,
        };
        let gone = |r: &TextRange| removed.contains(r);
        if !removed.iter().all(|r| list.contains(r)) {
            return None;
        }
        let last_kept = list.iter().rposition(|r| !gone(r))?;
        let mut edits = Vec::new();
        for (i, r) in list.iter().enumerate().take(last_kept) {
            if gone(r) {
                edits.push(Edit {
                    range: TextRange::new(r.start(), list[i + 1].start()),
                    text: String::new(),
                });
            }
        }
        if last_kept + 1 < list.len() {
            edits.push(Edit {
                range: TextRange::new(list[last_kept].end(), list[list.len() - 1].end()),
                text: String::new(),
            });
        }
        Some(edits)
    }
}
