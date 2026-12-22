//! Timetabling against exhaustive search and the independent checker.

use huvaari::anneal::{self, Budget};
use huvaari::check::check;
use huvaari::engine::{solve, OldHour, Options, Solution};
use huvaari::explain::{explain, Conflict, Item};
use huvaari::input::{self, Entry, Files, School};
use huvaari::problem::{compile, entries, Problem, Req};
use huvaari::rng::Rng;
use std::time::{Duration, Instant};

fn school(files: &[(&str, String)]) -> School {
    let get = |n: &str| files.iter().find(|f| f.0 == n).map(|f| f.1.clone().into_bytes());
    let f = Files {
        settings: get("settings.csv"),
        classes: get("classes.csv"),
        teachers: get("teachers.csv"),
        rooms: get("rooms.csv"),
        lessons: get("lessons.csv"),
        fixed: get("fixed.csv"),
    };
    let (s, issues) = input::parse(&f);
    s.unwrap_or_else(|| panic!("{issues:?}\n{files:?}"))
}

/// A tiny random school, small enough to try every timetable.
fn tiny(rng: &mut Rng) -> Vec<(&'static str, String)> {
    let days = 1 + rng.below(2);
    let periods = 2 + rng.below(3);
    let day = |r: &mut Rng| ["Mon", "Tue"][r.below(days)];
    let mut classes = "class,students,first_period,last_period,max_per_day\n".to_string();
    for c in ["a", "b"] {
        let first = 1 + rng.below(4) / 3;
        let max = if rng.chance(0.2) { (1 + rng.below(periods)).to_string() } else { "".into() };
        let size = 10 + 10 * rng.below(3);
        classes += &format!("{c},{size},{first},,{max}\n");
    }
    let mut teachers = "teacher,unavailable,unwanted,max_per_day\n".to_string();
    for t in ["x", "y", "z"] {
        let off = match rng.below(4) {
            0 => format!("{}:{}", day(rng), 1 + rng.below(periods)),
            1 => format!("*:{}", 1 + rng.below(periods)),
            _ => String::new(),
        };
        let bad = if rng.chance(0.3) { format!("*:{}", 1 + rng.below(periods)) } else { "".into() };
        let max = if rng.chance(0.2) { (1 + rng.below(periods)).to_string() } else { "".into() };
        teachers += &format!("{t},{off},{bad},{max}\n");
    }
    let mut rooms = "room,type,capacity\n".to_string();
    for (r, kind) in [("r1", ""), ("r2", ""), ("r3", "lab")] {
        if r == "r1" || rng.chance(0.7) {
            rooms += &format!("{r},{kind},{}\n", [15, 30, 60][rng.below(3)].max(30));
        }
    }
    let lab = rooms.contains("lab");
    let mut lessons = "class,subject,teacher,hours,doubles,room\n".to_string();
    let mut fixed = "class,subject,day,period\n".to_string();
    let n = 2 + rng.below(3);
    let mut hours_left = 6;
    for i in 0..n {
        let class = ["a", "b", "a/1", "a/2", "b/1", "b/2", "a/q:1", "a"][rng.below(8)];
        let hours = (1 + rng.below(3)).min(hours_left).min(days * periods);
        if hours == 0 {
            break;
        }
        hours_left -= hours;
        let doubles = if hours >= 2 && rng.chance(0.4) { 1 } else { 0 };
        let teacher = ["x", "y", "z", "x+y"][rng.below(4)];
        let room = match rng.below(6) {
            0 if lab => "lab",
            1 if lab => "lab|r1",
            2 => "r1",
            3 => "-",
            _ => "",
        };
        lessons += &format!("{class},s{i},{teacher},{hours},{doubles},{room}\n");
        if rng.chance(0.2) {
            fixed += &format!("{class},s{i},{},{}\n", day(rng), 1 + rng.below(periods));
        }
    }
    vec![
        ("settings.csv", format!("key,value\ndays,{days}\nperiods,{periods}\n")),
        ("classes.csv", classes),
        ("teachers.csv", teachers),
        ("rooms.csv", rooms),
        ("lessons.csv", lessons),
        ("fixed.csv", fixed),
    ]
}

