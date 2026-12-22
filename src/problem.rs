//! The solver's view of a timetabling problem: courses, the people that can
//! only be in one place at a time, and numbered requirements.

use crate::input::{Entry, School};
use crate::lang::Text;

/// Index into `Problem::reqs`.
pub type ReqId = usize;

/// Something the user asked for. Every hard rule in the encoding carries the
/// requirement it comes from, so conflicts can be told in the user's terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Req {
    /// All hours of a lesson are taught.
    Hours {
        lesson: usize,
    },
    /// One entry of a teacher's `unavailable` list.
    Off {
        teacher: usize,
        span: usize,
    },
    /// A class only has lessons in its shift.
    Shift {
        class: usize,
    },
    ClassDay {
        class: usize,
    },
    TeacherDay {
        teacher: usize,
    },
    Fixed {
        index: usize,
    },
    /// Used by benchmark imports, which are never explained.
    Other,
}

#[derive(Debug, Clone, Default)]
pub struct Course {
    pub hours: usize,
    pub doubles: usize,
    /// Indices into `Problem::people`; teachers come first.
    pub people: Vec<usize>,
    /// Rooms that suit; empty when no room is needed.
    pub rooms: Vec<usize>,
    /// Cost per hour for each entry of `rooms`.
    pub room_cost: Vec<u32>,
    /// Cost of teaching in a slot.
    pub hour_cost: Vec<u32>,
    /// Fewer distinct days than this cost `Problem::spread` each.
    pub min_days: usize,
    /// Usable periods per day, as bit masks.
    pub allowed: Vec<u32>,
}

/// A teacher, or a kind of student: one choice of group in every division of
/// a class. Two lessons clash exactly when they share one of these.
#[derive(Debug, Clone, Default)]
pub struct Person {
    pub gap: u32,
    pub isolated: u32,
    pub late: u32,
    /// Where the day starts, for `late`.
    pub first: usize,
    pub max_per_day: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Problem {
    pub days: usize,
    pub periods: usize,
    pub rooms: usize,
    pub courses: Vec<Course>,
    pub people: Vec<Person>,
    pub spread: u32,
    pub room_change: u32,
    /// The first `courses.len()` entries are the `Hours` of each course.
    pub reqs: Vec<Req>,
    /// (course, slot, requirement)
    pub forbids: Vec<(usize, usize, ReqId)>,
    pub pins: Vec<(usize, usize, ReqId)>,
    /// (person, periods, requirement)
    pub day_limits: Vec<(usize, usize, ReqId)>,
}

/// A block of one or two consecutive periods with its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub course: usize,
    pub len: usize,
    pub slot: usize,
    pub room: Option<usize>,
}

impl Problem {
    pub fn slots(&self) -> usize {
        self.days * self.periods
    }

    /// Derive `Course::allowed` from `forbids`.
    pub fn compute_allowed(&mut self) {
        let full = (1u32 << self.periods) - 1;
        for c in &mut self.courses {
            c.allowed = vec![full; self.days];
        }
        for &(c, s, _) in &self.forbids {
            self.courses[c].allowed[s / self.periods] &= !(1 << (s % self.periods));
        }
    }

    pub fn courses_of(&self, person: usize) -> Vec<usize> {
        (0..self.courses.len()).filter(|&c| self.courses[c].people.contains(&person)).collect()
    }
}

/// The most kinds of student a class may have; reached only with several
/// divisions of many groups each.
const MAX_KINDS: usize = 64;

