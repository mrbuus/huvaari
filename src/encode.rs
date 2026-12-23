//! The SAT encoding: when each lesson takes place. Rooms are only counted
//! here; `rooms` hands them out afterwards and reports back what went wrong.

use crate::problem::{Block, Problem, ReqId};
use crate::rooms::{assign_day, Clash};
use crate::sat::{Limits, Lit, Outcome, Solver};

/// The result of `Encoding::solve`.
pub enum Answer {
    Found(Vec<Block>),
    Impossible,
    Limit,
    NewPool,
}

/// A set of rooms with the rule that no more lessons confined to it may run at
/// once than it has rooms.
pub struct Pool {
    pub rooms: Vec<usize>,
    /// Switches the rule on (explain mode only).
    pub switch: Option<Lit>,
    counted: bool,
}

pub struct Encoding<'a> {
    p: &'a Problem,
    pub solver: Solver,
    /// Per course and slot: a single hour / a double lesson starts here, and
    /// the course is taught here. `None` means impossible.
    single: Vec<Vec<Option<Lit>>>,
    double: Vec<Vec<Option<Lit>>>,
    taught: Vec<Vec<Option<Lit>>>,
    /// Explain mode: one switch per requirement.
    pub switches: Option<Vec<Lit>>,
    pub pools: Vec<Pool>,
}

/// Cardinality constraints by sequential counters (Sinz 2005): `s[j]` after
/// input `i` means "at least j+1 of the first i+1 inputs are true".
struct Counter {
    last: Vec<Lit>,
}

impl Counter {
    /// Counts up to `top`. The forward half (inputs force the counter up) is
    /// always there; `both` adds the converse. More than `limit` true inputs
    /// violate the clause `guard`.
    fn build(
        s: &mut Solver,
        xs: &[Lit],
        top: usize,
        both: bool,
        limit: Option<(usize, &[Lit])>,
    ) -> Counter {
        let mut prev: Vec<Lit> = vec![];
        for (i, &x) in xs.iter().enumerate() {
            if let Some((k, guard)) = limit {
                if k == 0 || prev.len() >= k {
                    let mut c = guard.to_vec();
                    c.push(!x);
                    if k > 0 {
                        c.push(!prev[k - 1]);
                    }
                    s.add_clause(&c);
                }
            }
            if !both && i + 1 == xs.len() {
                break; // nothing reads the final counter
            }
            let mut cur = vec![];
            for j in 0..top.min(i + 1) {
                let v = s.new_var();
                s.set_phase(v, false);
                let v = Lit::pos(v);
                cur.push(v);
                if j < prev.len() {
                    s.add_clause(&[!prev[j], v]);
                }
                if j == 0 {
                    s.add_clause(&[!x, v]);
                } else {
                    s.add_clause(&[!x, !prev[j - 1], v]);
                }
                if both {
                    let mut c = vec![!v, x];
                    c.extend(prev.get(j));
                    s.add_clause(&c);
                    if j > 0 {
                        let mut c = vec![!v, prev[j - 1]];
                        c.extend(prev.get(j));
                        s.add_clause(&c);
                    }
                }
            }
            prev = cur;
        }
        Counter { last: prev }
    }
}

pub fn at_most(s: &mut Solver, xs: &[Lit], k: usize, guard: &[Lit]) {
    if xs.len() <= k {
        return;
    }
    if k == 1 && xs.len() <= 5 {
        for (i, &a) in xs.iter().enumerate() {
            for &b in &xs[..i] {
                let mut c = guard.to_vec();
                c.extend([!a, !b]);
                s.add_clause(&c);
            }
        }
        return;
    }
    Counter::build(s, xs, k, false, Some((k, guard)));
}

/// A new variable, tried as false first, if `ok`.
fn var_if(s: &mut Solver, ok: bool) -> Option<Lit> {
    ok.then(|| {
        let v = s.new_var();
        s.set_phase(v, false);
        Lit::pos(v)
    })
}

