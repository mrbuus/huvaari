//! The CDCL search engine.
//!
//! Clauses live in one flat `Vec<u32>`; a clause reference is an index into it.
//! Layout: `[length, flags | used | lbd, proof id, literal, literal, ...]`.

use super::order::{Heap, Queue};
use super::proof::ProofSink;
use super::Lit;
use crate::rng::Rng;
use std::time::Instant;

type CRef = u32;
const HDR: usize = 3;
const NO_REASON: CRef = u32::MAX;
const BIN: u32 = 1 << 31;

const LEARNT: u32 = 1 << 31;
const DEAD: u32 = 1 << 30;
const VIVIFIED: u32 = 1 << 29;
const USED_SHIFT: u32 = 26;
const USED_MASK: u32 = 3 << USED_SHIFT;
const LBD_MASK: u32 = (1 << USED_SHIFT) - 1;

/// Learnt clauses with at most this LBD are never thrown away.
const TIER1: u32 = 2;
/// Clauses up to this LBD survive two reductions without being used.
const TIER2: u32 = 6;

#[derive(Clone, Copy)]
struct Watch {
    cref: u32,
    blocker: Lit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Sat,
    Unsat,
    /// A limit was reached first.
    Unknown,
}

/// When to give up. The default is never.
#[derive(Clone, Copy, Default, Debug)]
pub struct Limits {
    pub conflicts: Option<u64>,
    pub deadline: Option<Instant>,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Stats {
    pub conflicts: u64,
    pub decisions: u64,
    pub propagations: u64,
    pub restarts: u64,
    pub reductions: u64,
    pub learnt_literals: u64,
    pub minimised_literals: u64,
    pub vivified: u64,
}

struct Ema {
    value: f64,
    alpha: f64,
    bias: f64,
}

impl Ema {
    fn new(alpha: f64) -> Ema {
        Ema { value: 0.0, alpha, bias: 1.0 }
    }
    fn update(&mut self, x: f64) {
        self.value += self.alpha * (x - self.value);
        self.bias *= 1.0 - self.alpha;
    }
    /// Bias-corrected, so early values are not dragged towards zero.
    fn get(&self) -> f64 {
        if self.bias >= 1.0 {
            0.0
        } else {
            self.value / (1.0 - self.bias)
        }
    }
}

pub struct Solver {
    arena: Vec<u32>,
    wasted: usize,
    watches: Vec<Vec<Watch>>,
    originals: Vec<CRef>,
    learnts: Vec<CRef>,

    /// Per literal: 1 true, -1 false, 0 unassigned.
    vals: Vec<i8>,
    level: Vec<u32>,
    reason: Vec<CRef>,
    trail_pos: Vec<u32>,
    /// Proof id of the unit clause of a variable fixed at level 0.
    unit_id: Vec<u32>,
    trail: Vec<Lit>,
    lims: Vec<usize>,
    qhead: usize,

    heap: Heap,
    queue: Queue,
    stable: bool,
    phase: Vec<bool>,
    initial_phase: Vec<bool>,
    target: Vec<i8>,
    target_len: usize,
    best: Vec<i8>,
    best_len: usize,

    seen: Vec<bool>,
    learnt: Vec<Lit>,
    analyzed: Vec<Lit>,
    stack: Vec<Lit>,
    to_clear: Vec<u32>,
    level_stamp: Vec<u64>,
    stamp: u64,

    ema_fast: Ema,
    ema_slow: Ema,
    rng: Rng,

    ok: bool,
    next_id: u32,
    proof: Option<Box<dyn ProofSink>>,
    model: Vec<bool>,
    core: Vec<Lit>,
    assumptions: Vec<Lit>,
    simplified_at: usize,
    next_reduce: u64,
    reduce_count: u64,
    viv_props: u64,
    stats: Stats,
}

impl Default for Solver {
    fn default() -> Self {
        Solver::new()
    }
}

impl Solver {
    pub fn new() -> Solver {
        Solver {
            arena: vec![],
            wasted: 0,
            watches: vec![],
            originals: vec![],
            learnts: vec![],
            vals: vec![],
            level: vec![],
            reason: vec![],
            trail_pos: vec![],
            unit_id: vec![],
            trail: vec![],
            lims: vec![],
            qhead: 0,
            heap: Heap::new(),
            queue: Queue::new(),
            stable: false,
            phase: vec![],
            initial_phase: vec![],
            target: vec![],
            target_len: 0,
            best: vec![],
            best_len: 0,
            seen: vec![],
            learnt: vec![],
            analyzed: vec![],
            stack: vec![],
            to_clear: vec![],
            level_stamp: vec![0],
            stamp: 0,
            ema_fast: Ema::new(0.03),
            ema_slow: Ema::new(1.0 / 8192.0),
            rng: Rng::new(0),
            ok: true,
            next_id: 1,
            proof: None,
            model: vec![],
            core: vec![],
            assumptions: vec![],
            simplified_at: 0,
            next_reduce: 300,
            reduce_count: 0,
            viv_props: 0,
            stats: Stats::default(),
        }
    }

