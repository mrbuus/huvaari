//! An independent check of a finished timetable.
//!
//! This works on the user's data (`School`) and plain hours only. It shares no
//! code with the encoder or the optimiser and prefers obvious loops to speed,
//! so a mistake there cannot hide here.

use crate::input::{Audience, Entry, School};
use crate::lang::{day_name, Lang, Text};

/// One soft goal: how often it was missed and what that costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: Text,
    pub count: usize,
    pub weight: u32,
}

#[derive(Debug, Clone)]
pub struct Report {
    /// Broken hard rules; empty for a valid timetable.
    pub errors: Vec<Text>,
    pub parts: Vec<Part>,
}

impl Report {
    pub fn total(&self) -> i64 {
        self.parts.iter().map(|p| p.count as i64 * p.weight as i64).sum()
    }
}

fn share_students(a: &Audience, b: &Audience) -> bool {
    if a.class != b.class {
        return false;
    }
    match (&a.group, &b.group) {
        (Some((d1, g1)), Some((d2, g2))) => d1 != d2 || g1 == g2,
        _ => true,
    }
}

/// Empty periods between the first and the last one.
fn gaps(mut periods: Vec<usize>) -> usize {
    periods.sort_unstable();
    periods.dedup();
    match (periods.first(), periods.last()) {
        (Some(a), Some(b)) => b - a + 1 - periods.len(),
        _ => 0,
    }
}