impl<'a> Encoding<'a> {
    /// The encoding used to find a timetable: every requirement is built in.
    pub fn new(p: &'a Problem) -> Encoding<'a> {
        Encoding::build(p, false, |_| true)
    }

    /// The encoding used to explain a failure, with a switch for every
    /// requirement. Courses that are not `included` are left out.
    pub fn explaining(p: &'a Problem, included: impl Fn(usize) -> bool) -> Encoding<'a> {
        Encoding::build(p, true, included)
    }

    fn build(p: &'a Problem, explain: bool, included: impl Fn(usize) -> bool) -> Encoding<'a> {
        let mut s = Solver::new();
        let switches =
            explain.then(|| p.reqs.iter().map(|_| Lit::pos(s.new_var())).collect::<Vec<_>>());
        let guard = |r: ReqId| -> Vec<Lit> { switches.iter().map(|w| !w[r]).collect() };
        let slots = p.slots();
        let mut e = Encoding {
            p,
            solver: Solver::new(),
            single: vec![],
            double: vec![],
            taught: vec![],
            switches: None,
            pools: vec![],
        };

        for (c, course) in p.courses.iter().enumerate() {
            let usable =
                |t: usize| explain || course.allowed[t / p.periods] >> (t % p.periods) & 1 == 1;
            let singles = course.hours - 2 * course.doubles;
            let single: Vec<_> =
                (0..slots).map(|t| var_if(&mut s, singles > 0 && usable(t))).collect();
            let double: Vec<_> = (0..slots)
                .map(|t| {
                    let pair = (t + 1) % p.periods != 0 && usable(t) && usable(t + 1);
                    var_if(&mut s, course.doubles > 0 && pair)
                })
                .collect();
            let mut taught = single.clone();
            if course.doubles > 0 {
                for t in 0..slots {
                    let starts: Vec<Lit> =
                        [single[t], double[t], if t > 0 { double[t - 1] } else { None }]
                            .into_iter()
                            .flatten()
                            .collect();
                    taught[t] = var_if(&mut s, !starts.is_empty());
                    let Some(o) = taught[t] else { continue };
                    let mut any = starts.clone();
                    any.push(!o);
                    s.add_clause(&any);
                    for &x in &starts {
                        s.add_clause(&[!x, o]);
                    }
                    at_most(&mut s, &starts, 1, &[]);
                }
            }
            for (starts, n) in [(&single, singles), (&double, course.doubles)] {
                if n == 0 || !included(c) {
                    continue;
                }
                let xs: Vec<Lit> = starts.iter().flatten().copied().collect();
                let count = Counter::build(&mut s, &xs, n, true, Some((n, &[])));
                let mut full = guard(c);
                full.extend(count.last.get(n - 1));
                s.add_clause(&full);
            }
            e.single.push(single);
            e.double.push(double);
            e.taught.push(taught);
        }

        if explain {
            for &(c, t, r) in &p.forbids {
                if let Some(o) = e.taught[c][t] {
                    let mut cl = guard(r);
                    cl.push(!o);
                    s.add_clause(&cl);
                }
            }
        }
        for &(c, t, r) in &p.pins {
            let mut cl = guard(r);
            if p.courses[c].doubles > 0 {
                // A fixed hour of a double lesson brings a second hour along,
                // so the conflict must name the lesson as well.
                cl.extend(guard(c));
            }
            cl.extend(e.taught[c][t]);
            s.add_clause(&cl);
        }

        // The variables that say one of these courses is taught in hour `t`.
        let taught_at = |cs: &[usize], t: usize| -> Vec<Lit> {
            cs.iter().filter_map(|&c| e.taught[c][t]).collect()
        };

        // Nobody is in two places at once.
        let mut done: Vec<Vec<usize>> = vec![];
        let mut of: Vec<Vec<usize>> = vec![vec![]; p.people.len()];
        for (c, course) in p.courses.iter().enumerate() {
            for &x in &course.people {
                of[x].push(c);
            }
        }
        for cs in &of {
            if done.contains(cs) {
                continue;
            }
            for t in 0..slots {
                at_most(&mut s, &taught_at(cs, t), 1, &[]);
            }
            done.push(cs.clone());
        }

        let mut limited: Vec<(&[usize], usize, ReqId)> = vec![];
        for &(person, k, r) in &p.day_limits {
            if limited.contains(&(&of[person], k, r)) {
                continue;
            }
            limited.push((&of[person], k, r));
            for d in 0..p.days {
                let mut busy = vec![];
                for t in d * p.periods..(d + 1) * p.periods {
                    let xs = taught_at(&of[person], t);
                    if xs.is_empty() {
                        continue;
                    }
                    let b = Lit::pos(s.new_var());
                    for x in xs {
                        s.add_clause(&[!x, b]);
                    }
                    busy.push(b);
                }
                at_most(&mut s, &busy, k, &guard(r));
            }
        }

        e.solver = s;
        e.switches = switches;
        let mut sets: Vec<&Vec<usize>> =
            (0..p.courses.len()).filter(|&c| included(c)).map(|c| &p.courses[c].rooms).collect();
        sets.sort_unstable();
        sets.dedup();
        for set in sets {
            if !set.is_empty() {
                e.count_pool(set);
            }
        }
        e
    }

    /// The rule for this set of rooms, made on first use.
    pub fn pool(&mut self, rooms: &[usize]) -> usize {
        if let Some(i) = self.pools.iter().position(|x| x.rooms == rooms) {
            return i;
        }
        let switch = self.switches.is_some().then(|| Lit::pos(self.solver.new_var()));
        self.pools.push(Pool { rooms: rooms.to_vec(), switch, counted: false });
        self.pools.len() - 1
    }

    /// Lessons confined to `rooms` never outnumber them.
    fn count_pool(&mut self, rooms: &[usize]) {
        let i = self.pool(rooms);
        if std::mem::replace(&mut self.pools[i].counted, true) {
            return;
        }
        let guard: Vec<Lit> = self.pools[i].switch.iter().map(|&l| !l).collect();
        // Lessons that share a person never coincide, so one signal per person
        // is enough and keeps the counters small.
        let mut groups: Vec<(usize, Vec<usize>)> = vec![];
        for (c, course) in self.p.courses.iter().enumerate() {
            if course.rooms.is_empty() || !course.rooms.iter().all(|r| rooms.contains(r)) {
                continue;
            }
            match groups.iter_mut().find(|g| course.people.contains(&g.0)) {
                Some(g) => g.1.push(c),
                None => {
                    groups.push((course.people.first().copied().unwrap_or(usize::MAX), vec![c]))
                }
            }
        }
        if groups.len() <= rooms.len() {
            return;
        }
        for t in 0..self.p.slots() {
            let mut xs = vec![];
            for (_, cs) in &groups {
                let ls: Vec<Lit> = cs.iter().filter_map(|&c| self.taught[c][t]).collect();
                match ls[..] {
                    [] => {}
                    [l] => xs.push(l),
                    _ => {
                        let g = Lit::pos(self.solver.new_var());
                        for l in ls {
                            self.solver.add_clause(&[!l, g]);
                        }
                        xs.push(g);
                    }
                }
            }
            at_most(&mut self.solver, &xs, rooms.len(), &guard);
        }
    }

    /// The blocks of the last model, without rooms.
    fn blocks(&self) -> Vec<Block> {
        let mut out = vec![];
        for course in 0..self.p.courses.len() {
            for slot in 0..self.p.slots() {
                for (len, starts) in [(1, &self.single), (2, &self.double)] {
                    if starts[course][slot].is_some_and(|l| self.solver.model_value(l)) {
                        out.push(Block { course, len, slot, room: None });
                    }
                }
            }
        }
        out
    }

    /// Prefer these hours when the solver has a free choice.
    pub fn prefer(&mut self, hours: &[crate::engine::OldHour]) {
        for &(c, t, _) in hours {
            for l in [self.single[c][t], self.taught[c][t]].into_iter().flatten() {
                self.solver.set_phase(l.var() as u32, true);
            }
        }
    }

    pub fn taught(&self, course: usize, slot: usize) -> Option<Lit> {
        self.taught[course][slot]
    }

    /// Is this pool rule in force under `assumptions`?
    fn in_force(&self, pool: usize, assumptions: &[Lit]) -> bool {
        self.pools[pool].switch.is_none_or(|l| assumptions.contains(&l))
    }

    /// Find times and rooms. Room trouble is turned into new clauses and the
    /// search goes on, so the answer is exact.
    ///
    /// In explain mode a rule about a set of rooms counts only when its switch
    /// is among the assumptions. A rule that did not exist before is reported
    /// as `NewPool`, for the caller to decide about.
    pub fn solve(&mut self, assumptions: &[Lit], limits: Limits) -> Answer {
        let start = self.solver.stats().conflicts;
        loop {
            let mut left = limits;
            if let Some(m) = &mut left.conflicts {
                *m = m.saturating_sub(self.solver.stats().conflicts - start);
            }
            match self.solver.solve_with(assumptions, left) {
                Outcome::Sat => {}
                Outcome::Unsat => return Answer::Impossible,
                Outcome::Unknown => return Answer::Limit,
            }
            let mut blocks = self.blocks();
            blocks.sort_by_key(|b| b.slot);
            let known = self.pools.len();
            let mut again = false;
            let day = |b: &Block| b.slot / self.p.periods;
            for part in blocks.chunk_by_mut(|a, b| day(a) == day(b)) {
                let pool = match assign_day(self.p, part) {
                    Ok(()) => continue,
                    Err(Clash::Pool(rooms)) => {
                        self.count_pool(&rooms);
                        self.pool(&rooms)
                    }
                    Err(Clash::Blocks(ids)) => self.forbid_together(part, &ids),
                };
                again |= pool < known && self.in_force(pool, assumptions);
            }
            if self.switches.is_some() && self.pools.len() > known {
                return Answer::NewPool;
            }
            if !again && self.pools.len() == known {
                return Answer::Found(blocks);
            }
        }
    }

    /// Forbid a combination of blocks that no choice of rooms can serve.
    fn forbid_together(&mut self, day: &[Block], ids: &[usize]) -> usize {
        let mut rooms: Vec<usize> =
            ids.iter().flat_map(|&i| &self.p.courses[day[i].course].rooms).copied().collect();
        rooms.sort_unstable();
        rooms.dedup();
        let pool = self.pool(&rooms);
        let mut c: Vec<Lit> = self.pools[pool].switch.iter().map(|&l| !l).collect();
        for &i in ids {
            let b = day[i];
            let starts = if b.len == 1 { &self.single } else { &self.double };
            c.extend(starts[b.course][b.slot].map(|l| !l));
        }
        self.solver.add_clause(&c);
        pool
    }
}
