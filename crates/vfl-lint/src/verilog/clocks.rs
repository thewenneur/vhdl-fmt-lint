//! Clocks and what they register: clock domains crossed without a
//! synchronizer, clocks made by logic or read as data, both edges of a
//! clock, resets that come from logic or from another domain, internal
//! tri-states, and loops of combinational logic.
//!
//! All of it is by name within one module: which clock registers a
//! signal, and which signals a continuous assignment or a combinational
//! block makes a signal from. Only whole signals are followed (`a`, not
//! `a[0]` or `a.b`), so that the bits of a vector are not taken for one
//! another, and a module where a macro may declare or drive anything is
//! left alone.

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_sema::{codes, extra_codes};
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, TextRange, TextSize};

use super::procedures::{self, Model, Procedure};
use super::scope::{self, Kind, Use, ident, tokens};
use super::{Unit, names, reads_in, trimmed_range, width};
use crate::Finding;

/// A clocked block whose clock is known.
struct Clocked<'p> {
    procedure: &'p Procedure,
    body: &'p SyntaxNode,
    /// The clock as written: `clk`, `clk[0]`.
    clock: String,
    /// The signal of the clock, when the clock is all of it.
    signal: Option<String>,
    edge: Option<K>,
    /// Where the clock is in the event list.
    range: TextRange,
    /// The asynchronous resets: the other signals of the event list.
    resets: Vec<(String, TextRange)>,
}

/// The signals the leading `if ... else if ...` of a block tests: its
/// asynchronous set and reset.
fn tested(body: &SyntaxNode) -> Vec<String> {
    let mut out = Vec::new();
    let mut statement = match procedures::statements(body).as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    };
    while let Some(node) = statement.filter(|s| s.kind() == K::IF_STMT) {
        let Some((condition, _, otherwise)) = procedures::if_parts(&node) else {
            break;
        };
        out.extend(procedures::signal_test(&condition).map(|(name, ..)| name));
        statement = otherwise;
    }
    out
}

fn clocked<'p>(unit: &Unit, procedures: &'p [Procedure]) -> Vec<Clocked<'p>> {
    let mut out = Vec::new();
    for procedure in procedures {
        let (Model::Clocked, Some(body)) = (procedure.model, &procedure.body) else {
            continue;
        };
        // Code for simulation only: a monitor may use the other edge.
        if unit.translated_off(procedure.node.text_range()) {
            continue;
        }
        let tested = if procedure.events.len() > 1 {
            tested(body)
        } else {
            Vec::new()
        };
        let mut clocks = (procedure.events.iter()).filter(|(name, ..)| !tested.contains(name));
        let (Some((name, edge, event)), None) = (clocks.next(), clocks.next()) else {
            continue;
        };
        let written: String = (event.children().next())
            .map(|signal| signal.text().to_string())
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '(' | ')'))
            .collect();
        out.push(Clocked {
            procedure,
            body,
            signal: (written == *name).then(|| name.clone()),
            clock: written,
            edge: *edge,
            range: trimmed_range(event),
            resets: (procedure.events.iter())
                .filter(|(reset, ..)| reset != name)
                .map(|(reset, _, event)| (reset.clone(), trimmed_range(event)))
                .collect(),
        });
    }
    out
}

/// Whether a value is made by logic: an operator of two values or a
/// choice, rather than a copy or an inversion.
fn is_logic(value: &SyntaxNode) -> bool {
    value.descendants().any(|n| match n.kind() {
        K::CONDITIONAL_EXPR => true,
        K::BINARY_EXPR => tokens(&n).next().is_some_and(|t| {
            matches!(
                t.kind(),
                K::AMP | K::PIPE | K::CARET | K::TILDE_CARET | K::AMP2 | K::PIPE2
            )
        }),
        _ => false,
    })
}

/// Whether a value may be high impedance: a `z` literal, or a choice or
/// concatenation of one.
fn drives_z(value: &SyntaxNode) -> bool {
    match value.kind() {
        K::LITERAL => {
            let text = value.text().to_string();
            text.contains('\'') && text.contains(['z', 'Z'])
        }
        K::CONDITIONAL_EXPR => value.children().skip(1).any(|v| drives_z(&v)),
        K::PAREN_EXPR | K::CONCAT_EXPR | K::REPLICATION_EXPR => {
            value.children().any(|v| drives_z(&v))
        }
        _ => false,
    }
}