/// Try every placement hour by hour; validity and score come from the checker
/// alone, with a plain clash test in between to keep it fast enough.
fn exhaustive(sc: &School) -> Option<i64> {
    fn go(sc: &School, hours: &[usize], placed: &mut Vec<Entry>, best: &mut Option<i64>) {
        let Some(&lesson) = hours.first() else {
            let r = check(sc, placed, None);
            if r.errors.is_empty() {
                *best = Some(best.map_or(r.total(), |b| b.min(r.total())));
            }
            return;
        };
        let l = &sc.lessons[lesson];
        let rooms: Vec<Option<usize>> = if l.rooms.is_empty() {
            vec![None]
        } else {
            l.rooms.iter().map(|&r| Some(r)).collect()
        };
        for day in 0..sc.days {
            for period in 0..sc.periods {
                // Hours of one lesson are interchangeable: place them in order.
                if let Some(p) = placed.last() {
                    if p.lesson == lesson && (p.day, p.period) >= (day, period) {
                        continue;
                    }
                }
                let clash = placed.iter().any(|p| {
                    let o = &sc.lessons[p.lesson];
                    (p.day, p.period) == (day, period)
                        && o.teachers.iter().any(|t| l.teachers.contains(t))
                });
                if clash {
                    continue;
                }
                for &room in &rooms {
                    let taken = |p: &Entry| {
                        room.is_some() && p.room == room && (p.day, p.period) == (day, period)
                    };
                    if placed.iter().any(taken) {
                        continue;
                    }
                    placed.push(Entry { lesson, day, period, room });
                    go(sc, &hours[1..], placed, best);
                    placed.pop();
                }
            }
        }
    }
    let hours: Vec<usize> =
        (0..sc.lessons.len()).flat_map(|i| vec![i; sc.lessons[i].hours]).collect();
    let mut best = None;
    go(sc, &hours, &mut vec![], &mut best);
    best
}

fn too_big(sc: &School) -> bool {
    let mut n = 1f64;
    for l in &sc.lessons {
        for _ in 0..l.hours {
            n *= (sc.days * sc.periods * l.rooms.len().max(1)) as f64;
        }
        n /= (1..=l.hours).product::<usize>() as f64;
    }
    n > 60_000.0
}

fn quick(steps: u64, seed: u64) -> Options {
    Options { budget: Budget::Steps(steps), seed, ..Options::default() }
}

fn run(p: &Problem, keep: &[OldHour], o: &Options) -> Solution {
    solve(p, keep, o, &mut |_| {})
}

/// The user's data with only the requirements of a conflict left in force.
fn relaxed(sc: &School, p: &Problem, items: &[Item], drop: Option<&Item>) -> School {
    let on = |i: &Item| items.contains(i) && Some(i) != drop;
    let req = |want: Req| p.reqs.iter().position(|r| *r == want).is_some_and(|i| on(&Item::Req(i)));
    let mut s = sc.clone();
    for (t, x) in s.teachers.iter_mut().enumerate() {
        let mut span = 0;
        x.unavailable.retain(|_| {
            span += 1;
            req(Req::Off { teacher: t, span: span - 1 })
        });
        if !req(Req::TeacherDay { teacher: t }) {
            x.max_per_day = None;
        }
    }
    for (c, x) in s.classes.iter_mut().enumerate() {
        if !req(Req::Shift { class: c }) {
            (x.first, x.last) = (0, sc.periods - 1);
        }
        if !req(Req::ClassDay { class: c }) {
            x.max_per_day = None;
        }
    }
    let kept: Vec<usize> =
        (0..sc.lessons.len()).filter(|&l| req(Req::Hours { lesson: l })).collect();
    // A fixed hour of a lesson that is not required stays as a lesson of its own.
    let fixed: Vec<usize> = (0..sc.fixed.len()).filter(|&i| req(Req::Fixed { index: i })).collect();
    s.lessons = vec![];
    s.fixed = vec![];
    for (l, lesson) in sc.lessons.iter().enumerate() {
        let pins: Vec<_> = fixed.iter().map(|&i| &sc.fixed[i]).filter(|f| f.lesson == l).collect();
        let mut lesson = lesson.clone();
        if !kept.contains(&l) {
            if pins.is_empty() || lesson.doubles > 0 {
                continue;
            }
            lesson.hours = pins.len();
        }
        for f in pins {
            s.fixed.push(huvaari::input::Fixed { lesson: s.lessons.len(), ..f.clone() });
        }
        s.lessons.push(lesson);
    }
    // Rooms: a set not named in the conflict has as many as anyone likes.
    let limited: Vec<&Vec<usize>> = items
        .iter()
        .filter(|i| Some(*i) != drop)
        .filter_map(|i| if let Item::Rooms(r) = i { Some(r) } else { None })
        .collect();
    for l in &mut s.lessons {
        if !limited.iter().any(|set| l.rooms.iter().all(|r| set.contains(r))) {
            l.rooms = vec![];
        }
    }
    s
}

