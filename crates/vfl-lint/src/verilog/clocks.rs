//! Clocks and what they register: clock domains crossed without a
//! synchronizer, clocks made by logic or read as data, both edges of a
//! clock, resets that come from logic or from another domain, internal
//! tri-states, and loops of combinational logic.
//!
//! All of it is by name within one module: which clock registers a
//! signal, and which signals a continuous assignment or a combinational
//! block makes a signal from. Whole signals are followed (`a`, not
//! `a.b`), and for loops also the bits selected with a constant (`a[0]`),
//! so that the bits of a vector are not taken for one another, and a
//! module where a macro may declare or drive anything is left alone.

use rustc_hash::{FxHashMap, FxHashSet};
use vfl_sema::{codes, extra_codes};
use vfl_verilog_syntax::{SyntaxKind as K, SyntaxNode, SyntaxToken, TextRange};

use super::procedures::{self, Model, Procedure};
use super::scope::{self, Kind, ident, tokens};
use super::{Unit, names, reads_in, trimmed_range, uses_in, width};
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
    let clock_of: FxHashMap<*const Procedure, &str> = (clocked.iter())
        .rev()
        .map(|c| (std::ptr::from_ref(c.procedure), c.clock.as_str()))
        .collect();
    for procedure in procedures.iter().filter(|p| p.model == Model::Clocked) {
        let Some(body) = &procedure.body else {
            continue;
        };
        let clock = clock_of
            .get(&std::ptr::from_ref(procedure))
            .copied()
            .unwrap_or("");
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

/// Whether a statement is in an `if` or `case` generate, whose
/// alternatives never coexist.
fn conditional(node: &SyntaxNode) -> bool {
    node.ancestors()
        .any(|a| matches!(a.kind(), K::GENERATE_IF | K::GENERATE_CASE))
}

/// What a reference reads or writes of a signal: all of it (`a`), or one
/// bit or element (`a[3]`). `None` for anything else (`a[i]`, `a[7:4]`,
/// `a[1][2]`, `a.b`), which is not followed: which bits of a value go to
/// which bits of a part select is not known.
fn selected(unit: &Unit, name: &SyntaxNode) -> Option<Option<i64>> {
    let select = |n: &SyntaxNode| {
        n.parent().filter(|p| {
            matches!(p.kind(), K::INDEX_EXPR | K::FIELD_EXPR) && p.first_child().as_ref() == Some(n)
        })
    };
    let Some(index) = select(name) else {
        return Some(None);
    };
    let colon = |t: SyntaxToken| matches!(t.kind(), K::COLON | K::PLUS_COLON | K::MINUS_COLON);
    if index.kind() != K::INDEX_EXPR || select(&index).is_some() || tokens(&index).any(colon) {
        return None;
    }
    let bit = width::constant(unit, &index.children().nth(1)?, 0)?.as_constant()?;
    Some(Some(bit))
}

/// What feeds what: a graph whose nodes are the signals, the bits of them
/// that are assigned or read alone, and the values the blocks make on the
/// way from one to another.
#[derive(Default)]
struct Feeds<'u> {
    ids: FxHashMap<(&'u str, Option<i64>), usize>,
    /// The signal or bit of a node; `None` for a value on the way.
    names: Vec<Option<(&'u str, Option<i64>)>>,
    /// The first assignment of a signal or bit.
    at: Vec<Option<TextRange>>,
    /// The nodes each node is made from.
    from: Vec<Vec<usize>>,
    /// The node of what is assigned to each signal as a whole.
    whole: FxHashMap<&'u str, usize>,
}

impl<'u> Feeds<'u> {
    /// A value made from `from` on the way from a signal to another.
    fn value(&mut self, from: Vec<usize>) -> usize {
        self.names.push(None);
        self.at.push(None);
        self.from.push(from);
        self.from.len() - 1
    }

    /// The node of a signal, or of one bit of it.
    fn node(&mut self, name: &'u str, bit: Option<i64>) -> usize {
        if let Some(id) = self.ids.get(&(name, bit)) {
            return *id;
        }
        let id = self.value(Vec::new());
        self.names[id] = Some((name, bit));
        self.ids.insert((name, bit), id);
        id
    }

    /// An assignment at `at` of the value `from` to a signal or to one
    /// bit of it. A bit is not made from what the signal is assigned as a
    /// whole: `assign y = {x[0], a}; assign x = y;` is no loop.
    fn drive(&mut self, name: &'u str, bit: Option<i64>, at: TextRange, from: usize) {
        let signal = self.node(name, None);
        let target = match bit {
            Some(_) => self.node(name, bit),
            None => match self.whole.get(name) {
                Some(whole) => *whole,
                None => {
                    let whole = self.value(Vec::new());
                    self.whole.insert(name, whole);
                    self.from[signal].push(whole);
                    whole
                }
            },
        };
        if bit.is_some() && self.at[target].is_none() {
            self.from[signal].push(target);
        }
        self.from[target].push(from);
        for node in [signal, target] {
            if self.at[node].is_none_or(|first| at.start() < first.start()) {
                self.at[node] = Some(at);
            }
        }
    }
}

/// What a combinational block has assigned of a signal where the walk
/// through it is: all of it, one bit, or (`Seen`) what a read of all of
/// it sees, which is all of it and the bits assigned since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Slot {
    Whole,
    Seen,
    Bit(i64),
}

type Key<'u> = (&'u str, Slot);