    /// Attach a proof sink. Must be called before the first clause is added;
    /// input clauses are numbered 1, 2, ... in the order they arrive.
    /// `originals` must be the number of clauses that will be added.
    pub fn set_proof(&mut self, sink: Box<dyn ProofSink>, originals: u32) {
        assert!(self.next_id == 1, "attach the proof before adding clauses");
        self.proof = Some(sink);
        self.next_id = originals + 1;
    }

    pub fn take_proof(&mut self) -> Option<Box<dyn ProofSink>> {
        self.proof.take()
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn num_vars(&self) -> usize {
        self.level.len()
    }

    pub fn new_var(&mut self) -> u32 {
        let v = self.level.len() as u32;
        self.vals.extend([0, 0]);
        self.watches.push(vec![]);
        self.watches.push(vec![]);
        self.level.push(0);
        self.reason.push(NO_REASON);
        self.trail_pos.push(0);
        self.unit_id.push(0);
        self.phase.push(true);
        self.initial_phase.push(true);
        self.target.push(0);
        self.best.push(0);
        self.seen.push(false);
        self.level_stamp.push(0);
        self.heap.add_var();
        self.queue.add_var();
        v
    }

    /// The value tried first for a variable.
    pub fn set_phase(&mut self, var: u32, value: bool) {
        self.phase[var as usize] = value;
        self.initial_phase[var as usize] = value;
    }

    /// The value of a literal in the last model.
    pub fn model_value(&self, l: Lit) -> bool {
        self.model[l.var()] == l.is_pos()
    }

    pub fn model(&self) -> &[bool] {
        &self.model
    }

    /// After `Unsat` under assumptions: a subset of the assumptions that
    /// cannot all hold. Empty when the formula itself is unsatisfiable.
    pub fn core(&self) -> &[Lit] {
        &self.core
    }

    // ------------------------------------------------------------- clauses

    fn len(&self, c: CRef) -> usize {
        self.arena[c as usize] as usize
    }

    fn meta(&self, c: CRef) -> u32 {
        self.arena[c as usize + 1]
    }

    fn id(&self, c: CRef) -> u32 {
        self.arena[c as usize + 2]
    }

    fn lbd(&self, c: CRef) -> u32 {
        self.meta(c) & LBD_MASK
    }

    fn lit(&self, c: CRef, i: usize) -> Lit {
        Lit(self.arena[c as usize + HDR + i])
    }

    fn lits(&self, c: CRef) -> Vec<Lit> {
        (0..self.len(c)).map(|i| self.lit(c, i)).collect()
    }

    fn val(&self, l: Lit) -> i8 {
        self.vals[l.code()]
    }

    fn decision_level(&self) -> usize {
        self.lims.len()
    }

    fn alloc(&mut self, lits: &[Lit], learnt: bool, lbd: u32, id: u32) -> CRef {
        debug_assert!(lits.len() >= 2);
        assert!(self.arena.len() + HDR + lits.len() < BIN as usize, "clause memory exhausted");
        let c = self.arena.len() as CRef;
        self.arena.push(lits.len() as u32);
        self.arena.push(lbd.min(LBD_MASK) | if learnt { LEARNT } else { 0 });
        self.arena.push(id);
        self.arena.extend(lits.iter().map(|l| l.0));
        let tag = if lits.len() == 2 { c | BIN } else { c };
        self.watches[(lits[0]).code()].push(Watch { cref: tag, blocker: lits[1] });
        self.watches[(lits[1]).code()].push(Watch { cref: tag, blocker: lits[0] });
        if learnt {
            self.learnts.push(c);
        } else {
            self.originals.push(c);
        }
        c
    }

    /// Mark a clause as deleted. Its watches go away in `collect_garbage`.
    fn kill(&mut self, c: CRef) {
        if self.proof.is_some() {
            let (id, lits) = (self.id(c), self.lits(c));
            if let Some(p) = &mut self.proof {
                p.delete(id, &lits);
            }
        }
        self.wasted += HDR + self.len(c);
        self.arena[c as usize + 1] |= DEAD;
    }

    /// Delete a clause at once, watches included, so that it can no longer
    /// take part in propagation (a proof may not refer to deleted clauses).
    fn remove(&mut self, c: CRef) {
        for i in 0..2 {
            let l = self.lit(c, i);
            self.watches[l.code()].retain(|w| w.cref & !BIN != c);
        }
        self.kill(c);
    }

    fn fresh_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).expect("more than 2^32 clauses derived");
        id
    }