fn assert_conflict_is_real(sc: &School, p: &Problem, c: &Conflict) {
    let core = relaxed(sc, p, &c.items, None);
    assert!(!core.lessons.is_empty());
    if !too_big(&core) {
        assert_eq!(exhaustive(&core), None, "not a conflict: {:?}\n{sc:?}", c.items);
    }
    if c.minimal {
        for x in &c.items {
            let less = relaxed(sc, p, &c.items, Some(x));
            if !less.lessons.is_empty() && !too_big(&less) {
                assert!(exhaustive(&less).is_some(), "{x:?} is not needed: {:?}\n{sc:?}", c.items);
            }
        }
    }
}

#[test]
fn small_schools_against_exhaustive_search() {
    let mut rng = Rng::new(11);
    let (mut yes, mut no, mut optimal) = (0, 0, 0);
    for round in 0..2500u64 {
        let files = tiny(&mut rng);
        let sc = school(&files);
        if too_big(&sc) {
            continue;
        }
        let truth = exhaustive(&sc);
        let p = compile(&sc, None).unwrap();
        match run(&p, &[], &quick(3000, round)) {
            Solution::Found(b, cost) => {
                let e = entries(&p, &b);
                let r = check(&sc, &e, None);
                assert!(r.errors.is_empty(), "{:?}\n{files:?}", r.errors);
                assert_eq!(r.total(), cost, "score differs\n{files:?}");
                let best = truth.unwrap_or_else(|| panic!("should be impossible\n{files:?}"));
                assert!(cost >= best);
                optimal += usize::from(cost == best);
                yes += 1;
            }
            Solution::Impossible => {
                assert_eq!(truth, None, "a timetable exists\n{files:?}");
                let list = explain(&p, &sc, 3, Instant::now() + Duration::from_secs(20));
                assert!(!list.is_empty());
                for c in &list {
                    assert!(c.minimal);
                    assert_conflict_is_real(&sc, &p, c);
                }
                no += 1;
            }
            Solution::Unknown => panic!("undecided"),
        }
    }
    println!("{yes} solvable ({optimal} solved to optimality), {no} impossible");
    assert!(yes > 400 && no > 200, "unbalanced: {yes} / {no}");
    assert!(optimal * 100 >= yes * 95, "only {optimal} of {yes} optimal");
}

fn example(classes: usize, seed: u64) -> School {
    let lang = if seed % 2 == 0 { huvaari::lang::Lang::En } else { huvaari::lang::Lang::Mn };
    school(&huvaari::example::school(classes, seed, lang))
}

#[test]
fn realistic_schools_pass_the_independent_check() {
    for (classes, seed) in [(3, 1), (6, 2), (10, 3), (14, 4)] {
        let sc = example(classes, seed);
        let p = compile(&sc, None).unwrap();
        let Solution::Found(b, cost) = run(&p, &[], &quick(100_000, seed)) else {
            panic!("no timetable for {classes} classes")
        };
        let e = entries(&p, &b);
        let r = check(&sc, &e, None);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(r.total(), cost);
        // Written and read back, it is the same timetable.
        let text = input::write_timetable(&sc, &e, huvaari::lang::Lang::Mn);
        assert_eq!(input::parse_timetable(&sc, text.as_bytes(), false).unwrap(), (e, 0));
    }
}

