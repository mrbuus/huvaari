//! The curriculum-based course timetabling problem of the Second International
//! Timetabling Competition (ITC-2007, track 3): `.ctt` input, competition
//! output. Used for benchmarking against published results.
//!
//! Costs (Di Gaspero, McCollum, Schaerf 2007): 1 per student without a seat,
//! 5 per missing working day, 2 per isolated lecture of a curriculum, 1 per
//! extra room of a course.

use crate::problem::{Block, Course, Person, Problem, Req};

pub struct Instance {
    pub problem: Problem,
    pub courses: Vec<String>,
    pub rooms: Vec<String>,
}

pub fn parse(text: &str) -> Result<Instance, String> {
    let mut head = std::collections::HashMap::new();
    let mut section = "";
    let (mut courses, mut rooms, mut curricula, mut off) = (vec![], vec![], vec![], vec![]);
    for (i, line) in text.lines().enumerate() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let bad = || format!("line {}: cannot read '{line}'", i + 1);
        match f[..] {
            [] => {}
            ["END."] => break,
            [s @ ("COURSES:" | "ROOMS:" | "CURRICULA:" | "UNAVAILABILITY_CONSTRAINTS:")] => {
                section = s
            }
            [k, v] if section.is_empty() => {
                head.insert(k.trim_end_matches(':').to_string(), v.to_string());
            }
            _ => match section {
                "COURSES:" if f.len() == 5 => courses.push(f),
                "ROOMS:" if f.len() == 2 => rooms.push(f),
                "CURRICULA:" if f.len() >= 2 => curricula.push(f),
                "UNAVAILABILITY_CONSTRAINTS:" if f.len() == 3 => off.push(f),
                _ => return Err(bad()),
            },
        }
    }
    let num = |s: &str| s.parse::<usize>().map_err(|_| format!("'{s}' is not a number"));
    let get = |k: &str| num(head.get(k).ok_or(format!("no '{k}' in the header"))?);
    let (days, periods) = (get("Days")?, get("Periods_per_day")?);
    if days == 0 || periods == 0 || periods > crate::input::MAX_PERIODS || days > 31 {
        return Err("unsupported number of days or periods".into());
    }
    let mut caps = vec![];
    for r in &rooms {
        caps.push(num(r[1])?);
    }
    let mut p = Problem {
        days,
        periods,
        rooms: rooms.len(),
        spread: 5,
        room_change: 1,
        ..Problem::default()
    };
    let mut teachers: Vec<&str> = vec![];
    for (i, c) in courses.iter().enumerate() {
        let t = teachers.iter().position(|t| *t == c[1]).unwrap_or_else(|| {
            teachers.push(c[1]);
            p.people.push(Person::default());
            teachers.len() - 1
        });
        let students = num(c[4])?;
        p.courses.push(Course {
            hours: num(c[2])?,
            min_days: num(c[3])?,
            people: vec![t],
            rooms: (0..rooms.len()).collect(),
            room_cost: caps.iter().map(|&k| students.saturating_sub(k) as u32).collect(),
            hour_cost: vec![0; days * periods],
            ..Course::default()
        });
        p.reqs.push(Req::Hours { lesson: i });
    }
    let find =
        |n: &str| courses.iter().position(|c| c[0] == n).ok_or(format!("unknown course '{n}'"));
    for q in &curricula {
        if num(q[1])? != q.len() - 2 {
            return Err(format!("curriculum '{}' has the wrong length", q[0]));
        }
        for c in &q[2..] {
            p.courses[find(c)?].people.push(p.people.len());
        }
        p.people.push(Person { isolated: 2, ..Person::default() });
    }
    p.reqs.push(Req::Other);
    for u in &off {
        let (d, t) = (num(u[1])?, num(u[2])?);
        if d >= days || t >= periods {
            return Err(format!("no such period: {d} {t}"));
        }
        p.forbids.push((find(u[0])?, d * periods + t, p.courses.len()));
    }
    p.compute_allowed();
    let first = |v: &[Vec<&str>]| v.iter().map(|c| c[0].to_string()).collect();
    Ok(Instance { problem: p, courses: first(&courses), rooms: first(&rooms) })
}

pub fn write(inst: &Instance, blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        let (d, t) = (b.slot / inst.problem.periods, b.slot % inst.problem.periods);
        let room = b.room.map_or("-", |r| inst.rooms[r].as_str());
        out.push_str(&format!("{} {room} {d} {t}\n", inst.courses[b.course]));
    }
    out
}