/// What the rules share of a module.
struct Module<'u, 'a> {
    unit: &'u Unit<'a>,
    /// The value each signal is continuously assigned, with the
    /// assignment: `assign a = b;`, `wire a = b;`.
    assigned: FxHashMap<String, (SyntaxNode, SyntaxNode)>,
    /// The clocks that register each signal, as written.
    registered: FxHashMap<String, Vec<String>>,
}

impl Module<'_, '_> {
    /// Whether `name` at `at` is a net or variable of the module itself,
    /// not a memory.
    fn signal(&self, name: &str, at: &SyntaxNode) -> bool {
        let decls = self.unit.scope.visible(name, at);
        !decls.is_empty()
            && decls
                .iter()
                .all(|d| d.is_signal() && d.is_static() && !d.unpacked)
    }

    /// The signal `name` is a copy of, through `assign a = b;`.
    fn source<'s>(&'s self, name: &'s str) -> &'s str {
        let mut name = name;
        for _ in 0..8 {
            let copied = self.assigned.get(name).and_then(|(value, _)| {
                (value.kind() == K::NAME_REF && scope::is_simple_ref(value))
                    .then(|| scope::ref_name(value))
                    .flatten()
            });
            // The name as the scope keeps it.
            let declared =
                copied.and_then(|t| self.unit.scope.by_name.get_key_value(ident(&t).as_str()));
            match declared {
                Some((key, _)) => name = key,
                None => break,
            }
        }
        name
    }

    /// The clock that registers `name`, when one known clock does.
    fn domain(&self, name: &str) -> Option<&str> {
        match self.registered.get(name)?.as_slice() {
            [clock] if !clock.is_empty() => Some(self.source(clock)),
            _ => None,
        }
    }
}

/// The value of an assignment: `q <= #1 d` has a delay before it.
fn value_of(assign: &SyntaxNode) -> Option<SyntaxNode> {
    assign.children().filter(|n| n.kind() != K::DELAY).nth(1)
}

pub fn check(
    unit: &Unit,
    procedures: &[Procedure],
    enabled: &impl Fn(&str) -> bool,
    out: &mut Vec<Finding>,
) {
    let crossing = enabled(codes::CLOCK_DOMAIN_CROSSING);
    let multi_bit = enabled(extra_codes::MULTI_BIT_SYNCHRONIZER);
    let gated = enabled(extra_codes::GATED_CLOCK);
    let as_data = enabled(extra_codes::CLOCK_AS_DATA);
    let edges = enabled(extra_codes::MIXED_CLOCK_EDGES);
    let reset_source = enabled(extra_codes::RESET_SOURCE);
    let tristate = enabled(extra_codes::INTERNAL_TRISTATE);
    let loops = enabled(codes::COMBINATIONAL_LOOP);
    let clocks = crossing || multi_bit || gated || as_data || edges || reset_source;
    // A macro used as an item may declare or drive anything.
    if !(clocks || tristate || loops) || unit.node.kind() != K::MODULE_DECL || unit.scope.open {
        return;
    }
    let mut module = Module {
        unit,
        assigned: FxHashMap::default(),
        registered: FxHashMap::default(),
    };
    let continuous = |expr: &&SyntaxNode| {
        expr.kind() == K::ASSIGN_EXPR
            && (expr.parent()).is_some_and(|p| p.kind() == K::CONTINUOUS_ASSIGN)
    };
    for expr in unit.sites.iter().filter(continuous) {
        let mut parts = expr.children();
        if let (Some(target), Some(value), Some(assign)) =
            (parts.next(), parts.next(), expr.parent())
            && target.kind() == K::NAME_REF
            && let Some(name) = scope::ref_name(&target)
        {
            module.assigned.insert(ident(&name), (value, assign));
        }
    }
    for decl in &unit.scope.decls {
        if decl.kind == Kind::Net
            && decl.init
            && let Some(value) = decl.node.children().find(|n| n.kind() != K::NAME)
        {
            let net = decl.node.parent().unwrap_or_else(|| decl.node.clone());
            module.assigned.insert(decl.name.clone(), (value, net));
        }
    }
    if loops {
        combinational_loops(&module, procedures, out);
    }
    // The other rules are for RTL: a testbench has no ports.
    if !unit.has_ports() {
        return;
    }
    if tristate {
        internal_tristates(&module, procedures, out);
    }
    if !clocks {
        return;
    }
    let clocked = clocked(unit, procedures);
    if clocked.is_empty() {
        return;
    }
    // A block whose clock is not known registers on a clock of its own.
    for procedure in procedures.iter().filter(|p| p.model == Model::Clocked) {
        let Some(body) = &procedure.body else {
            continue;
        };
        let clock = (clocked.iter())
            .find(|c| std::ptr::eq(c.procedure, procedure))
            .map_or("", |c| c.clock.as_str());
        let locals = procedure.locals(unit);
        for site in unit.sites_in(body.text_range()) {
            for (target, _) in procedures::assignment_targets(site) {
                let Some(name) = scope::ref_name(&target).map(|t| ident(&t)) else {
                    continue;
                };
                if locals.contains(&name) {
                    continue;
                }
                let list = module.registered.entry(name).or_default();
                if !list.iter().any(|c| c == clock) {
                    list.push(clock.to_owned());
                }
            }
        }
    }
    if edges {
        mixed_edges(unit, &clocked, out);
    }
    if gated {
        gated_clocks(&module, &clocked, out);
    }
    if as_data {
        clock_as_data(&module, &clocked, procedures, out);
    }
    if reset_source {
        reset_sources(&module, &clocked, out);
    }
    if crossing || multi_bit {
        crossings(&module, &clocked, crossing, multi_bit, out);
    }
}