    /// Record a derived clause in the proof and return its id.
    fn derive(&mut self, lits: &[Lit], hints: &[u32]) -> u32 {
        let id = self.fresh_id();
        if let Some(p) = &mut self.proof {
            p.add(id, lits, hints);
        }
        id
    }

    /// Add a clause. Returns false when the formula is now known to be
    /// unsatisfiable.
    pub fn add_clause(&mut self, input: &[Lit]) -> bool {
        self.input_clause(input, None)
    }

    /// Add input clause number `id` (1-based) while writing a proof.
    pub fn add_numbered_clause(&mut self, input: &[Lit], id: u32) -> bool {
        self.input_clause(input, Some(id))
    }

    fn input_clause(&mut self, input: &[Lit], number: Option<u32>) -> bool {
        if !self.ok {
            return false;
        }
        self.cancel_until(0);
        let mut id = match number {
            Some(n) => n,
            None => self.fresh_id(),
        };
        let mut lits = input.to_vec();
        lits.sort_unstable();
        lits.dedup();
        if lits.windows(2).any(|w| w[0] == !w[1]) || lits.iter().any(|&l| self.val(l) > 0) {
            return true;
        }
        let falsified: Vec<Lit> = lits.iter().copied().filter(|&l| self.val(l) < 0).collect();
        lits.retain(|&l| self.val(l) == 0);
        if self.proof.is_some() && (lits.len() != input.len() || lits.is_empty()) {
            let mut hints: Vec<u32> = falsified.iter().map(|l| self.unit_id[l.var()]).collect();
            hints.push(id);
            let new = self.derive(&lits, &hints);
            if let Some(p) = &mut self.proof {
                p.delete(id, input);
            }
            id = new;
        }
        match lits.len() {
            0 => self.ok = false,
            1 => {
                self.unit_id[lits[0].var()] = id;
                self.assign(lits[0], NO_REASON);
                self.propagate_root();
            }
            _ => {
                self.alloc(&lits, false, 0, id);
            }
        }
        self.ok
    }

    // --------------------------------------------------------- propagation

    fn assign(&mut self, l: Lit, reason: CRef) {
        debug_assert_eq!(self.val(l), 0);
        let v = l.var();
        self.vals[l.code()] = 1;
        self.vals[(!l).code()] = -1;
        self.level[v] = self.lims.len() as u32;
        self.trail_pos[v] = self.trail.len() as u32;
        self.reason[v] = reason;
        if self.lims.is_empty() && reason != NO_REASON {
            // Level 0 literals are kept as unit clauses, never as "implied by".
            if self.proof.is_some() {
                let mut hints: Vec<u32> = (0..self.len(reason))
                    .map(|i| self.lit(reason, i))
                    .filter(|&q| q != l)
                    .map(|q| self.unit_id[q.var()])
                    .collect();
                hints.push(self.id(reason));
                self.unit_id[v] = self.derive(&[l], &hints);
            }
            self.reason[v] = NO_REASON;
        }
        self.trail.push(l);
    }

    fn propagate(&mut self) -> Option<CRef> {
        self.propagate_ignoring::<false>(NO_REASON)
    }