#[test]
fn a_change_moves_few_lessons() {
    let mut sc = example(8, 2);
    let p = compile(&sc, None).unwrap();
    let Solution::Found(b, _) = run(&p, &[], &quick(200_000, 1)) else { panic!() };
    let old = entries(&p, &b);
    // Nothing changed: nothing moves.
    let hours: Vec<_> =
        old.iter().map(|e| (e.lesson, e.day * sc.periods + e.period, e.room)).collect();
    let p = compile(&sc, Some(&old)).unwrap();
    let Solution::Found(b, _) = run(&p, &hours, &quick(100_000, 1)) else { panic!() };
    let same = entries(&p, &b);
    assert_eq!(check(&sc, &same, Some(&old)).parts[6].count, 0);

    // A teacher can no longer come on one day.
    let busy = old.iter().find(|e| !sc.lessons[e.lesson].teachers.is_empty()).unwrap();
    let t = sc.lessons[busy.lesson].teachers[0];
    let hit = |e: &&Entry| sc.lessons[e.lesson].teachers.contains(&t) && e.day == busy.day;
    let affected = old.iter().filter(hit).count();
    let last = sc.periods - 1;
    sc.teachers[t].unavailable.push(input::Span {
        text: "off".into(),
        day: Some(busy.day),
        from: 0,
        to: last,
    });
    let p = compile(&sc, Some(&old)).unwrap();
    let Solution::Found(b, _) = run(&p, &hours, &quick(100_000, 1)) else { panic!() };
    let new = entries(&p, &b);
    let r = check(&sc, &new, Some(&old));
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let moved = r.parts[6].count;
    assert!(moved >= affected && moved <= 4 * affected, "{moved} moved, {affected} affected");
}

#[test]
fn checker_notices_every_kind_of_damage() {
    let sc = example(4, 2);
    let p = compile(&sc, None).unwrap();
    let Solution::Found(b, _) = run(&p, &[], &quick(20_000, 1)) else { panic!() };
    let good = entries(&p, &b);
    let bad = |f: &dyn Fn(&mut Vec<Entry>)| {
        let mut t = good.clone();
        f(&mut t);
        assert!(!check(&sc, &t, None).errors.is_empty());
    };
    bad(&|t| {
        t.pop();
    });
    bad(&|t| t.push(t[0]));
    bad(&|t| t[3].room = None);
    // Any single hour moved onto another hour of the same class clashes.
    let class = |e: &Entry| &sc.lessons[e.lesson].audience[0];
    for i in 0..good.len() {
        let j = (0..good.len()).find(|&j| {
            j != i
                && class(&good[j]).class == class(&good[i]).class
                && class(&good[j]).group.is_none()
        });
        let j = j.unwrap();
        bad(&|t| (t[i].day, t[i].period) = (t[j].day, t[j].period));
    }
}

#[test]
fn steps_make_runs_repeatable() {
    let sc = example(6, 4);
    let p = compile(&sc, None).unwrap();
    let go = |threads| {
        let o = Options { threads, ..quick(50_000, 9) };
        let Solution::Found(b, c) = run(&p, &[], &o) else { panic!() };
        (entries(&p, &b), c)
    };
    assert_eq!(go(1), go(1));
    assert_eq!(go(2), go(2));
    assert!(go(2).1 <= go(1).1);
}

#[test]
fn incremental_cost_matches_full_recount() {
    let sc = example(5, 6);
    let p = compile(&sc, None).unwrap();
    let Solution::Found(b, _) = run(&p, &[], &quick(0, 1)) else { panic!() };
    for seed in 0..5 {
        let (best, cost) = anneal::anneal(&p, &b, Budget::Steps(30_000), seed, &mut |_, _| {});
        assert_eq!(cost, anneal::cost(&p, &best));
    }
}