/// A clock used on its rising edge in some blocks and on its falling edge
/// in others.
fn mixed_edges(unit: &Unit, clocked: &[Clocked], out: &mut Vec<Finding>) {
    let mut by_clock: FxHashMap<&str, [Vec<&Clocked>; 2]> = FxHashMap::default();
    for c in clocked {
        match c.edge {
            Some(K::POSEDGE_KW) => by_clock.entry(&c.clock).or_default()[0].push(c),
            Some(K::NEGEDGE_KW) => by_clock.entry(&c.clock).or_default()[1].push(c),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for (clock, [rising, falling]) in by_clock {
        let (fewer, other, edge, other_edge) = if falling.len() <= rising.len() {
            (falling, rising, "falling", "rising")
        } else {
            (rising, falling, "rising", "falling")
        };
        for c in fewer {
            // Alternatives of an `if` or `case` generate never coexist.
            let with = |o: &&&Clocked| !names::exclusive(&c.procedure.node, &o.procedure.node);
            if let Some(o) = other.iter().find(with) {
                found.push(Finding::new(
                    extra_codes::MIXED_CLOCK_EDGES,
                    c.range,
                    format!(
                        "`{clock}` is used on its {edge} edge here and on its {other_edge} edge \
                         at line {}",
                        unit.ctx.line(o.range.start())
                    ),
                ));
            }
        }
    }
    found.sort_by_key(|f| f.range.start());
    out.append(&mut found);
}

/// A clock that a continuous assignment makes with logic.
fn gated_clocks(module: &Module, clocked: &[Clocked], out: &mut Vec<Finding>) {
    let mut reported = FxHashSet::default();
    for c in clocked {
        let Some(signal) = &c.signal else {
            continue;
        };
        let clock = module.source(signal);
        let Some((value, assign)) = module.assigned.get(clock) else {
            continue;
        };
        // A delay makes a clock generator of it.
        if !is_logic(value)
            || assign.children().any(|n| n.kind() == K::DELAY)
            || !reported.insert(clock)
        {
            continue;
        }
        out.push(Finding::new(
            extra_codes::GATED_CLOCK,
            trimmed_range(assign),
            format!(
                "clock `{clock}` is made by logic: a gated clock can glitch and skips the clock \
                 network; use a clock enable or a clock buffer"
            ),
        ));
    }
}

/// A clock read as a value: in logic, rather than in an event list, a
/// connection, a call or a copy.
fn clock_as_data(
    module: &Module,
    clocked: &[Clocked],
    procedures: &[Procedure],
    out: &mut Vec<Finding>,
) {
    let unit = module.unit;
    let clocks: FxHashSet<&str> = clocked.iter().filter_map(|c| c.signal.as_deref()).collect();
    // Blocks that model nothing synthesis builds: testbench code.
    let behavioral: Vec<TextRange> = (procedures.iter())
        .filter(|p| p.model == Model::Other)
        .map(|p| p.node.text_range())
        .collect();
    for u in unit.uses.iter().filter(|u| u.access.reads()) {
        if !clocks.contains(u.name.as_str())
            || !module.signal(&u.name, &u.node)
            || behavioral.iter().any(|b| b.contains_range(u.range))
        {
            continue;
        }
        let mut allowed = false;
        let mut below = u.node.clone();
        for above in u.node.ancestors().skip(1) {
            allowed = match above.kind() {
                K::EVENT_CONTROL | K::CONNECTION | K::ARG_LIST | K::WAIT_STMT => true,
                // A copy (`assign clk_o = clk;`), a delayed assignment, or
                // the logic of a gated clock, which is reported as one.
                K::ASSIGN_EXPR | K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN | K::DECLARATOR => {
                    let target = (above.first_child())
                        .filter(|t| t.kind() == K::NAME_REF)
                        .and_then(|t| scope::ref_name(&t));
                    below == u.node
                        || above.children().any(|n| n.kind() == K::DELAY)
                        || (above.parent())
                            .is_some_and(|p| p.children().any(|n| n.kind() == K::DELAY))
                        || target.is_some_and(|t| clocks.contains(ident(&t).as_str()))
                }
                _ => false,
            };
            if allowed || procedures::is_statement(above.kind()) || above == unit.node {
                break;
            }
            below = above;
        }
        if !allowed {
            out.push(Finding::new(
                extra_codes::CLOCK_AS_DATA,
                u.range,
                format!(
                    "clock `{}` is used as data: its value feeds logic instead of clocking \
                     registers",
                    u.name
                ),
            ));
        }
    }
}

/// An asynchronous reset that comes from logic, or from a register of
/// another clock.
fn reset_sources(module: &Module, clocked: &[Clocked], out: &mut Vec<Finding>) {
    let unit = module.unit;
    let mut reported = FxHashSet::default();
    for c in clocked {
        let clock = module.source(&c.clock);
        for (reset, range) in &c.resets {
            let name = module.source(reset);
            if !reported.insert((name, clock)) {
                continue;
            }
            if let Some((value, assign)) = module.assigned.get(name)
                && is_logic(value)
            {
                out.push(Finding::new(
                    extra_codes::RESET_SOURCE,
                    *range,
                    format!(
                        "asynchronous reset `{name}` comes from logic (line {}): a glitch resets \
                         the registers",
                        unit.ctx.line(assign.text_range().start())
                    ),
                ));
            } else if let Some(other) = module.domain(name).filter(|other| *other != clock) {
                out.push(Finding::new(
                    extra_codes::RESET_SOURCE,
                    *range,
                    format!(
                        "asynchronous reset `{name}` is registered on `{other}` but resets \
                         registers clocked by `{clock}`: its release needs a reset synchronizer \
                         in that domain"
                    ),
                ));
            }
        }
    }
}

/// The assignment a read is the whole value of, or an element of the
/// concatenation that is: `q <= d;`, `q <= {q[0], d};`. The second value
/// tells the first form.
fn copied_by(read: &SyntaxNode) -> Option<(SyntaxNode, bool)> {
    let mut below = read.clone();
    for above in read.ancestors().skip(1) {
        match above.kind() {
            K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN => {
                let value = above.first_child().as_ref() != Some(&below);
                return value.then(|| (above, below == *read));
            }
            K::CONCAT_EXPR | K::PAREN_EXPR => {}
            K::INDEX_EXPR | K::FIELD_EXPR if above.first_child().as_ref() == Some(&below) => {}
            _ => return None,
        }
        below = above;
    }
    None
}

/// Signals registered on one clock and read in a block of another.
fn crossings(
    module: &Module,
    clocked: &[Clocked],
    crossing: bool,
    multi_bit: bool,
    out: &mut Vec<Finding>,
) {
    let unit = module.unit;
    for c in clocked {
        let clock = module.source(&c.clock);
        let mut reported = FxHashSet::default();
        for u in reads_in(&unit.uses, c.body.text_range()) {
            let Some(from) = module.domain(&u.name).filter(|from| *from != clock) else {
                continue;
            };
            if c.resets.iter().any(|(reset, _)| *reset == u.name)
                || !module.signal(&u.name, &u.node)
            {
                continue;
            }
            match copied_by(&u.node) {
                // The first register of a synchronizer, which one bit
                // goes through safely.
                Some((assign, whole)) => {
                    let wide = || {
                        width::constant_width(unit, &u.node).is_some_and(|bits| bits > 1)
                            && !u.name.to_ascii_lowercase().contains("gray")
                    };
                    if multi_bit && whole && wide() {
                        out.push(Finding::new(
                            extra_codes::MULTI_BIT_SYNCHRONIZER,
                            trimmed_range(&assign),
                            format!(
                                "the bits of `{}` cross from `{from}` to `{clock}` through one \
                                 register each: they can arrive in different cycles; use a \
                                 handshake, a FIFO or a Gray code",
                                u.name
                            ),
                        ));
                    }
                }
                None if crossing && reported.insert(u.name.as_str()) => {
                    out.push(Finding::new(
                        codes::CLOCK_DOMAIN_CROSSING,
                        u.range,
                        format!(
                            "`{}` is registered on `{from}` but used here on `{clock}` without a \
                             synchronizer",
                            u.name
                        ),
                    ));
                }
                None => {}
            }
        }
    }
}

/// Signals that are not ports assigned `z`.
fn internal_tristates(module: &Module, procedures: &[Procedure], out: &mut Vec<Finding>) {
    let unit = module.unit;
    let mut report = |name: &str, range: TextRange| {
        let internal = (unit.scope.named(name))
            .all(|d| !matches!(d.kind, Kind::Port(_) | Kind::HeaderPort) && d.is_static())
            && unit.scope.by_name.contains_key(name);
        if internal {
            out.push(Finding::new(
                extra_codes::INTERNAL_TRISTATE,
                range,
                format!(
                    "internal signal `{name}` is assigned `z`: only pins have tri-state drivers, \
                     so synthesis turns this into logic or rejects it"
                ),
            ));
        }
    };
    let mut found: Vec<(&String, &(SyntaxNode, SyntaxNode))> = (module.assigned.iter())
        .filter(|(_, (value, _))| drives_z(value))
        .collect();
    found.sort_by_key(|(_, (_, assign))| assign.text_range().start());
    for (name, (_, assign)) in found {
        report(name, trimmed_range(assign));
    }
    for procedure in procedures.iter().filter(|p| p.model != Model::Other) {
        let Some(body) = &procedure.body else {
            continue;
        };
        for site in unit.sites_in(body.text_range()) {
            if !value_of(site).is_some_and(|v| drives_z(&v)) {
                continue;
            }
            for (target, _) in procedures::assignment_targets(site) {
                if let Some(name) = scope::ref_name(&target) {
                    report(&ident(&name), trimmed_range(site));
                }
            }
        }
    }
}

/// Whether a read is of the whole signal: not `a[0]` or `a.b`.
fn whole(read: &Use) -> bool {
    !read.node.parent().is_some_and(|p| {
        matches!(p.kind(), K::INDEX_EXPR | K::FIELD_EXPR)
            && p.first_child().as_ref() == Some(&read.node)
    })
}

/// Whether a statement is in an `if` or `case` generate, whose
/// alternatives never coexist.
fn conditional(node: &SyntaxNode) -> bool {
    node.ancestors()
        .any(|a| matches!(a.kind(), K::GENERATE_IF | K::GENERATE_CASE))
}

/// The names a value reads, each with where.
type Reads<'u> = Vec<(&'u str, TextSize)>;

/// What feeds each signal, and the first assignment that makes it.
#[derive(Default)]
struct Feeds<'u>(FxHashMap<&'u str, (TextRange, Vec<&'u str>)>);

impl<'u> Feeds<'u> {
    fn add(&mut self, target: &'u str, at: TextRange, from: impl Iterator<Item = &'u str>) {
        let entry = self.0.entry(target).or_insert((at, Vec::new()));
        if at.start() < entry.0.start() {
            entry.0 = at;
        }
        entry.1.extend(from.filter(|source| *source != target));
    }
}

/// Signals that depend on themselves through continuous assignments and
/// combinational blocks.
fn combinational_loops<'u>(
    module: &Module<'u, '_>,
    procedures: &[Procedure],
    out: &mut Vec<Finding>,
) {
    let unit: &'u Unit = module.unit;
    // The whole signals read in `range`, and where.
    let reads = |range: TextRange| {
        reads_in(&unit.uses, range)
            .filter(|u| whole(u) && module.signal(&u.name, &u.node))
            .map(|u| (u.name.as_str(), u.range.start()))
    };
    // The name as the scope keeps it.
    let declared = |name: &str| (unit.scope.by_name.get_key_value(name)).map(|(n, _)| n.as_str());
    let mut feeds = Feeds::default();
    for (name, (value, assign)) in &module.assigned {
        // A delay makes a clock generator: `assign #5 clk = ~clk;`.
        if conditional(assign) || assign.children().any(|n| n.kind() == K::DELAY) {
            continue;
        }
        let signal = (unit.decl(name)).is_some_and(|d| d.is_signal() && d.is_static());
        if let Some(name) = declared(name).filter(|_| signal) {
            let sources = reads(value.text_range()).map(|(source, _)| source);
            feeds.add(name, trimmed_range(assign), sources);
        }
    }
    for procedure in procedures {
        let (Model::Combinational { .. }, Some(body)) = (procedure.model, &procedure.body) else {
            continue;
        };
        if conditional(&procedure.node) {
            continue;
        }
        // The assignments of the block to whole signals, each with what
        // its value and the conditions it is under read.
        let mut assigned: Vec<(&str, TextRange, Reads)> = Vec::new();
        let mut by_target: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        for site in unit.sites_in(body.text_range()) {
            let Some(value) = value_of(site) else {
                continue;
            };
            for (target, written_whole) in procedures::assignment_targets(site) {
                let name = scope::ref_name(&target).map(|t| ident(&t));
                let Some(name) = name.as_deref().and_then(declared) else {
                    continue;
                };
                if !written_whole || !module.signal(name, &target) {
                    continue;
                }
                let mut read: Reads = reads(value.text_range()).collect();
                for above in site.ancestors().take_while(|a| a != body) {
                    let condition = match above.kind() {
                        K::IF_STMT => procedures::if_parts(&above).map(|(c, ..)| c),
                        K::CASE_STMT => procedures::case_selector(&above),
                        _ => None,
                    };
                    read.extend(condition.iter().flat_map(|c| reads(c.text_range())));
                }
                by_target.entry(name).or_default().push(assigned.len());
                assigned.push((name, trimmed_range(site), read));
            }
        }
        // A signal the block assigns is an intermediate value in it: what
        // reads it depends on what the assignments before the read made
        // it from. The walk back is bounded.
        let written: FxHashSet<&str> = (unit.uses.iter())
            .filter(|u| body.text_range().contains_range(u.range) && u.access.writes())
            .map(|u| u.name.as_str())
            .collect();
        for (index, (target, at, _)) in assigned.iter().enumerate() {
            let mut outside = Vec::new();
            let mut seen: FxHashSet<usize> = FxHashSet::default();
            let mut pending = vec![index];
            while let Some(assignment) = pending.pop() {
                for (source, read_at) in &assigned[assignment].2 {
                    if !written.contains(source) {
                        outside.push(*source);
                        continue;
                    }
                    for earlier in by_target.get(source).into_iter().flatten() {
                        let made = assigned[*earlier].1.start();
                        // Not one of another branch of the `if` or
                        // `case` the read is in: only one of them runs.
                        let before = made < *read_at && {
                            let both = body.covering_element(TextRange::new(made, *read_at));
                            !matches!(both.kind(), K::IF_STMT | K::CASE_STMT)
                        };
                        if before && seen.len() < 256 && seen.insert(*earlier) {
                            pending.push(*earlier);
                        }
                    }
                }
            }
            feeds.add(target, *at, outside.into_iter());
        }
    }
    // A depth-first walk from each signal, in the order of the
    // assignments: a signal met again on the way closes a loop.
    let feeds = feeds.0;
    let mut order: Vec<&str> = feeds.keys().copied().collect();
    order.sort_by_key(|name| feeds[name].0.start());
    let mut done: FxHashSet<&str> = FxHashSet::default();
    for start in order {
        if done.contains(start) {
            continue;
        }
        let mut path: Vec<(&str, usize)> = vec![(start, 0)];
        while let Some((name, next)) = path.last_mut() {
            let name = *name;
            let source = feeds.get(name).and_then(|(_, sources)| sources.get(*next));
            *next += 1;
            let Some(source) = source.copied() else {
                done.insert(name);
                path.pop();
                continue;
            };
            let Some(first) = path.iter().position(|(n, _)| *n == source) else {
                if !done.contains(source) {
                    path.push((source, 0));
                }
                continue;
            };
            // `path` goes from a signal to what feeds it: the loop is told
            // the way the values go, from its first assignment.
            let mut cycle: Vec<&str> = path[first..].iter().rev().map(|(n, _)| *n).collect();
            let earliest = (0..cycle.len())
                .min_by_key(|i| feeds[cycle[*i]].0.start())
                .unwrap_or(0);
            cycle.rotate_left(earliest);
            let mut names: Vec<String> = cycle.iter().map(|n| format!("`{n}`")).collect();
            names.push(names[0].clone());
            out.push(Finding::new(
                codes::COMBINATIONAL_LOOP,
                feeds[cycle[0]].0,
                format!(
                    "combinational loop with no register on the way: {}",
                    names.join(" -> ")
                ),
            ));
            // One finding for a loop: its signals are not walked again.
            done.extend(path.drain(..).map(|(n, _)| n));
        }
    }
}
