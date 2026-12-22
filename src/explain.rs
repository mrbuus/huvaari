//! Why there is no timetable: small sets of the user's own requirements that
//! contradict each other.
//!
//! Two methods are used. Counting (a maximum flow) finds "too many hours for
//! too few periods", which resolution-based solvers are notoriously slow to
//! see and which has a natural explanation in numbers. Everything else comes
//! from unsatisfiable cores of a SAT encoding with one switch per requirement.
//! Both results are minimised by deletion: every member is dropped once to
//! see whether the rest still conflicts.

use crate::encode::{Answer, Encoding};
use crate::input::School;
use crate::lang::{day_name, Lang, Text};
use crate::problem::{Problem, Req, ReqId};
use crate::sat::{Limits, Lit};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Req(ReqId),
    /// The number of rooms in this set.
    Rooms(Vec<usize>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Cause {
    /// A teacher (index into `School::teachers`).
    Teacher(usize),
    Class(usize),
    Rooms,
    /// Found by search, not by counting.
    Search,
}

#[derive(Debug, Clone)]
pub struct Conflict {
    pub items: Vec<Item>,
    cause: Cause,
    /// Hours needed and hours that fit, for the counting causes.
    count: Option<(usize, usize)>,
    /// Dropping any single item is known to resolve this conflict.
    pub minimal: bool,
}

// ------------------------------------------------------------------ counting

/// Dinic's maximum flow on a small layered graph.
struct Flow {
    /// (target, remaining capacity, index of the reverse edge)
    adj: Vec<Vec<(usize, usize, usize)>>,
}

impl Flow {
    fn edge(&mut self, a: usize, b: usize, cap: usize) {
        let (i, j) = (self.adj[a].len(), self.adj[b].len());
        self.adj[a].push((b, cap, j));
        self.adj[b].push((a, 0, i));
    }

    fn run(&mut self, s: usize, t: usize) -> usize {
        let mut total = 0;
        loop {
            let mut dist = vec![usize::MAX; self.adj.len()];
            dist[s] = 0;
            let mut q = VecDeque::from([s]);
            while let Some(v) = q.pop_front() {
                for &(w, cap, _) in &self.adj[v] {
                    if cap > 0 && dist[w] == usize::MAX {
                        dist[w] = dist[v] + 1;
                        q.push_back(w);
                    }
                }
            }
            if dist[t] == usize::MAX {
                return total;
            }
            let mut next = vec![0; self.adj.len()];
            loop {
                let pushed = self.push(s, t, usize::MAX, &dist, &mut next);
                if pushed == 0 {
                    break;
                }
                total += pushed;
            }
        }
    }

    fn push(
        &mut self,
        v: usize,
        t: usize,
        most: usize,
        dist: &[usize],
        next: &mut [usize],
    ) -> usize {
        if v == t {
            return most;
        }
        while next[v] < self.adj[v].len() {
            let (w, cap, back) = self.adj[v][next[v]];
            if cap > 0 && dist[w] == dist[v] + 1 {
                let got = self.push(w, t, most.min(cap), dist, next);
                if got > 0 {
                    self.adj[v][next[v]].1 -= got;
                    self.adj[w][back].1 += got;
                    return got;
                }
            }
            next[v] += 1;
        }
        0
    }
}

/// Something with limited time: a person, or a set of rooms.
struct Supply {
    cause: Cause,
    courses: Vec<usize>,
    /// How many lessons it can serve at once.
    parallel: usize,
    /// Rules that limit the supply itself.
    day_limit: Option<(usize, ReqId)>,
    rooms: Option<Vec<usize>>,
}

struct Counting<'a> {
    p: &'a Problem,
    /// Per course: the forbidden slots with their requirement.
    forbids: Vec<Vec<(usize, ReqId)>>,
}