/// Translate a school. `keep` is an earlier timetable to stay close to.
pub fn compile(sc: &School, keep: Option<&[Entry]>) -> Result<Problem, Text> {
    let w = &sc.weights;
    let mut p = Problem {
        days: sc.days,
        periods: sc.periods,
        rooms: sc.rooms.len(),
        spread: w.spread,
        room_change: w.room_change,
        ..Problem::default()
    };
    let slots = p.slots();
    let day_period = |s: usize| (s / sc.periods, s % sc.periods);
    p.reqs = (0..sc.lessons.len()).map(|lesson| Req::Hours { lesson }).collect();

    for (i, l) in sc.lessons.iter().enumerate() {
        let mut hour_cost = vec![0; slots];
        for (s, cost) in hour_cost.iter_mut().enumerate() {
            let (d, t) = day_period(s);
            let hit = |spans: &[crate::input::Span]| spans.iter().any(|x| x.covers(d, t));
            *cost += w.unwanted * u32::from(hit(&l.unwanted));
            for &x in &l.teachers {
                *cost += w.unwanted * u32::from(hit(&sc.teachers[x].unwanted));
            }
        }
        let mut room_cost = vec![0; l.rooms.len()];
        let old: Vec<&Entry> = keep.unwrap_or(&[]).iter().filter(|e| e.lesson == i).collect();
        if !old.is_empty() {
            for (s, cost) in hour_cost.iter_mut().enumerate() {
                let same = old.iter().any(|e| (e.day, e.period) == day_period(s));
                *cost += w.moved * u32::from(!same);
            }
            for (r, cost) in l.rooms.iter().zip(&mut room_cost) {
                *cost = w.room_change * u32::from(!old.iter().any(|e| e.room == Some(*r)));
            }
        }
        p.courses.push(Course {
            hours: l.hours,
            doubles: l.doubles,
            people: l.teachers.clone(),
            rooms: l.rooms.clone(),
            room_cost,
            hour_cost,
            min_days: (l.hours - l.doubles).min(sc.days),
            allowed: vec![],
        });
    }

    for (t, x) in sc.teachers.iter().enumerate() {
        p.people.push(Person {
            gap: w.teacher_gap,
            max_per_day: x.max_per_day,
            ..Person::default()
        });
        for (span, sp) in x.unavailable.iter().enumerate() {
            let id = p.reqs.len();
            p.reqs.push(Req::Off { teacher: t, span });
            for (c, l) in sc.lessons.iter().enumerate() {
                if l.teachers.contains(&t) {
                    let hit = (0..slots).filter(|&s| sp.covers(day_period(s).0, day_period(s).1));
                    p.forbids.extend(hit.map(|s| (c, s, id)));
                }
            }
        }
        if let Some(k) = x.max_per_day {
            p.day_limits.push((t, k, p.reqs.len()));
            p.reqs.push(Req::TeacherDay { teacher: t });
        }
    }

    for (i, class) in sc.classes.iter().enumerate() {
        // The divisions of this class and their groups.
        let mut divs: Vec<(&str, Vec<&str>)> = vec![];
        for a in sc.lessons.iter().flat_map(|l| &l.audience) {
            let (true, Some((d, g))) = (a.class == i, &a.group) else {
                continue;
            };
            let k = divs.iter().position(|x| x.0 == d).unwrap_or_else(|| {
                divs.push((d, vec![]));
                divs.len() - 1
            });
            if !divs[k].1.contains(&g.as_str()) {
                divs[k].1.push(g);
            }
        }
        let kinds: usize = divs.iter().map(|d| d.1.len()).product();
        if kinds > MAX_KINDS {
            return Err(Text::new(
                format!("class '{}' is split in too many ways ({kinds} combinations of groups, at most {MAX_KINDS})", class.name),
                format!("'{}' ангийг хэт олон янзаар хуваасан байна (бүлгийн {kinds} хослол, дээд тал нь {MAX_KINDS})", class.name),
            ));
        }
        let base = p.people.len();
        for kind in 0..kinds {
            p.people.push(Person {
                gap: w.student_gap,
                late: w.late_start,
                first: class.first,
                max_per_day: class.max_per_day,
                isolated: 0,
            });
            for (c, l) in sc.lessons.iter().enumerate() {
                let attends = l.audience.iter().filter(|a| a.class == i).any(|a| match &a.group {
                    None => true,
                    Some((d, g)) => {
                        let mut rest = kind;
                        divs.iter().any(|(name, groups)| {
                            let mine = groups[rest % groups.len()];
                            rest /= groups.len();
                            name == d && mine == g
                        })
                    }
                });
                if attends {
                    p.courses[c].people.push(base + kind);
                }
            }
        }
        if class.first > 0 || class.last + 1 < sc.periods {
            let id = p.reqs.len();
            p.reqs.push(Req::Shift { class: i });
            for (c, l) in sc.lessons.iter().enumerate() {
                if l.audience.iter().any(|a| a.class == i) {
                    let out = (0..slots)
                        .filter(|&s| !(class.first..=class.last).contains(&day_period(s).1));
                    p.forbids.extend(out.map(|s| (c, s, id)));
                }
            }
        }
        if let Some(k) = class.max_per_day {
            let id = p.reqs.len();
            p.reqs.push(Req::ClassDay { class: i });
            p.day_limits.extend((0..kinds).map(|x| (base + x, k, id)));
        }
    }

    for (index, f) in sc.fixed.iter().enumerate() {
        p.pins.push((f.lesson, f.day * sc.periods + f.period, p.reqs.len()));
        p.reqs.push(Req::Fixed { index });
    }
    p.compute_allowed();
    Ok(p)
}

/// Blocks to single hours, sorted.
pub fn entries(p: &Problem, blocks: &[Block]) -> Vec<Entry> {
    let mut out: Vec<Entry> = blocks
        .iter()
        .flat_map(|b| {
            (b.slot..b.slot + b.len).map(move |s| Entry {
                lesson: b.course,
                day: s / p.periods,
                period: s % p.periods,
                room: b.room,
            })
        })
        .collect();
    out.sort_unstable();
    out
}