    /// Unit propagation with two watched literals. With `IGNORE`, the clause
    /// `ignored` is treated as absent (used by vivification).
    fn propagate_ignoring<const IGNORE: bool>(&mut self, ignored: CRef) -> Option<CRef> {
        let mut conflict = None;
        while conflict.is_none() && self.qhead < self.trail.len() {
            let falsified = !self.trail[self.qhead];
            self.qhead += 1;
            self.stats.propagations += 1;
            let mut ws = std::mem::take(&mut self.watches[falsified.code()]);
            let (mut i, mut j) = (0, 0);
            'watches: while i < ws.len() {
                let w = ws[i];
                i += 1;
                let bv = self.vals[w.blocker.code()];
                if bv > 0 {
                    ws[j] = w;
                    j += 1;
                    continue;
                }
                if w.cref & BIN != 0 {
                    ws[j] = w;
                    j += 1;
                    let c = w.cref & !BIN;
                    if IGNORE && c == ignored {
                        continue;
                    }
                    if bv < 0 {
                        conflict = Some(c);
                        break;
                    }
                    self.assign(w.blocker, c);
                    continue;
                }
                if IGNORE && w.cref == ignored {
                    ws[j] = w;
                    j += 1;
                    continue;
                }
                let base = w.cref as usize + HDR;
                let len = self.arena[w.cref as usize] as usize;
                let lits = &mut self.arena[base..base + len];
                let other = Lit(lits[0] ^ lits[1] ^ falsified.0);
                let ov = self.vals[other.code()];
                if ov > 0 {
                    ws[j] = Watch { cref: w.cref, blocker: other };
                    j += 1;
                    continue;
                }
                for k in 2..len {
                    let l = Lit(lits[k]);
                    if self.vals[l.code()] >= 0 {
                        lits[0] = other.0;
                        lits[1] = l.0;
                        lits[k] = falsified.0;
                        self.watches[l.code()].push(Watch { cref: w.cref, blocker: other });
                        continue 'watches;
                    }
                }
                ws[j] = w;
                j += 1;
                if ov < 0 {
                    conflict = Some(w.cref);
                    break;
                }
                self.assign(other, w.cref);
            }
            if i > j {
                ws.copy_within(i.., j);
                ws.truncate(j + ws.len() - i);
            }
            debug_assert!(self.watches[falsified.code()].is_empty());
            self.watches[falsified.code()] = ws;
        }
        conflict
    }

    /// Propagate at level 0; a conflict there refutes the formula.
    fn propagate_root(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        if let Some(c) = self.propagate() {
            if self.proof.is_some() {
                let mut hints: Vec<u32> =
                    self.lits(c).iter().map(|l| self.unit_id[l.var()]).collect();
                hints.push(self.id(c));
                self.derive(&[], &hints);
            }
            self.ok = false;
        }
    }

    fn cancel_until(&mut self, level: usize) {
        if self.lims.len() <= level {
            return;
        }
        let keep = self.lims[level];
        for i in (keep..self.trail.len()).rev() {
            let l = self.trail[i];
            let v = l.var();
            self.vals[l.code()] = 0;
            self.vals[(!l).code()] = 0;
            self.phase[v] = l.is_pos();
            self.heap.insert(v as u32);
            self.queue.unassigned(v as u32);
        }
        self.trail.truncate(keep);
        self.lims.truncate(level);
        self.qhead = keep;
    }

    // ---------------------------------------------------------- analysis

    fn compute_lbd(&mut self, lits: &[Lit]) -> u32 {
        self.stamp += 1;
        let mut n = 0;
        for l in lits {
            let lv = self.level[l.var()] as usize;
            if lv > 0 && self.level_stamp[lv] != self.stamp {
                self.level_stamp[lv] = self.stamp;
                n += 1;
            }
        }
        n
    }

    /// Note that a learnt clause took part in a conflict; refresh its LBD.
    fn touch(&mut self, c: CRef) {
        let m = self.meta(c);
        if m & LEARNT == 0 || m & LBD_MASK <= TIER1 {
            return;
        }
        let lits = self.lits(c);
        let lbd = self.compute_lbd(&lits).min(m & LBD_MASK).max(1);
        let used = if lbd <= TIER2 { 2 } else { 1 };
        self.arena[c as usize + 1] =
            m & !(LBD_MASK | USED_MASK) | lbd | used << USED_SHIFT;
    }

    /// First-UIP analysis. Fills `self.learnt` (asserting literal first, a
    /// literal of the backjump level second); returns backjump level and LBD.
    fn analyze(&mut self, conflict: CRef) -> (usize, u32) {
        let current = self.decision_level() as u32;
        self.learnt.clear();
        self.learnt.push(Lit(0));
        self.analyzed.clear();
        let mut open = 0;
        let mut idx = self.trail.len();
        let mut clause = conflict;
        let mut uip = None;
        loop {
            self.touch(clause);
            for i in 0..self.len(clause) {
                let q = self.lit(clause, i);
                let v = q.var();
                if Some(q) == uip || self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                self.seen[v] = true;
                self.analyzed.push(q);
                if self.level[v] == current {
                    open += 1;
                } else {
                    self.learnt.push(q);
                }
            }
            loop {
                idx -= 1;
                if self.seen[self.trail[idx].var()] {
                    break;
                }
            }
            let p = self.trail[idx];
            uip = Some(p);
            open -= 1;
            if open == 0 {
                self.learnt[0] = !p;
                break;
            }
            clause = self.reason[p.var()];
        }
        self.bump_analyzed();

        // Drop literals implied by the rest of the clause.
        let before = self.learnt.len();
        let mut levels = 0u64;
        for l in &self.learnt[1..] {
            levels |= 1 << (self.level[l.var()] & 63);
        }
        // Only variables of the clause itself count as "implied by the rest".
        for l in &self.analyzed {
            if self.level[l.var()] == current {
                self.seen[l.var()] = false;
            }
        }
        self.to_clear.clear();
        let mut out = std::mem::take(&mut self.learnt);
        let mut j = 1;
        for i in 1..out.len() {
            if self.reason[out[i].var()] == NO_REASON || !self.redundant(out[i], levels) {
                out[j] = out[i];
                j += 1;
            }
        }
        out.truncate(j);
        self.learnt = out;
        self.stats.learnt_literals += j as u64;
        self.stats.minimised_literals += (before - j) as u64;
        for l in &self.analyzed {
            self.seen[l.var()] = false;
        }
        for &v in &self.to_clear {
            self.seen[v as usize] = false;
        }

        let mut back = 0;
        if self.learnt.len() > 1 {
            let mut m = 1;
            for i in 2..self.learnt.len() {
                if self.level[self.learnt[i].var()] > self.level[self.learnt[m].var()] {
                    m = i;
                }
            }
            self.learnt.swap(1, m);
            back = self.level[self.learnt[1].var()] as usize;
        }
        let lits = std::mem::take(&mut self.learnt);
        let lbd = self.compute_lbd(&lits);
        self.learnt = lits;
        (back, lbd)
    }

    fn bump_analyzed(&mut self) {
        let mut vars: Vec<u32> = self.analyzed.iter().map(|l| l.var() as u32).collect();
        if self.stable {
            for &v in &vars {
                self.heap.bump(v);
            }
            self.heap.decay(0.95);
        } else {
            vars.sort_unstable_by_key(|&v| self.queue.stamp[v as usize]);
            for &v in &vars {
                let assigned = self.vals[(v as usize) << 1] != 0;
                self.queue.move_to_front(v, assigned);
            }
        }
    }

    /// Is `l` implied by the other `seen` literals? Marks proven literals as
    /// seen so later queries are cheap; undoes the marks on failure.
    fn redundant(&mut self, l: Lit, levels: u64) -> bool {
        self.stack.clear();
        self.stack.push(l);
        let top = self.to_clear.len();
        while let Some(p) = self.stack.pop() {
            let r = self.reason[p.var()];
            for i in 0..self.len(r) {
                let q = self.lit(r, i);
                let v = q.var();
                if v == p.var() || self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                if self.reason[v] == NO_REASON || levels >> (self.level[v] & 63) & 1 == 0 {
                    for &u in &self.to_clear[top..] {
                        self.seen[u as usize] = false;
                    }
                    self.to_clear.truncate(top);
                    return false;
                }
                self.seen[v] = true;
                self.to_clear.push(v as u32);
                self.stack.push(q);
            }
        }
        true
    }

    /// LRAT hints for `clause`, given that assigning all its literals false
    /// makes `conflict` false by propagation: the unit clauses, then the reason
    /// clauses in trail order, then the conflict itself.
    fn hints(&mut self, clause: &[Lit], conflict: CRef) -> Vec<u32> {
        if self.proof.is_none() {
            return vec![];
        }
        let mut marked: Vec<usize> = clause.iter().map(|l| l.var()).collect();
        for &v in &marked {
            self.seen[v] = true;
        }
        let mut units = vec![];
        let mut steps: Vec<(u32, CRef)> = vec![];
        let mut work = vec![conflict];
        while let Some(c) = work.pop() {
            for i in 0..self.len(c) {
                let v = self.lit(c, i).var();
                if self.seen[v] {
                    continue;
                }
                self.seen[v] = true;
                marked.push(v);
                if self.level[v] == 0 {
                    units.push(self.unit_id[v]);
                } else {
                    let r = self.reason[v];
                    debug_assert_ne!(r, NO_REASON, "clause does not follow by propagation");
                    steps.push((self.trail_pos[v], r));
                    work.push(r);
                }
            }
        }
        for v in marked {
            self.seen[v] = false;
        }
        steps.sort_unstable();
        units.extend(steps.iter().map(|&(_, c)| self.id(c)));
        units.push(self.id(conflict));
        units
    }

    /// The assumptions responsible for the falsified assumption `failed`.
    fn analyze_final(&mut self, failed: Lit) {
        self.core.clear();
        self.core.push(failed);
        if self.level[failed.var()] == 0 {
            return;
        }
        self.seen[failed.var()] = true;
        for i in (self.lims[0]..self.trail.len()).rev() {
            let l = self.trail[i];
            let v = l.var();
            if !self.seen[v] {
                continue;
            }
            self.seen[v] = false;
            let r = self.reason[v];
            if r == NO_REASON {
                // A decision below the assumption levels is an assumption.
                self.core.push(l);
            } else {
                for k in 0..self.len(r) {
                    let q = self.lit(r, k).var();
                    if q != v && self.level[q] > 0 {
                        self.seen[q] = true;
                    }
                }
            }
        }
        self.seen[failed.var()] = false;
        self.core.sort_unstable();
        self.core.dedup();
    }

    /// Install the clause in `self.learnt` after backjumping.
    fn learn(&mut self, lbd: u32, hints: &[u32]) {
        let lits = std::mem::take(&mut self.learnt);
        let id = self.derive(&lits, hints);
        if lits.len() == 1 {
            self.unit_id[lits[0].var()] = id;
            self.assign(lits[0], NO_REASON);
        } else {
            let c = self.alloc(&lits, true, lbd, id);
            let used = if lbd <= TIER2 { 2 } else { 1 };
            self.arena[c as usize + 1] |= used << USED_SHIFT;
            self.assign(lits[0], c);
        }
        self.learnt = lits;
    }

    // ------------------------------------------------- database maintenance

    fn is_reason(&self, c: CRef) -> bool {
        let locked = |l: Lit| self.val(l) > 0 && self.reason[l.var()] == c;
        locked(self.lit(c, 0)) || locked(self.lit(c, 1))
    }

    /// Remove clauses satisfied at level 0.
    fn drop_satisfied(&mut self) {
        let fixed = self.lims.first().copied().unwrap_or(self.trail.len());
        if fixed == self.simplified_at {
            return;
        }
        self.simplified_at = fixed;
        let all: Vec<CRef> = self.originals.iter().chain(&self.learnts).copied().collect();
        for c in all {
            let sat = (0..self.len(c)).any(|i| {
                let l = self.lit(c, i);
                self.val(l) > 0 && self.level[l.var()] == 0
            });
            if sat && self.meta(c) & DEAD == 0 {
                self.kill(c);
            }
        }
    }

    fn reduce(&mut self) {
        self.stats.reductions += 1;
        self.reduce_count += 1;
        self.next_reduce = self.stats.conflicts + 300 * (self.reduce_count + 1);
        self.drop_satisfied();
        let mut cands: Vec<(u32, u32, CRef)> = vec![];
        for i in 0..self.learnts.len() {
            let c = self.learnts[i];
            let m = self.meta(c);
            if m & DEAD != 0 || m & LBD_MASK <= TIER1 || self.is_reason(c) {
                continue;
            }
            let used = (m & USED_MASK) >> USED_SHIFT;
            if used > 0 {
                self.arena[c as usize + 1] = m & !USED_MASK | (used - 1) << USED_SHIFT;
                continue;
            }
            cands.push((m & LBD_MASK, self.len(c) as u32, c));
        }
        cands.sort_unstable();
        for &(_, _, c) in &cands[cands.len() / 4..] {
            self.kill(c);
        }
        self.collect_garbage();
    }

    /// Drop dead clauses from the watch lists, compacting memory when enough
    /// of it is wasted.
    fn collect_garbage(&mut self) {
        if self.wasted == 0 {
            return;
        }
        let compact = self.wasted * 5 > self.arena.len();
        if compact {
            // New positions are written over the id field of the old copy.
            let old = std::mem::take(&mut self.arena);
            let mut new = Vec::with_capacity(old.len() - self.wasted);
            let mut forward = old;
            let mut i = 0;
            while i < forward.len() {
                let size = HDR + forward[i] as usize;
                if forward[i + 1] & DEAD == 0 {
                    let to = new.len() as u32;
                    new.extend_from_slice(&forward[i..i + size]);
                    forward[i + 2] = to;
                }
                i += size;
            }
            let dead = |c: CRef| forward[c as usize + 1] & DEAD != 0;
            for list in [&mut self.originals, &mut self.learnts] {
                list.retain(|&c| !dead(c));
                list.iter_mut().for_each(|c| *c = forward[*c as usize + 2]);
            }
            for ws in &mut self.watches {
                ws.retain_mut(|w| {
                    let (c, tag) = (w.cref & !BIN, w.cref & BIN);
                    w.cref = forward[c as usize + 2] | tag;
                    !dead(c)
                });
            }
            for l in &self.trail {
                let r = &mut self.reason[l.var()];
                if *r != NO_REASON {
                    *r = forward[*r as usize + 2];
                }
            }
            self.arena = new;
            self.wasted = 0;
        } else {
            let arena = &self.arena;
            let live = |c: CRef| arena[c as usize + 1] & DEAD == 0;
            self.originals.retain(|&c| live(c));
            self.learnts.retain(|&c| live(c));
            for ws in &mut self.watches {
                ws.retain(|w| live(w.cref & !BIN));
            }
        }
    }

    /// Clause vivification: shorten good learnt clauses by assuming their
    /// literals false one after the other and propagating.
    fn vivify(&mut self) {
        debug_assert_eq!(self.decision_level(), 0);
        // Spend about a tenth of the search effort here.
        let budget = self.stats.propagations / 10;
        if self.viv_props >= budget {
            return;
        }
        let limit = budget - self.viv_props;
        let start = self.stats.propagations;
        let mut cands: Vec<(u32, usize, CRef)> = self
            .learnts
            .iter()
            .filter(|&&c| {
                let m = self.meta(c);
                m & (DEAD | VIVIFIED) == 0 && m & LBD_MASK <= TIER2 && self.len(c) > 2
            })
            .map(|&c| (self.lbd(c), self.len(c), c))
            .collect();
        cands.sort_unstable();
        let saved_phase = self.phase.clone();
        for (_, _, c) in cands {
            if !self.ok || self.stats.propagations - start > limit {
                break;
            }
            self.vivify_clause(c);
        }
        self.cancel_until(0);
        self.phase = saved_phase;
        self.viv_props += self.stats.propagations - start;
        self.collect_garbage();
    }

    fn vivify_clause(&mut self, c: CRef) {
        self.cancel_until(0);
        self.arena[c as usize + 1] |= VIVIFIED;
        let mut lits = self.lits(c);
        if lits.iter().any(|&l| self.val(l) > 0) {
            self.remove(c);
            return;
        }
        // Literals in many watch lists propagate more; try them first.
        lits.sort_by_key(|l| (std::cmp::Reverse(self.watches[l.code()].len()), *l));
        let mut conflict = None;
        let mut implied = None;
        for &l in &lits {
            match self.val(l) {
                -1 => continue,
                1 => {
                    implied = Some(l);
                    conflict = Some(self.reason[l.var()]);
                    break;
                }
                _ => {}
            }
            self.lims.push(self.trail.len());
            self.assign(!l, NO_REASON);
            conflict = self.propagate_ignoring::<true>(c);
            if conflict.is_some() {
                break;
            }
        }
        let conflict = conflict.unwrap_or(c);

        // The decisions the conflict depends on form the new clause.
        let mut new: Vec<Lit> = implied.into_iter().collect();
        let mut marked: Vec<usize> = new.iter().map(|l| l.var()).collect();
        for &v in &marked {
            self.seen[v] = true;
        }
        let mut work = vec![conflict];
        while let Some(r) = work.pop() {
            for i in 0..self.len(r) {
                let q = self.lit(r, i);
                let v = q.var();
                if self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                self.seen[v] = true;
                marked.push(v);
                if self.reason[v] == NO_REASON {
                    new.push(q);
                } else {
                    work.push(self.reason[v]);
                }
            }
        }
        for v in marked {
            self.seen[v] = false;
        }
        if new.len() >= lits.len() {
            return;
        }
        let hints = self.hints(&new, conflict);
        self.cancel_until(0);
        self.stats.vivified += 1;
        let id = self.derive(&new, &hints);
        match new.len() {
            0 => self.ok = false,
            1 => {
                self.unit_id[new[0].var()] = id;
                self.assign(new[0], NO_REASON);
                self.propagate_root();
            }
            n => {
                let lbd = self.lbd(c).min(n as u32 - 1).max(1);
                let d = self.alloc(&new, true, lbd, id);
                self.arena[d as usize + 1] |= VIVIFIED | 2 << USED_SHIFT;
            }
        }
        self.remove(c);
    }

    // ------------------------------------------------------------- search

    fn is_assigned(&self, v: u32) -> bool {
        self.vals[(v as usize) << 1] != 0
    }

    fn pick_branch(&mut self) -> Option<Lit> {
        let v = if self.stable {
            loop {
                let v = self.heap.pop()?;
                if !self.is_assigned(v) {
                    break v;
                }
            }
        } else {
            let vals = &self.vals;
            self.queue.pick(|v| vals[(v as usize) << 1] != 0)?
        };
        let i = v as usize;
        let phase =
            if self.stable && self.target[i] != 0 { self.target[i] > 0 } else { self.phase[i] };
        Some(Lit::new(v, phase))
    }

    /// Remember the largest assignments that were free of conflict.
    fn update_target(&mut self) {
        let clean = self.lims.last().copied().unwrap_or(0);
        if self.stable && clean > self.target_len {
            self.target_len = clean;
            for l in &self.trail[..clean] {
                self.target[l.var()] = if l.is_pos() { 1 } else { -1 };
            }
        }
        if clean > self.best_len {
            self.best_len = clean;
            for l in &self.trail[..clean] {
                self.best[l.var()] = if l.is_pos() { 1 } else { -1 };
            }
        }
    }

    fn rephase(&mut self, round: u64) {
        match round % 6 {
            0 => self.phase.copy_from_slice(&self.initial_phase),
            2 => {
                for (p, i) in self.phase.iter_mut().zip(&self.initial_phase) {
                    *p = !i;
                }
            }
            4 => {
                for p in &mut self.phase {
                    *p = self.rng.chance(0.5);
                }
            }
            _ => {
                for (p, b) in self.phase.iter_mut().zip(&self.best) {
                    if *b != 0 {
                        *p = *b > 0;
                    }
                }
            }
        }
        self.best_len = 0;
        self.target_len = 0;
        self.target.fill(0);
    }

    /// Decide satisfiability.
    pub fn solve(&mut self) -> Outcome {
        self.solve_with(&[], Limits::default())
    }

    /// Decide satisfiability under `assumptions`, within `limits`.
    pub fn solve_with(&mut self, assumptions: &[Lit], limits: Limits) -> Outcome {
        self.cancel_until(0);
        self.core.clear();
        self.assumptions = assumptions.to_vec();
        // Assumption levels may be empty, so there can be more levels than variables.
        let levels = self.num_vars() + assumptions.len() + 2;
        if self.level_stamp.len() < levels {
            self.level_stamp.resize(levels, 0);
        }
        self.best_len = 0;
        self.target_len = 0;
        self.target.fill(0);
        let r = self.search(limits);
        if r == Outcome::Sat {
            self.model.clear();
            self.model.extend((0..self.num_vars()).map(|v| self.vals[v << 1] > 0));
        }
        self.cancel_until(0);
        r
    }

    fn search(&mut self, limits: Limits) -> Outcome {
        if !self.ok {
            return Outcome::Unsat;
        }
        self.propagate_root();
        if !self.ok {
            return Outcome::Unsat;
        }
        let start = self.stats.conflicts;
        self.next_reduce = self.next_reduce.max(start + 300);
        let mut since_restart = 0u64;
        // Mode switching: the first phase is measured in conflicts, later ones
        // in propagations so both modes get the same work.
        let mut switch_conflicts = Some(start + 1000);
        let mut switch_props = 0;
        let mut phase_props = 0;
        let mode_start = self.stats.propagations;
        let mut mode_round = 0u64;
        self.stable = false;
        let mut luby = (1u64, 1u64);
        let mut rephase_round = 0u64;
        let mut next_rephase = start + 1000;
        let mut steps = 0u64;

        loop {
            if let Some(conflict) = self.propagate() {
                self.stats.conflicts += 1;
                since_restart += 1;
                if self.decision_level() == 0 {
                    let hints = self.hints(&[], conflict);
                    self.derive(&[], &hints);
                    self.ok = false;
                    return Outcome::Unsat;
                }
                self.update_target();
                let (back, lbd) = self.analyze(conflict);
                let clause = std::mem::take(&mut self.learnt);
                let hints = self.hints(&clause, conflict);
                self.learnt = clause;
                self.cancel_until(back);
                self.learn(lbd, &hints);
                self.ema_fast.update(lbd as f64);
                self.ema_slow.update(lbd as f64);
                continue;
            }

            steps += 1;
            if steps & 1023 == 0 && limits.deadline.is_some_and(|d| Instant::now() >= d) {
                return Outcome::Unknown;
            }
            if limits.conflicts.is_some_and(|m| self.stats.conflicts - start >= m) {
                return Outcome::Unknown;
            }

            let restart = if self.stable {
                since_restart >= luby.1 * 1024
            } else {
                since_restart >= 2 && self.ema_fast.get() > 1.1 * self.ema_slow.get()
            };
            if restart && self.decision_level() > self.assumptions.len() {
                self.stats.restarts += 1;
                since_restart = 0;
                if self.stable {
                    // Knuth's "reluctant doubling": 1 1 2 1 1 2 4 ...
                    let (u, v) = luby;
                    luby = if u & u.wrapping_neg() == v { (u + 1, 1) } else { (u, 2 * v) };
                }
                self.cancel_until(self.assumptions.len());
                if self.stats.conflicts >= next_rephase {
                    rephase_round += 1;
                    next_rephase = self.stats.conflicts + 1000 * (rephase_round + 1);
                    self.rephase(rephase_round);
                }
                let props = self.stats.propagations - mode_start;
                let switch = match switch_conflicts {
                    Some(c) => self.stats.conflicts >= c,
                    None => props >= switch_props,
                };
                if switch {
                    if switch_conflicts.take().is_some() {
                        phase_props = props.max(1);
                    }
                    mode_round += 1;
                    let k = mode_round.div_ceil(2);
                    switch_props = props + phase_props * k * k;
                    self.stable = !self.stable;
                    luby = (1, 1);
                    self.target_len = 0;
                    self.target.fill(0);
                }
                continue;
            }
            if self.stats.conflicts >= self.next_reduce {
                self.reduce();
                if self.reduce_count % 4 == 0 {
                    self.cancel_until(0);
                    self.vivify();
                    if !self.ok {
                        return Outcome::Unsat;
                    }
                }
                continue;
            }

            let mut decision = None;
            while self.decision_level() < self.assumptions.len() {
                let a = self.assumptions[self.decision_level()];
                match self.val(a) {
                    1 => self.lims.push(self.trail.len()),
                    -1 => {
                        self.analyze_final(a);
                        return Outcome::Unsat;
                    }
                    _ => {
                        decision = Some(a);
                        break;
                    }
                }
            }
            let Some(l) = decision.or_else(|| self.pick_branch()) else {
                return Outcome::Sat;
            };
            self.stats.decisions += 1;
            self.lims.push(self.trail.len());
            self.assign(l, NO_REASON);
        }
    }
}