/// Check `t`; `old` is the earlier timetable it should resemble, if any.
pub fn check(sc: &School, t: &[Entry], old: Option<&[Entry]>) -> Report {
    let mut errors = vec![];
    let label = |i: usize| format!("{} {}", sc.lessons[i].class_text, sc.lessons[i].subject);
    let at = |e: &Entry, l: Lang| match l {
        Lang::En => format!("{}, period {}", day_name(e.day, l), e.period + 1),
        Lang::Mn => format!("{}, {}-р цаг", day_name(e.day, l), e.period + 1),
    };
    let of = |i: usize| t.iter().filter(move |e| e.lesson == i);

    for (i, l) in sc.lessons.iter().enumerate() {
        let n = of(i).count();
        if n != l.hours {
            errors.push(Text::new(
                format!("{}: {n} hours placed instead of {}", label(i), l.hours),
                format!("{}: {} цагийн оронд {n} цаг орсон", label(i), l.hours),
            ));
        }
        // Pairs of neighbouring hours in one room, taken greedily from the
        // start of each run.
        let mut pairs = 0;
        for d in 0..sc.days {
            let mut hours: Vec<(usize, Option<usize>)> =
                of(i).filter(|e| e.day == d).map(|e| (e.period, e.room)).collect();
            hours.sort_unstable();
            let mut k = 0;
            while k + 1 < hours.len() {
                if hours[k].0 + 1 == hours[k + 1].0 && hours[k].1 == hours[k + 1].1 {
                    pairs += 1;
                    k += 1;
                }
                k += 1;
            }
        }
        if pairs < l.doubles {
            errors.push(Text::new(
                format!("{}: {pairs} double lessons instead of {}", label(i), l.doubles),
                format!("{}: {} хос цагийн оронд {pairs} хос цаг орсон", label(i), l.doubles),
            ));
        }
        for e in of(i) {
            for a in &l.audience {
                let c = &sc.classes[a.class];
                if e.period < c.first || e.period > c.last {
                    errors.push(Text::new(
                        format!(
                            "{} at {} is outside the shift of class {}",
                            label(i),
                            at(e, Lang::En),
                            c.name
                        ),
                        format!(
                            "{} ({}) нь {} ангийн ээлжийн цагаас гадуур байна",
                            label(i),
                            at(e, Lang::Mn),
                            c.name
                        ),
                    ));
                }
            }
            for &x in &l.teachers {
                if sc.teachers[x].unavailable.iter().any(|s| s.covers(e.day, e.period)) {
                    let n = &sc.teachers[x].name;
                    errors.push(Text::new(
                        format!(
                            "{} at {}: teacher {n} is not available",
                            label(i),
                            at(e, Lang::En)
                        ),
                        format!("{} ({}): {n} багш боломжгүй цаг", label(i), at(e, Lang::Mn)),
                    ));
                }
            }
            let room_ok = match e.room {
                Some(r) => l.rooms.contains(&r),
                None => l.rooms.is_empty(),
            };
            if !room_ok {
                errors.push(Text::new(
                    format!(
                        "{} at {}: the room is missing or does not suit",
                        label(i),
                        at(e, Lang::En)
                    ),
                    format!("{} ({}): өрөө алга эсвэл тохирохгүй", label(i), at(e, Lang::Mn)),
                ));
            }
        }
    }

    for (k, a) in t.iter().enumerate() {
        for b in &t[..k] {
            if (a.day, a.period) != (b.day, b.period) {
                continue;
            }
            let (x, y) = (&sc.lessons[a.lesson], &sc.lessons[b.lesson]);
            let mut why: Vec<(String, String)> = vec![];
            if a.lesson == b.lesson {
                why.push(("the same lesson".into(), "нэг хичээл".into()));
            } else {
                for &p in x.teachers.iter().filter(|p| y.teachers.contains(p)) {
                    let n = &sc.teachers[p].name;
                    why.push((format!("teacher {n}"), format!("{n} багш")));
                }
                let clash =
                    x.audience.iter().find(|p| y.audience.iter().any(|q| share_students(p, q)));
                if let Some(p) = clash {
                    let n = &sc.classes[p.class].name;
                    why.push((format!("class {n}"), format!("{n} анги")));
                }
            }
            if let (Some(r), true) = (a.room, a.room == b.room) {
                let n = &sc.rooms[r].name;
                why.push((format!("room {n}"), format!("{n} өрөө")));
            }
            for (en, mn) in why {
                errors.push(Text::new(
                    format!(
                        "{}: {en} is used twice, by {} and {}",
                        at(a, Lang::En),
                        label(b.lesson),
                        label(a.lesson)
                    ),
                    format!(
                        "{}: {mn} давхардсан: {} ба {}",
                        at(a, Lang::Mn),
                        label(b.lesson),
                        label(a.lesson)
                    ),
                ));
            }
        }
    }

    for f in &sc.fixed {
        if !of(f.lesson).any(|e| (e.day, e.period) == (f.day, f.period)) {
            let e = Entry { lesson: f.lesson, day: f.day, period: f.period, room: None };
            errors.push(Text::new(
                format!("{} is not at its fixed time, {}", label(f.lesson), at(&e, Lang::En)),
                format!("{} тогтоосон цагтаа ({}) ороогүй", label(f.lesson), at(&e, Lang::Mn)),
            ));
        }
    }

    // Soft goals, and the daily limits on the way.
    let on_day = |d: usize, attends: &dyn Fn(usize) -> bool| -> Vec<usize> {
        t.iter().filter(|e| e.day == d && attends(e.lesson)).map(|e| e.period).collect()
    };
    let (mut student_gaps, mut late, mut teacher_gaps) = (0, 0, 0);
    for (x, teacher) in sc.teachers.iter().enumerate() {
        for d in 0..sc.days {
            let ps = on_day(d, &|l| sc.lessons[l].teachers.contains(&x));
            if teacher.max_per_day.is_some_and(|k| ps.len() > k) {
                let n = &teacher.name;
                errors.push(Text::new(
                    format!(
                        "teacher {n} has {} on {}",
                        Lang::En.hours(ps.len()),
                        day_name(d, Lang::En)
                    ),
                    format!("{n} багш {} гарагт {} цагтай байна", day_name(d, Lang::Mn), ps.len()),
                ));
            }
            teacher_gaps += gaps(ps);
        }
    }
    for (c, class) in sc.classes.iter().enumerate() {
        for mix in student_mixes(sc, c) {
            let attends = |l: usize| {
                sc.lessons[l]
                    .audience
                    .iter()
                    .any(|a| a.class == c && a.group.as_ref().is_none_or(|g| mix.contains(g)))
            };
            for d in 0..sc.days {
                let ps = on_day(d, &attends);
                if class.max_per_day.is_some_and(|k| ps.len() > k) {
                    let n = &class.name;
                    errors.push(Text::new(
                        format!(
                            "class {n} has {} on {}",
                            Lang::En.hours(ps.len()),
                            day_name(d, Lang::En)
                        ),
                        format!(
                            "{n} анги {} гарагт {} цагтай байна",
                            day_name(d, Lang::Mn),
                            ps.len()
                        ),
                    ));
                }
                late += ps.iter().min().map_or(0, |p| p.saturating_sub(class.first));
                student_gaps += gaps(ps);
            }
        }
    }
    errors.dedup();

    let (mut crowded, mut unwanted, mut room_changes, mut moved, mut other_room) = (0, 0, 0, 0, 0);
    for (i, l) in sc.lessons.iter().enumerate() {
        let mut days: Vec<usize> = of(i).map(|e| e.day).collect();
        days.sort_unstable();
        days.dedup();
        crowded += (l.hours - l.doubles).min(sc.days).saturating_sub(days.len());
        let mut rooms: Vec<usize> = of(i).filter_map(|e| e.room).collect();
        rooms.sort_unstable();
        rooms.dedup();
        room_changes += rooms.len().saturating_sub(1);
        for e in of(i) {
            let hit = |s: &[crate::input::Span]| s.iter().any(|s| s.covers(e.day, e.period));
            unwanted += usize::from(hit(&l.unwanted));
            unwanted += l.teachers.iter().filter(|&&x| hit(&sc.teachers[x].unwanted)).count();
            let before: Vec<&Entry> = old.unwrap_or(&[]).iter().filter(|o| o.lesson == i).collect();
            if !before.is_empty() {
                let same = before.iter().any(|o| (o.day, o.period) == (e.day, e.period));
                moved += usize::from(!same);
                let same_room = e.room.is_none() || before.iter().any(|o| o.room == e.room);
                other_room += usize::from(!same_room);
            }
        }
    }

    let w = &sc.weights;
    let part = |en: &str, mn: &str, count, weight| Part { name: Text::new(en, mn), count, weight };
    let mut parts = vec![
        part("gaps for students", "сурагчийн цонх цаг", student_gaps, w.student_gap),
        part("late starts for students", "сурагчийн хожуу эхлэх цаг", late, w.late_start),
        part("gaps for teachers", "багшийн цонх цаг", teacher_gaps, w.teacher_gap),
        part("subject crowded into few days", "нэг өдөрт бөөгнөрсөн хичээл", crowded, w.spread),
        part("unwanted hours", "тааламжгүй цаг", unwanted, w.unwanted),
        part(
            "room changes within a lesson",
            "хичээлийн өрөө солигдсон",
            room_changes,
            w.room_change,
        ),
    ];
    if old.is_some() {
        parts.push(part("hours moved", "зөөсөн цаг", moved, w.moved));
        parts.push(part("hours in a new room", "өөр өрөөнд орсон цаг", other_room, w.room_change));
    }
    Report { errors, parts }
}

/// Every combination of one group per division, as lists of (division, group).
fn student_mixes(sc: &School, class: usize) -> Vec<Vec<(String, String)>> {
    let mut mixes: Vec<Vec<(String, String)>> = vec![vec![]];
    let mut groups: Vec<(String, String)> = sc
        .lessons
        .iter()
        .flat_map(|l| &l.audience)
        .filter(|a| a.class == class)
        .filter_map(|a| a.group.clone())
        .collect();
    groups.sort();
    groups.dedup();
    for same_division in groups.chunk_by(|a, b| a.0 == b.0) {
        mixes = mixes
            .iter()
            .flat_map(|m| {
                same_division.iter().map(move |g| {
                    let mut m = m.clone();
                    m.push(g.clone());
                    m
                })
            })
            .collect();
    }
    mixes
}
