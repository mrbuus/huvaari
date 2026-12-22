//! Improving a timetable by simulated annealing.
//!
//! Every state is a valid timetable: a move that would break a hard rule is
//! rejected. The main move is a generalised Kempe chain: a block goes to
//! another time, whatever is in its way goes the opposite way, and so on until
//! nothing clashes. The other move changes a room or swaps two.

use crate::problem::{Block, Problem};
use crate::rng::Rng;
use std::time::{Duration, Instant};

const NONE: u32 = u32::MAX;

/// How long to search.
#[derive(Clone, Copy, Debug)]
pub enum Budget {
    Time(Duration),
    /// A number of moves; makes runs repeatable.
    Steps(u64),
}

struct State<'a> {
    p: &'a Problem,
    blocks: Vec<Block>,
    locked: Vec<bool>,
    of_course: Vec<Vec<u32>>,
    /// Block at (person, slot) and (room, slot).
    who: Vec<u32>,
    room_at: Vec<u32>,
    day_mask: Vec<u32>,
    day_cost: Vec<u32>,
    course_cost: Vec<u32>,
    cost: i64,
    /// Start slots per course for single and double blocks.
    starts: Vec<[Vec<u32>; 2]>,
    // Scratch space for one move.
    moving: Vec<(u32, usize)>,
    undo: Vec<Block>,
    touched_days: Vec<usize>,
    touched_courses: Vec<usize>,
}

fn person_day_cost(p: &Problem, person: usize, mask: u32) -> u32 {
    if mask == 0 {
        return 0;
    }
    let x = &p.people[person];
    let (lo, hi) = (mask.trailing_zeros(), 31 - mask.leading_zeros());
    let mut c = x.gap * (hi - lo + 1 - mask.count_ones());
    if x.late > 0 {
        c += x.late * lo.saturating_sub(x.first as u32);
    }
    if x.isolated > 0 {
        c += x.isolated * (mask & !(mask << 1) & !(mask >> 1)).count_ones();
    }
    c
}