impl Counting<'_> {
    /// Hours needed and hours that fit under the `active` requirements, when
    /// they differ.
    fn shortage(&self, s: &Supply, active: &[Item]) -> Option<(usize, usize)> {
        let p = self.p;
        let mut on = vec![false; p.reqs.len()];
        let mut limited_rooms = false;
        for i in active {
            match i {
                Item::Req(r) => on[*r] = true,
                Item::Rooms(_) => limited_rooms = true,
            }
        }
        if s.rooms.is_some() && !limited_rooms {
            return None;
        }
        let courses: Vec<usize> = s.courses.iter().copied().filter(|&c| on[c]).collect();
        let slots = p.slots();
        // 0 source, 1 sink, then courses, slots, days.
        let (first_slot, first_day) = (2 + courses.len(), 2 + courses.len() + slots);
        let mut f = Flow { adj: vec![vec![]; first_day + p.days] };
        let mut need = 0;
        for (i, &c) in courses.iter().enumerate() {
            need += p.courses[c].hours;
            f.edge(0, 2 + i, p.courses[c].hours);
            let mut free = vec![true; slots];
            for &(t, r) in &self.forbids[c] {
                free[t] &= !on[r];
            }
            for t in (0..slots).filter(|&t| free[t]) {
                f.edge(2 + i, first_slot + t, 1);
            }
        }
        for t in 0..slots {
            f.edge(first_slot + t, first_day + t / p.periods, s.parallel);
        }
        let per_day = match s.day_limit {
            Some((k, r)) if on[r] => k,
            _ => p.periods * s.parallel,
        };
        for d in 0..p.days {
            f.edge(first_day + d, 1, per_day);
        }
        let fits = f.run(0, 1);
        (fits < need).then_some((need, fits))
    }

    fn minimise(&self, s: &Supply) -> Conflict {
        let mut relevant: Vec<Item> = s.courses.iter().map(|&c| Item::Req(c)).collect();
        let mut rules: Vec<ReqId> =
            s.courses.iter().flat_map(|&c| self.forbids[c].iter().map(|x| x.1)).collect();
        rules.extend(s.day_limit.map(|x| x.1));
        rules.sort_unstable();
        rules.dedup();
        relevant.extend(rules.into_iter().map(Item::Req));
        relevant.extend(s.rooms.clone().map(Item::Rooms));
        let reduce = |order: Vec<Item>| {
            let mut set = order.clone();
            for x in order {
                let rest: Vec<Item> = set.iter().filter(|y| **y != x).cloned().collect();
                if self.shortage(s, &rest).is_some() {
                    set = rest;
                }
            }
            set
        };
        // Dropping lessons first and dropping rules first can end in quite
        // different sets; the smaller one is easier to read.
        let a = reduce(relevant.clone());
        relevant.reverse();
        let b = reduce(relevant);
        let items = if a.len() <= b.len() { a } else { b };
        let count = self.shortage(s, &items);
        Conflict { items: sorted(items), cause: s.cause.clone(), count, minimal: true }
    }
}

fn sorted(mut items: Vec<Item>) -> Vec<Item> {
    items.sort_by_key(|i| match i {
        Item::Req(r) => (0, *r),
        Item::Rooms(_) => (1, 0),
    });
    items
}

/// Conflicts visible by counting alone, at most one per teacher, class and
/// kind of room. Fast enough to run before any search.
pub fn count_conflicts(p: &Problem, sc: &School, most: usize) -> Vec<Conflict> {
    let mut forbids = vec![vec![]; p.courses.len()];
    for &(c, t, r) in &p.forbids {
        forbids[c].push((t, r));
    }
    let counting = Counting { p, forbids };
    let mut supplies = vec![];
    for x in 0..p.people.len() {
        let courses = p.courses_of(x);
        let cause = if x < sc.teachers.len() {
            Cause::Teacher(x)
        } else {
            let whose = |c: usize| {
                let of = &sc.lessons[courses[0]].audience;
                courses.iter().all(|&l| sc.lessons[l].audience.iter().any(|a| a.class == c))
                    && of.iter().any(|a| a.class == c)
            };
            match (0..sc.classes.len()).find(|&c| !courses.is_empty() && whose(c)) {
                Some(c) => Cause::Class(c),
                None => continue,
            }
        };
        let day_limit = p.day_limits.iter().find(|l| l.0 == x).map(|l| (l.1, l.2));
        supplies.push(Supply { cause, courses, parallel: 1, day_limit, rooms: None });
    }
    let mut sets: Vec<Vec<usize>> = p.courses.iter().map(|c| c.rooms.clone()).collect();
    sets.sort_unstable();
    sets.dedup();
    for rooms in sets.into_iter().filter(|s| !s.is_empty()) {
        let inside = |c: &usize| {
            let r = &p.courses[*c].rooms;
            !r.is_empty() && r.iter().all(|x| rooms.contains(x))
        };
        supplies.push(Supply {
            cause: Cause::Rooms,
            courses: (0..p.courses.len()).filter(inside).collect(),
            parallel: rooms.len(),
            day_limit: None,
            rooms: Some(rooms),
        });
    }

    let mut out: Vec<Conflict> = vec![];
    for s in &supplies {
        if out.len() >= most {
            break;
        }
        let mut all: Vec<Item> = (0..p.reqs.len()).map(Item::Req).collect();
        all.extend(s.rooms.clone().map(Item::Rooms));
        if counting.shortage(s, &all).is_some() {
            let c = counting.minimise(s);
            if !out.iter().any(|o| o.items == c.items) {
                out.push(c);
            }
        }
    }
    out
}