/// The node of a value a block assigned, and for a bit the value of the
/// whole signal when it was assigned: an assignment to the whole signal
/// since replaces the bit.
type Made = (usize, Option<usize>);

/// The walk through a combinational block. A signal the block assigns is
/// an intermediate value in it: a read after the assignment is of the
/// value assigned, not of the signal, so `x = a; x = x ^ b;` is no loop.
struct Block<'f, 'm, 'u, 'a> {
    module: &'m Module<'u, 'a>,
    feeds: &'f mut Feeds<'u>,
    /// The signals the block writes, wholly or not.
    written: FxHashSet<&'u str>,
    /// The value of each signal and bit where the walk is.
    current: FxHashMap<Key<'u>, Made>,
    /// What `current` had before each change, to leave a branch.
    log: Vec<(Key<'u>, Option<Made>)>,
    /// The first assignment to each signal and bit.
    first: FxHashMap<Key<'u>, TextRange>,
}

impl<'u> Block<'_, '_, 'u, '_> {
    fn declared(&self, name: &str) -> Option<&'u str> {
        let unit: &'u Unit = self.module.unit;
        (unit.scope.by_name.get_key_value(name)).map(|(n, _)| n.as_str())
    }

    fn whole(&self, name: &'u str) -> Option<usize> {
        self.current.get(&(name, Slot::Whole)).map(|v| v.0)
    }

    fn set(&mut self, key: Key<'u>, value: usize) {
        let whole = matches!(key.1, Slot::Bit(_))
            .then(|| self.whole(key.0))
            .flatten();
        let old = self.current.insert(key, (value, whole));
        self.log.push((key, old));
    }

    /// The node a read of a signal or bit is of, if it is followed.
    fn read(&mut self, name: &'u str, bit: Option<i64>) -> Option<usize> {
        let slot = bit.map_or(Slot::Seen, Slot::Bit);
        match self.current.get(&(name, slot)) {
            Some((value, whole)) if bit.is_none() || *whole == self.whole(name) => Some(*value),
            // Assigned in part, in another branch or later: the value of
            // an earlier run of the block, which a latch keeps.
            _ if self.written.contains(name) => None,
            _ => Some(self.feeds.node(name, bit)),
        }
    }

    /// The nodes of what the code in `range` reads.
    fn reads(&mut self, range: TextRange, out: &mut Vec<usize>) {
        let unit: &'u Unit = self.module.unit;
        for u in reads_in(&unit.uses, range) {
            if self.module.signal(&u.name, &u.node)
                && let Some(bit) = selected(unit, &u.node)
                && let Some(node) = self.read(&u.name, bit)
            {
                out.push(node);
            }
        }
    }

    /// A value made from what the code in `range` reads and from
    /// `condition`, the conditions it is under.
    fn value(&mut self, range: TextRange, condition: Option<usize>) -> Vec<usize> {
        let mut from: Vec<usize> = condition.into_iter().collect();
        self.reads(range, &mut from);
        from
    }

    fn walk(&mut self, statement: &SyntaxNode, condition: Option<usize>) {
        match statement.kind() {
            K::IF_STMT => {
                // `if ... else if ...` is one choice among its branches.
                let mut branches = Vec::new();
                let mut condition = condition;
                let mut node = statement.clone();
                while let Some((tested, then, otherwise)) = procedures::if_parts(&node) {
                    let from = self.value(tested.text_range(), condition);
                    condition = Some(self.feeds.value(from));
                    branches.push((then, condition));
                    match otherwise {
                        Some(next) if next.kind() == K::IF_STMT => node = next,
                        last => {
                            branches.push((last, condition));
                            break;
                        }
                    }
                }
                self.branches(branches);
            }
            K::CASE_STMT => {
                let mut from: Vec<usize> = condition.into_iter().collect();
                let mut statements = Vec::new();
                for part in statement.children().filter(|n| n.kind() != K::LABEL) {
                    if part.kind() != K::CASE_ITEM {
                        self.reads(part.text_range(), &mut from);
                        continue;
                    }
                    let (labels, statement) = procedures::case_item(&part);
                    for label in labels {
                        self.reads(label.text_range(), &mut from);
                    }
                    statements.push(statement);
                }
                if !procedures::has_default(statement) {
                    statements.push(None);
                }
                let condition = Some(self.feeds.value(from));
                self.branches(statements.into_iter().map(|s| (s, condition)).collect());
            }
            K::BLOCKING_ASSIGN | K::NONBLOCKING_ASSIGN | K::COMPOUND_ASSIGN => {
                let Some(value) = value_of(statement) else {
                    return;
                };
                let mut from = self.value(value.text_range(), condition);
                let unit: &'u Unit = self.module.unit;
                let mut targets = Vec::new();
                for (target, _) in procedures::assignment_targets(statement) {
                    let name = scope::ref_name(&target).map(|t| ident(&t));
                    if let Some(name) = name.and_then(|n| self.declared(&n))
                        && self.module.signal(name, &target)
                        && let Some(bit) = selected(unit, &target)
                    {
                        // `x ^= a` reads `x`.
                        if statement.kind() == K::COMPOUND_ASSIGN {
                            from.extend(self.read(name, bit));
                        }
                        targets.push((name, bit));
                    }
                }
                let value = self.feeds.value(from);
                let at = trimmed_range(statement);
                for (name, bit) in targets {
                    let slot = bit.map_or(Slot::Whole, Slot::Bit);
                    self.first.entry((name, slot)).or_insert(at);
                    self.set((name, slot), value);
                    // The other bits of a signal assigned bit by bit are
                    // what something else makes them.
                    let seen = match (bit, self.current.get(&(name, Slot::Seen))) {
                        (Some(_), Some((seen, _))) => self.feeds.value(vec![*seen, value]),
                        (Some(_), None) => {
                            let signal = self.feeds.node(name, None);
                            self.feeds.value(vec![signal, value])
                        }
                        (None, _) => value,
                    };
                    self.set((name, Slot::Seen), seen);
                }
            }
            // A loop is walked once: what it reads of an earlier turn is
            // the value of an earlier run of the block.
            _ => {
                for child in statement.children() {
                    if procedures::is_statement(child.kind()) {
                        self.walk(&child, condition);
                    }
                }
            }
        }
    }

    /// Walks branches of which one runs, each from what `current` is
    /// now, and leaves in `current` what they make together.
    fn branches(&mut self, branches: Vec<(Option<SyntaxNode>, Option<usize>)>) {
        let mark = self.log.len();
        let mut made: FxHashMap<Key<'u>, Vec<usize>> = FxHashMap::default();
        for (statement, condition) in &branches {
            if let Some(statement) = statement {
                self.walk(statement, *condition);
            }
            let mut changed: Vec<Key<'u>> = self.log[mark..].iter().map(|(key, _)| *key).collect();
            changed.sort_unstable();
            changed.dedup();
            for key in changed {
                let (value, whole) = self.current[&key];
                // A bit the branch then assigned over is gone.
                if !matches!(key.1, Slot::Bit(_)) || whole == self.whole(key.0) {
                    made.entry(key).or_default().push(value);
                }
            }
            for (key, old) in self.log.drain(mark..).rev() {
                match old {
                    Some(old) => self.current.insert(key, old),
                    None => self.current.remove(&key),
                };
            }
        }
        // The bits last: each is of the whole signal the branches leave.
        let mut made: Vec<(Key<'u>, Vec<usize>)> = made.into_iter().collect();
        made.sort_unstable_by_key(|(key, _)| (key.1, key.0));
        for (key, mut values) in made {
            // A branch that does not assign it leaves it as it was.
            if values.len() < branches.len()
                && let Some((before, _)) = self.current.get(&key)
            {
                values.push(*before);
            }
            let value = match values.as_slice() {
                [only] => *only,
                _ => self.feeds.value(values),
            };
            self.set(key, value);
        }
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
    let mut feeds = Feeds::default();
    let mut block = Block {
        module,
        feeds: &mut feeds,
        written: FxHashSet::default(),
        current: FxHashMap::default(),
        log: Vec::new(),
        first: FxHashMap::default(),
    };
    // What a continuous assignment or the declaration of a net gives.
    let assign = |block: &mut Block<'_, '_, 'u, '_>,
                  targets: &[(&'u str, Option<i64>)],
                  value: &SyntaxNode,
                  assign: &SyntaxNode| {
        // A delay makes a clock generator: `assign #5 clk = ~clk;`.
        if conditional(assign) || assign.children().any(|n| n.kind() == K::DELAY) {
            return;
        }
        let from = block.value(value.text_range(), None);
        let from = block.feeds.value(from);
        for (name, bit) in targets {
            if (unit.decl(name)).is_some_and(|d| d.is_signal() && d.is_static()) {
                (block.feeds).drive(name, *bit, trimmed_range(assign), from);
            }
        }
    };
    // `assign a = b;`, `assign {a, b[0]} = c;`.
    for expr in &unit.sites {
        let mut parts = expr.children();
        let (K::ASSIGN_EXPR, Some(target), Some(value), Some(parent)) =
            (expr.kind(), parts.next(), parts.next(), expr.parent())
        else {
            continue;
        };
        if parent.kind() != K::CONTINUOUS_ASSIGN {
            continue;
        }
        let mut written = Vec::new();
        scope::targets(&target, &mut written);
        let targets: Vec<(&str, Option<i64>)> = (written.iter())
            .filter_map(|(target, _)| {
                let name = block.declared(&ident(&scope::ref_name(target)?))?;
                Some((name, selected(unit, target)?))
            })
            .collect();
        assign(&mut block, &targets, &value, &parent);
    }
    // `wire a = b;`.
    for decl in &unit.scope.decls {
        if decl.kind == Kind::Net
            && decl.init
            && let Some(value) = decl.node.children().find(|n| n.kind() != K::NAME)
        {
            let net = decl.node.parent().unwrap_or_else(|| decl.node.clone());
            assign(&mut block, &[(decl.name.as_str(), None)], &value, &net);
        }
    }
    for procedure in procedures {
        let (Model::Combinational { .. }, Some(body)) = (procedure.model, &procedure.body) else {
            continue;
        };
        if conditional(&procedure.node) {
            continue;
        }
        block.written = uses_in(&unit.uses, body.text_range())
            .filter(|u| u.access.writes())
            .map(|u| u.name.as_str())
            .collect();
        block.walk(body, None);
        let mut made: Vec<(Key<'u>, Made)> = block
            .current
            .iter()
            .map(|(key, value)| (*key, *value))
            .collect();
        made.sort_unstable_by_key(|(key, _)| *key);
        for ((name, slot), (value, whole)) in made {
            let bit = match slot {
                Slot::Whole => None,
                // Not a bit the block then assigned over.
                Slot::Bit(bit) if whole == block.whole(name) => Some(bit),
                _ => continue,
            };
            (block.feeds).drive(name, bit, block.first[&(name, slot)], value);
        }
        block.current.clear();
        block.log.clear();
        block.first.clear();
    }
    // A depth-first walk from each signal, in the order of the
    // assignments: a node met again on the way closes a loop.
    let mut order: Vec<usize> = (0..feeds.from.len())
        .filter(|node| feeds.at[*node].is_some())
        .collect();
    order.sort_by_key(|node| feeds.at[*node].map(|at| at.start()));
    // Whether each node is new, on the way or done.
    let mut state = vec![0u8; feeds.from.len()];
    for start in order {
        if state[start] != 0 {
            continue;
        }
        state[start] = 1;
        let mut path: Vec<(usize, usize)> = vec![(start, 0)];
        while let Some((node, next)) = path.last_mut() {
            let node = *node;
            let Some(source) = feeds.from[node].get(*next).copied() else {
                state[node] = 2;
                path.pop();
                continue;
            };
            *next += 1;
            match state[source] {
                0 => {
                    state[source] = 1;
                    path.push((source, 0));
                    continue;
                }
                // On the way: a loop.
                1 => {}
                _ => continue,
            }
            let first = path.iter().rposition(|(n, _)| *n == source).unwrap_or(0);
            // `path` goes from a signal to what feeds it: the loop is told
            // the way the values go, from its first assignment.
            let mut cycle: Vec<usize> = (path[first..].iter().rev())
                .map(|(n, _)| *n)
                .filter(|n| feeds.names[*n].is_some())
                .collect();
            let earliest = (0..cycle.len())
                .filter(|i| feeds.at[cycle[*i]].is_some())
                .min_by_key(|i| feeds.at[cycle[*i]].map(|at| at.start()));
            // One finding for a loop: its signals are not walked again.
            for (n, _) in path.drain(..) {
                state[n] = 2;
            }
            let Some(earliest) = earliest else {
                continue;
            };
            cycle.rotate_left(earliest);
            let mut names: Vec<String> = (cycle.iter())
                .filter_map(|n| feeds.names[*n])
                .map(|(name, bit)| match bit {
                    Some(bit) => format!("`{name}[{bit}]`"),
                    None => format!("`{name}`"),
                })
                .collect();
            names.push(names[0].clone());
            if let Some(at) = feeds.at[cycle[0]] {
                out.push(Finding::new(
                    codes::COMBINATIONAL_LOOP,
                    at,
                    format!(
                        "combinational loop with no register on the way: {}",
                        names.join(" -> ")
                    ),
                ));
            }
        }
    }
}