impl<'a> State<'a> {
    fn new(p: &'a Problem, blocks: Vec<Block>) -> State<'a> {
        let slots = p.slots();
        let mut s = State {
            p,
            locked: vec![false; blocks.len()],
            of_course: vec![vec![]; p.courses.len()],
            who: vec![NONE; p.people.len() * slots],
            room_at: vec![NONE; p.rooms * slots],
            day_mask: vec![0; p.people.len() * p.days],
            day_cost: vec![0; p.people.len() * p.days],
            course_cost: vec![0; p.courses.len()],
            cost: 0,
            starts: vec![],
            moving: vec![],
            undo: vec![],
            touched_days: vec![],
            touched_courses: vec![],
            blocks,
        };
        for c in &p.courses {
            let ok = |t: usize| c.allowed[t / p.periods] >> (t % p.periods) & 1 == 1;
            s.starts.push([
                (0..slots).filter(|&t| ok(t)).map(|t| t as u32).collect(),
                (0..slots)
                    .filter(|&t| (t + 1) % p.periods != 0 && ok(t) && ok(t + 1))
                    .map(|t| t as u32)
                    .collect(),
            ]);
        }
        for i in 0..s.blocks.len() {
            let b = s.blocks[i];
            s.of_course[b.course].push(i as u32);
            s.locked[i] = p
                .pins
                .iter()
                .any(|&(c, t, _)| c == b.course && (b.slot..b.slot + b.len).contains(&t));
            s.place(i);
        }
        for d in 0..s.day_mask.len() {
            s.day_cost[d] = person_day_cost(p, d / p.days, s.day_mask[d]);
            s.cost += s.day_cost[d] as i64;
        }
        for c in 0..p.courses.len() {
            s.course_cost[c] = s.course_cost_now(c);
            s.cost += s.course_cost[c] as i64;
        }
        s
    }

    fn course_cost_now(&self, c: usize) -> u32 {
        let course = &self.p.courses[c];
        let mut days = 0u32;
        let mut rooms = 0;
        let mut cost = 0;
        let mine = &self.of_course[c];
        for (n, &i) in mine.iter().enumerate() {
            let b = &self.blocks[i as usize];
            days |= 1 << (b.slot / self.p.periods);
            for t in b.slot..b.slot + b.len {
                cost += course.hour_cost[t];
            }
            if let Some(r) = b.room {
                let k = course.rooms.iter().position(|&x| x == r).expect("room suits the course");
                cost += course.room_cost[k] * b.len as u32;
                let seen = mine[..n].iter().any(|&j| self.blocks[j as usize].room == b.room);
                rooms += u32::from(!seen);
            }
        }
        cost += self.p.spread * (course.min_days as u32).saturating_sub(days.count_ones());
        cost + self.p.room_change * rooms.saturating_sub(1)
    }

    fn place(&mut self, i: usize) {
        let b = self.blocks[i];
        let (slots, periods) = (self.p.slots(), self.p.periods);
        let bits = ((1u32 << b.len) - 1) << (b.slot % periods);
        for &x in &self.p.courses[b.course].people {
            for t in b.slot..b.slot + b.len {
                debug_assert_eq!(self.who[x * slots + t], NONE);
                self.who[x * slots + t] = i as u32;
            }
            self.day_mask[x * self.p.days + b.slot / periods] |= bits;
        }
        if let Some(r) = b.room {
            for t in b.slot..b.slot + b.len {
                debug_assert_eq!(self.room_at[r * slots + t], NONE);
                self.room_at[r * slots + t] = i as u32;
            }
        }
    }

    fn lift(&mut self, i: usize) {
        let b = self.blocks[i];
        let (slots, periods) = (self.p.slots(), self.p.periods);
        let bits = ((1u32 << b.len) - 1) << (b.slot % periods);
        for &x in &self.p.courses[b.course].people {
            for t in b.slot..b.slot + b.len {
                self.who[x * slots + t] = NONE;
            }
            self.day_mask[x * self.p.days + b.slot / periods] &= !bits;
        }
        if let Some(r) = b.room {
            for t in b.slot..b.slot + b.len {
                self.room_at[r * slots + t] = NONE;
            }
        }
    }

    /// Collect in `moving` everything that has to move when `first` goes to
    /// `to`. False when the chain hits something that cannot move.
    fn chain(&mut self, first: usize, to: usize) -> bool {
        let slots = self.p.slots();
        let len = self.blocks[first].len;
        let from = self.blocks[first].slot;
        // A double lesson moving by one period: the windows overlap and nothing
        // can be exchanged between them, so the way must be free.
        let overlap = from < to + len && to < from + len;
        self.moving.clear();
        self.moving.push((first as u32, to));
        let mut next = 0;
        while next < self.moving.len() {
            let (i, new) = self.moving[next];
            next += 1;
            let b = self.blocks[i as usize];
            for &x in &self.p.courses[b.course].people {
                for t in new..new + b.len {
                    let j = self.who[x * slots + t];
                    if j == NONE || self.moving.iter().any(|m| m.0 == j) {
                        continue;
                    }
                    let o = self.blocks[j as usize];
                    // The two windows are `len` periods long; a block across
                    // the border of one cannot be exchanged.
                    let (here, there) =
                        if (from..from + len).contains(&t) { (from, to) } else { (to, from) };
                    if overlap
                        || self.locked[j as usize]
                        || o.slot < here
                        || o.slot + o.len > here + len
                    {
                        return false;
                    }
                    self.moving.push((j, there + o.slot - here));
                }
            }
        }
        self.moving.iter().all(|&(i, new)| {
            let b = self.blocks[i as usize];
            self.starts[b.course][b.len - 1].binary_search(&(new as u32)).is_ok()
        })
    }

    fn room_free(&self, r: usize, slot: usize, len: usize) -> bool {
        let base = r * self.p.slots();
        (slot..slot + len).all(|t| self.room_at[base + t] == NONE)
    }

    /// A free room for block `i` at its new time.
    fn choose_room(&self, i: usize, old: Option<usize>, rng: &mut Rng) -> Option<Option<usize>> {
        let b = self.blocks[i];
        let course = &self.p.courses[b.course];
        if course.rooms.is_empty() {
            return Some(None);
        }
        if let Some(r) = old {
            if rng.chance(0.7) && self.room_free(r, b.slot, b.len) {
                return Some(old);
            }
        }
        let greedy = rng.chance(0.7);
        let mut best: Option<(u32, usize)> = None;
        let mut ties = 0;
        for (k, &r) in course.rooms.iter().enumerate() {
            if !self.room_free(r, b.slot, b.len) {
                continue;
            }
            let mut score = 0;
            if greedy {
                let used = self.of_course[b.course]
                    .iter()
                    .any(|&j| j as usize != i && self.blocks[j as usize].room == Some(r));
                score = course.room_cost[k] + self.p.room_change * u32::from(!used);
            }
            match best {
                Some((s, _)) if score > s => {}
                Some((s, _)) if score == s => {
                    ties += 1;
                    if rng.below(ties) == 0 {
                        best = Some((score, r));
                    }
                }
                _ => {
                    best = Some((score, r));
                    ties = 1;
                }
            }
        }
        best.map(|b| Some(b.1))
    }

    fn touch(&mut self, i: usize) {
        let b = self.blocks[i];
        if !self.touched_courses.contains(&b.course) {
            self.touched_courses.push(b.course);
        }
        for &x in &self.p.courses[b.course].people {
            let d = x * self.p.days + b.slot / self.p.periods;
            if !self.touched_days.contains(&d) {
                self.touched_days.push(d);
            }
        }
    }

    /// Put the blocks in `moving` in their new places (rooms: as given, or
    /// chosen when `rooms` is `None`), then keep the result or restore.
    fn apply(&mut self, rooms: Option<&[Option<usize>]>, temp: f64, rng: &mut Rng) -> bool {
        let moving = std::mem::take(&mut self.moving);
        self.undo.clear();
        self.touched_days.clear();
        self.touched_courses.clear();
        for &(i, _) in &moving {
            self.undo.push(self.blocks[i as usize]);
            self.touch(i as usize);
            self.lift(i as usize);
        }
        let mut placed = 0;
        for (k, &(i, new)) in moving.iter().enumerate() {
            let i = i as usize;
            self.blocks[i].slot = new;
            let room = match rooms {
                Some(r) => Some(r[k]),
                None => self.choose_room(i, self.undo[k].room, rng),
            };
            let Some(room) = room else { break };
            self.blocks[i].room = room;
            self.place(i);
            self.touch(i);
            placed += 1;
        }
        let mut keep = placed == moving.len()
            && self.touched_days.iter().all(|&d| {
                self.p.people[d / self.p.days]
                    .max_per_day
                    .is_none_or(|k| self.day_mask[d].count_ones() as usize <= k)
            });
        if keep {
            let mut delta = 0i64;
            for &d in &self.touched_days {
                let c = person_day_cost(self.p, d / self.p.days, self.day_mask[d]);
                delta += c as i64 - self.day_cost[d] as i64;
            }
            for &c in &self.touched_courses {
                delta += self.course_cost_now(c) as i64 - self.course_cost[c] as i64;
            }
            keep = delta <= 0 || rng.unit() < (-(delta as f64) / temp).exp();
            if keep {
                self.cost += delta;
                for k in 0..self.touched_days.len() {
                    let d = self.touched_days[k];
                    self.day_cost[d] = person_day_cost(self.p, d / self.p.days, self.day_mask[d]);
                }
                for k in 0..self.touched_courses.len() {
                    let c = self.touched_courses[k];
                    self.course_cost[c] = self.course_cost_now(c);
                }
            }
        }
        if !keep {
            for &(i, _) in &moving[..placed] {
                self.lift(i as usize);
            }
            for (k, &(i, _)) in moving.iter().enumerate() {
                self.blocks[i as usize] = self.undo[k];
                self.place(i as usize);
            }
        }
        self.moving = moving;
        keep
    }

    fn time_move(&mut self, temp: f64, rng: &mut Rng) -> bool {
        let i = rng.below(self.blocks.len());
        let b = self.blocks[i];
        let starts = &self.starts[b.course][b.len - 1];
        let to = starts[rng.below(starts.len())] as usize;
        if self.locked[i] || to == b.slot || !self.chain(i, to) {
            return false;
        }
        self.apply(None, temp, rng)
    }

    fn room_move(&mut self, temp: f64, rng: &mut Rng) -> bool {
        let i = rng.below(self.blocks.len());
        let b = self.blocks[i];
        let rooms = &self.p.courses[b.course].rooms;
        if rooms.len() < 2 {
            return false;
        }
        let r = rooms[rng.below(rooms.len())];
        if b.room == Some(r) {
            return false;
        }
        self.moving.clear();
        self.moving.push((i as u32, b.slot));
        let mut new = vec![Some(r)];
        for t in b.slot..b.slot + b.len {
            let j = self.room_at[r * self.p.slots() + t];
            if j == NONE || self.moving.iter().any(|m| m.0 == j) {
                continue;
            }
            // The other lesson gets this one's room, if that is possible.
            let o = self.blocks[j as usize];
            let inside = o.slot >= b.slot && o.slot + o.len <= b.slot + b.len;
            let suits = b.room.is_some_and(|x| self.p.courses[o.course].rooms.contains(&x));
            if !inside || !suits {
                return false;
            }
            self.moving.push((j, o.slot));
            new.push(b.room);
        }
        self.apply(Some(&new), temp, rng)
    }
}

/// Total cost of a timetable.
pub fn cost(p: &Problem, blocks: &[Block]) -> i64 {
    State::new(p, blocks.to_vec()).cost
}

/// One annealing run. Returns the best timetable seen and its cost.
/// `report` is called when the best cost has dropped, at most a few times a second.
pub fn anneal(
    p: &Problem,
    start: &[Block],
    budget: Budget,
    seed: u64,
    report: &mut dyn FnMut(Duration, i64),
) -> (Vec<Block>, i64) {
    let mut s = State::new(p, start.to_vec());
    let mut rng = Rng::new(seed);
    let mut best = (s.blocks.clone(), s.cost);
    if s.blocks.is_empty() {
        return best;
    }
    let weights = p
        .people
        .iter()
        .flat_map(|x| [x.gap, x.late, x.isolated])
        .chain([p.spread, p.room_change])
        .filter(|&w| w > 0);
    // Start and end temperature, relative to the largest and smallest weight;
    // chosen by trying a few values on generated schools.
    let hot = weights.clone().max().unwrap_or(1) as f64 * 0.5;
    let cold = weights.min().unwrap_or(1) as f64 * 0.1;
    let room_share = if p.room_change > 0 { 0.2 } else { 0.05 };
    let clock = Instant::now();
    let (mut temp, mut reported, mut last_report) = (hot, best.1, Duration::ZERO);
    let mut step = 0u64;
    while best.1 > 0 {
        if step % 512 == 0 {
            let done = match budget {
                Budget::Time(t) => clock.elapsed().as_secs_f64() / t.as_secs_f64().max(1e-9),
                Budget::Steps(n) => step as f64 / n.max(1) as f64,
            };
            if done >= 1.0 {
                break;
            }
            temp = hot * (cold / hot).powf(done);
            let now = clock.elapsed();
            if best.1 < reported && now - last_report > Duration::from_millis(250) {
                (reported, last_report) = (best.1, now);
                report(now, best.1);
            }
        }
        step += 1;
        let changed = if rng.chance(room_share) {
            s.room_move(temp, &mut rng)
        } else {
            s.time_move(temp, &mut rng)
        };
        if changed && s.cost < best.1 {
            best.0.clone_from(&s.blocks);
            best.1 = s.cost;
        }
    }
    if best.1 < reported {
        report(clock.elapsed(), best.1);
    }
    best
}