// -------------------------------------------------------------------- search

/// A SAT encoding whose assumptions are `Item`s.
struct Search<'a> {
    p: &'a Problem,
    enc: Encoding<'a>,
}

impl<'a> Search<'a> {
    fn new(p: &'a Problem, included: impl Fn(usize) -> bool) -> Search<'a> {
        Search { p, enc: Encoding::explaining(p, included) }
    }

    fn lit(&mut self, i: &Item) -> Lit {
        match i {
            Item::Req(r) => self.enc.switches.as_ref().expect("explain mode")[*r],
            Item::Rooms(set) => {
                let k = self.enc.pool(set);
                self.enc.pools[k].switch.expect("explain mode")
            }
        }
    }

    /// Everything known so far that is not in `gone`.
    fn all(&self, gone: &[Item]) -> Vec<Item> {
        let reqs = (0..self.p.reqs.len()).map(Item::Req);
        let pools = self.enc.pools.iter().map(|x| Item::Rooms(x.rooms.clone()));
        reqs.chain(pools).filter(|i| !gone.contains(i)).collect()
    }

    /// `Err(core)` when the items contradict each other.
    fn solve(&mut self, items: &[Item], limits: Limits) -> Result<Answer, Vec<Item>> {
        let lits: Vec<Lit> = items.iter().map(|i| self.lit(i)).collect();
        match self.enc.solve(&lits, limits) {
            Answer::Impossible => {
                let core = self.enc.solver.core();
                let mine = items.iter().zip(&lits).filter(|(_, l)| core.contains(l));
                Err(mine.map(|(i, _)| i.clone()).collect())
            }
            a => Ok(a),
        }
    }
}

/// Drop items from a contradictory set as long as it stays contradictory.
/// The flag says whether every remaining item is known to be needed.
fn shrink(p: &Problem, mut set: Vec<Item>, deadline: Instant) -> (Vec<Item>, bool) {
    // Lessons outside the set play no part, which keeps this encoding small.
    let included = |c: usize| {
        let pinned = |i: &Item| p.pins.iter().any(|x| x.0 == c && *i == Item::Req(x.2));
        set.iter().any(|i| *i == Item::Req(c) || pinned(i))
    };
    let mut search = Search::new(p, included);
    let test = Limits { deadline: Some(deadline), conflicts: Some(20_000) };
    let mut minimal = true;
    // Lessons come first: a short list of lessons reads best.
    for x in set.clone() {
        if !set.contains(&x) {
            continue; // already gone with a smaller core
        }
        let rest: Vec<Item> = set.iter().filter(|y| **y != x).cloned().collect();
        loop {
            match search.solve(&rest, test) {
                // A rule about rooms outside the set: not in force here.
                Ok(Answer::NewPool) => continue,
                Ok(Answer::Limit) => minimal = false,
                Ok(_) => {}
                Err(core) => set = core,
            }
            break;
        }
    }
    (set, minimal)
}

/// Conflicts found by SAT. `gone` are items already explained; they are left
/// out so that every conflict reported is a separate problem.
fn search_conflicts(
    p: &Problem,
    mut gone: Vec<Item>,
    most: usize,
    deadline: Instant,
) -> Vec<Conflict> {
    let mut out = vec![];
    if most == 0 {
        return out;
    }
    let mut search = Search::new(p, |_| true);
    let mut limits = Limits { deadline: Some(deadline), conflicts: None };
    while out.len() < most {
        if !gone.is_empty() {
            // One conflict is known; do not keep the user waiting for more.
            let soon = Instant::now() + Duration::from_secs(3);
            limits.deadline = Some(deadline.min(soon));
        }
        let set = search.all(&gone);
        match search.solve(&set, limits) {
            Ok(Answer::NewPool) => continue,
            Ok(_) => break,
            Err(core) => {
                let (set, minimal) = shrink(p, core, deadline);
                gone.extend(set.iter().cloned());
                out.push(Conflict {
                    items: sorted(set),
                    cause: Cause::Search,
                    count: None,
                    minimal,
                });
            }
        }
    }
    out
}

/// Up to `most` separate conflicts of an unsolvable problem.
pub fn explain(p: &Problem, sc: &School, most: usize, deadline: Instant) -> Vec<Conflict> {
    let mut out: Vec<Conflict> = vec![];
    for c in count_conflicts(p, sc, usize::MAX) {
        if out.len() >= most {
            break;
        }
        // Counting looks at one teacher, class or set of rooms alone; the set
        // may be smaller still when everything is considered.
        let (items, minimal) = shrink(p, c.items.clone(), deadline);
        let smaller = items.len() < c.items.len();
        let c = if smaller {
            Conflict { items: sorted(items), cause: Cause::Search, count: None, minimal }
        } else {
            Conflict { minimal, ..c }
        };
        if !out.iter().any(|o| o.items.iter().all(|i| c.items.contains(i))) {
            out.push(c);
        }
    }
    let gone = out.iter().flat_map(|c| c.items.clone()).collect();
    let more = search_conflicts(p, gone, most - out.len(), deadline);
    out.extend(more);
    out
}

// --------------------------------------------------------------------- words

fn names(list: &[String]) -> String {
    const SHOWN: usize = 6;
    let mut s = list[..list.len().min(SHOWN)].join(", ");
    if list.len() > SHOWN {
        s.push_str(&format!(", ... (+{})", list.len() - SHOWN));
    }
    s
}

fn source(file: &str, line: usize) -> (String, String) {
    if line == 0 {
        return (String::new(), String::new());
    }
    (format!(" [{file} line {line}]"), format!(" [{file} {line}-р мөр]"))
}

fn describe(p: &Problem, sc: &School, item: &Item, show_room: bool) -> Text {
    match item {
        Item::Rooms(set) => {
            let list: Vec<String> = set.iter().map(|&r| sc.rooms[r].name.clone()).collect();
            let list = names(&list);
            if set.len() == 1 {
                return Text::new(
                    format!("Only one room suits: {list}"),
                    format!("Тохирох өрөө ганцхан: {list}"),
                );
            }
            Text::new(
                format!("Only {} rooms suit: {list}", set.len()),
                format!("Тохирох өрөө {}: {list}", set.len()),
            )
        }
        Item::Req(r) => match &p.reqs[*r] {
            Req::Hours { lesson } => {
                let l = &sc.lessons[*lesson];
                let (en, mn) = source("lessons.csv", l.line);
                let teachers: Vec<&str> =
                    l.teachers.iter().map(|&t| sc.teachers[t].name.as_str()).collect();
                let mut a =
                    format!("{}, {}: {} a week", l.class_text, l.subject, Lang::En.hours(l.hours));
                let mut b =
                    format!("{}, {}: долоо хоногт {} цаг", l.class_text, l.subject, l.hours);
                match l.doubles {
                    0 => {}
                    1 => a.push_str(", including 1 double lesson"),
                    n => a.push_str(&format!(", including {n} double lessons")),
                }
                if l.doubles > 0 {
                    b.push_str(&format!(", үүнээс {} удаа нь хос цагаар", l.doubles));
                }
                if !teachers.is_empty() {
                    a.push_str(&format!(", teacher {}", teachers.join(" + ")));
                    b.push_str(&format!(", багш {}", teachers.join(" + ")));
                }
                if show_room && !l.room_text.is_empty() {
                    a.push_str(&format!(", room {}", l.room_text));
                    b.push_str(&format!(", өрөө {}", l.room_text));
                }
                Text::new(a + &en, b + &mn)
            }
            Req::Off { teacher, span } => {
                let t = &sc.teachers[*teacher];
                let s = &t.unavailable[*span];
                let (en, mn) = source("teachers.csv", t.line);
                Text::new(
                    format!(
                        "Teacher {} is not available {}{en}",
                        t.name,
                        span_text(sc, s, Lang::En)
                    ),
                    format!("{} багш {} боломжгүй{mn}", t.name, span_text(sc, s, Lang::Mn)),
                )
            }
            Req::Shift { class } => {
                let c = &sc.classes[*class];
                let (en, mn) = source("classes.csv", c.line);
                Text::new(
                    format!("Class {} only has periods {}-{}{en}", c.name, c.first + 1, c.last + 1),
                    format!(
                        "{} анги зөвхөн {}-{}-р цагт хичээллэнэ{mn}",
                        c.name,
                        c.first + 1,
                        c.last + 1
                    ),
                )
            }
            Req::ClassDay { class } => {
                let c = &sc.classes[*class];
                let k = c.max_per_day.unwrap_or(0);
                let (en, mn) = source("classes.csv", c.line);
                Text::new(
                    format!("Class {} has at most {} a day{en}", c.name, Lang::En.hours(k)),
                    format!("{} анги өдөрт дээд тал нь {k} цагтай{mn}", c.name),
                )
            }
            Req::TeacherDay { teacher } => {
                let t = &sc.teachers[*teacher];
                let k = t.max_per_day.unwrap_or(0);
                let (en, mn) = source("teachers.csv", t.line);
                Text::new(
                    format!("Teacher {} teaches at most {} a day{en}", t.name, Lang::En.hours(k)),
                    format!("{} багш өдөрт дээд тал нь {k} цаг заана{mn}", t.name),
                )
            }
            Req::Fixed { index } => {
                let f = &sc.fixed[*index];
                let l = &sc.lessons[f.lesson];
                let (en, mn) = source("fixed.csv", f.line);
                let (d, n) = (f.day, f.period + 1);
                // Two fixed lessons often clash because of the teacher.
                let who: Vec<&str> =
                    l.teachers.iter().map(|&t| sc.teachers[t].name.as_str()).collect();
                let who = who.join(" + ");
                let (a, b) = if who.is_empty() {
                    (String::new(), String::new())
                } else {
                    (format!(" (teacher {who})"), format!(" ({who} багш)"))
                };
                let (class, subject) = (&l.class_text, &l.subject);
                let (day_en, day_mn) = (day_name(d, Lang::En), day_name(d, Lang::Mn));
                Text::new(
                    format!("{class}, {subject}{a} is fixed on {day_en}, period {n}{en}"),
                    format!("{class}, {subject}{b} хичээлийг {day_mn} гарагийн {n}-р цагт тогтоосон{mn}"),
                )
            }
            Req::Other => Text::new("another requirement", "өөр шаардлага"),
        },
    }
}

fn span_text(sc: &School, s: &crate::input::Span, lang: Lang) -> String {
    let all_day = s.from == 0 && s.to + 1 == sc.periods;
    let periods = match (s.from == s.to, lang) {
        _ if all_day => String::new(),
        (true, Lang::En) => format!(", period {}", s.from + 1),
        (false, Lang::En) => format!(", periods {}-{}", s.from + 1, s.to + 1),
        (true, Lang::Mn) => format!(" {}-р цагт", s.from + 1),
        (false, Lang::Mn) => format!(" {}-{}-р цагт", s.from + 1, s.to + 1),
    };
    match (s.day, lang) {
        (Some(d), Lang::En) => format!("on {}{periods}", day_name(d, lang)),
        (None, Lang::En) => format!("on any day{periods}"),
        (Some(d), Lang::Mn) if all_day => format!("{} гарагт", day_name(d, lang)),
        (Some(d), Lang::Mn) => format!("{} гарагийн{periods}", day_name(d, lang)),
        (None, Lang::Mn) => format!("өдөр бүр{periods}"),
    }
}

impl Conflict {
    /// One sentence on what is wrong.
    pub fn headline(&self, sc: &School) -> Text {
        let (need, fits) = self.count.unwrap_or((0, 0));
        match self.cause {
            Cause::Teacher(t) => {
                let n = &sc.teachers[t].name;
                Text::new(
                    format!("Teacher {n}: the lessons below need {}, but at most {fits} can be placed.", Lang::En.hours(need)),
                    format!("{n} багш: доорх хичээлүүдэд {need} цаг хэрэгтэй, гэтэл дээд тал нь {fits} цаг багтана."),
                )
            }
            Cause::Class(c) => {
                let n = &sc.classes[c].name;
                Text::new(
                    format!("Class {n}: the lessons below need {}, but at most {fits} can be placed.", Lang::En.hours(need)),
                    format!("{n} анги: доорх хичээлүүдэд {need} цаг хэрэгтэй, гэтэл дээд тал нь {fits} цаг багтана."),
                )
            }
            Cause::Rooms => Text::new(
                format!("Not enough rooms: the lessons below need {}, but at most {fits} can be placed.", Lang::En.hours(need)),
                format!("Өрөө хүрэлцэхгүй: доорх хичээлүүдэд {need} цаг хэрэгтэй, гэтэл дээд тал нь {fits} цаг багтана."),
            ),
            Cause::Search => Text::new(
                "These requirements cannot all be met at the same time.",
                "Доорх шаардлагуудыг бүгдийг нь зэрэг биелүүлэх боломжгүй.",
            ),
        }
    }

    pub fn lines(&self, p: &Problem, sc: &School) -> Vec<Text> {
        let rooms = self.items.iter().any(|i| matches!(i, Item::Rooms(_)));
        self.items.iter().map(|i| describe(p, sc, i, rooms)).collect()
    }
}
