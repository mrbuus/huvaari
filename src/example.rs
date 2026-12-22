//! An invented but realistic school, for trying the program out and for
//! benchmarks. Teachers are called "Math 1", "Math 2", ...; nobody is real.

use crate::csv;
use crate::lang::{day_name, Lang};
use crate::rng::Rng;

struct Subject {
    en: &'static str,
    mn: &'static str,
    /// Which teachers give it.
    short: (&'static str, &'static str),
    /// Weekly hours in grades 6-9 and 10-12.
    hours: [usize; 2],
    room: Option<(&'static str, &'static str)>,
    split: bool,
    doubles: usize,
}

const fn s(
    en: &'static str,
    mn: &'static str,
    short: (&'static str, &'static str),
    hours: [usize; 2],
) -> Subject {
    Subject { en, mn, short, hours, room: None, split: false, doubles: 0 }
}

const LAB: Option<(&str, &str)> = Some(("lab", "лаборатори"));
const COMPUTERS: Option<(&str, &str)> = Some(("computers", "компьютер"));
const GYM: Option<(&str, &str)> = Some(("gym", "заал"));
const WORKSHOP: Option<(&str, &str)> = Some(("workshop", "цех"));

const SUBJECTS: [Subject; 14] = [
    s("Mongolian", "Монгол хэл", ("Mongolian", "Монгол хэл"), [3, 2]),
    s("Literature", "Уран зохиол", ("Mongolian", "Монгол хэл"), [2, 3]),
    s("Mathematics", "Математик", ("Math", "Математик"), [5, 5]),
    Subject {
        split: true, ..s("English", "Англи хэл", ("English", "Англи хэл"), [3, 4])
    },
    s("Russian", "Орос хэл", ("Russian", "Орос хэл"), [2, 1]),
    s("Physics", "Физик", ("Physics", "Физик"), [2, 3]),
    Subject { room: LAB, ..s("Chemistry", "Хими", ("Chemistry", "Хими"), [2, 2]) },
    Subject { room: LAB, ..s("Biology", "Биологи", ("Biology", "Биологи"), [2, 2]) },
    s("Geography", "Газарзүй", ("Geography", "Газарзүй"), [1, 2]),
    s("History", "Түүх", ("History", "Түүх"), [2, 2]),
    Subject {
        room: COMPUTERS,
        split: true,
        ..s("Computing", "Мэдээлэл зүй", ("Computing", "Мэдээлэл зүй"), [1, 1])
    },
    Subject {
        room: GYM, ..s("Sport", "Биеийн тамир", ("Sport", "Биеийн тамир"), [2, 2])
    },
    s("Music", "Хөгжим", ("Music", "Хөгжим"), [1, 0]),
    Subject {
        room: WORKSHOP,
        doubles: 1,
        ..s("Technology", "Технологи", ("Technology", "Технологи"), [2, 2])
    },
];

/// The files of a school with `classes` classes in two shifts.
pub fn school(classes: usize, seed: u64, lang: Lang) -> Vec<(&'static str, String)> {
    let mut rng = Rng::new(seed);
    let t = |en: &str, mn: &str| lang.pick(en, mn).to_string();
    let row = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let shift = 7;

    // Upper grades in the morning, lower grades in the afternoon.
    let letters: Vec<char> = lang.pick("abcdefghij", "абвгдеёжзи").chars().collect();
    let grades = [12, 9, 11, 8, 10, 7, 6];
    let mut list: Vec<(usize, char)> =
        (0..classes).map(|i| (grades[i % 7], letters[(i / 7) % letters.len()])).collect();
    list.sort_by_key(|&(g, l)| (std::cmp::Reverse(g), l));
    let morning = |g: usize| g >= 10;
    let widest = [true, false]
        .map(|m| list.iter().filter(|c| morning(c.0) == m).count())
        .into_iter()
        .max()
        .unwrap_or(0);

    let mut class_rows = vec![if lang == Lang::En {
        row(&["class", "students", "first_period", "last_period", "max_per_day"])
    } else {
        row(&["анги", "сурагч", "эхний_цаг", "сүүлийн_цаг", "өдөрт_дээд"])
    }];
    for &(g, l) in &list {
        let first = if morning(g) { 1 } else { shift + 1 };
        class_rows.push(vec![
            format!("{g}{l}"),
            (26 + rng.below(10)).to_string(),
            first.to_string(),
            (first + shift - 1).to_string(),
            "7".into(),
        ]);
    }

    // Teachers take classes until they have about twenty hours, one shift each
    // where possible.
    let mut lesson_rows = vec![if lang == Lang::En {
        row(&["class", "subject", "teacher", "hours", "doubles", "room", "unwanted"])
    } else {
        row(&["анги", "хичээл", "багш", "цаг", "давхар", "өрөө", "тааламжгүй"])
    }];
    let mut teachers: Vec<String> = vec![];
    let mut staff: std::collections::BTreeMap<&str, Vec<usize>> = Default::default();
    for sub in &SUBJECTS {
        let short = lang.pick(sub.short.0, sub.short.1);
        for &(g, l) in &list {
            let hours = sub.hours[usize::from(g >= 10)];
            if hours == 0 {
                continue;
            }
            let class = format!("{g}{l}");
            let audiences = if sub.split {
                vec![format!("{class}/1"), format!("{class}/2")]
            } else {
                vec![class]
            };
            // The two halves of a class have lessons at once, so they need
            // different teachers.
            let mut busy = None;
            for a in audiences {
                let loads = staff.entry(short).or_default();
                let i = match (0..loads.len()).find(|&i| loads[i] + hours <= 20 && busy != Some(i))
                {
                    Some(i) => i,
                    None => {
                        loads.push(0);
                        teachers.push(format!("{short} {}", loads.len()));
                        loads.len() - 1
                    }
                };
                loads[i] += hours;
                busy = Some(i);
                // Mathematics is better not taught at the end of the shift.
                let last = if morning(g) { shift } else { 2 * shift };
                let unwanted =
                    if sub.en == "Mathematics" { format!("*:{last}") } else { String::new() };
                lesson_rows.push(vec![
                    a,
                    t(sub.en, sub.mn),
                    format!("{short} {}", i + 1),
                    hours.to_string(),
                    if sub.doubles > 0 { sub.doubles.to_string() } else { String::new() },
                    sub.room.map_or(String::new(), |r| t(r.0, r.1)),
                    unwanted,
                ]);
            }
        }
    }

    let mut teacher_rows = vec![if lang == Lang::En {
        row(&["teacher", "unavailable", "unwanted", "max_per_day"])
    } else {
        row(&["багш", "боломжгүй", "тааламжгүй", "өдөрт_дээд"])
    }];
    for name in &teachers {
        let day = |r: &mut Rng| day_name(r.below(5), lang).to_string();
        // One in five has a morning or an afternoon off, others have wishes.
        // The first of each subject is always there (they have fixed lessons).
        let off = match rng.below(10) {
            _ if name.ends_with(" 1") => String::new(),
            0 => format!("{}:1-{shift}", day(&mut rng)),
            1 => format!("{}:{}-{}", day(&mut rng), shift + 1, 2 * shift),
            _ => String::new(),
        };
        let wish = if rng.chance(0.3) {
            format!("{}:{}", day(&mut rng), 1 + rng.below(2 * shift))
        } else {
            String::new()
        };
        teacher_rows.push(vec![name.clone(), off, wish, "8".into()]);
    }

    let mut room_rows = vec![if lang == Lang::En {
        row(&["room", "type", "capacity"])
    } else {
        row(&["өрөө", "төрөл", "багтаамж"])
    }];
    for i in 0..widest + 1 {
        room_rows.push(vec![
            format!("{}{:02}", 2 + i / 12, 1 + i % 12),
            String::new(),
            "36".into(),
        ]);
    }
    let special = [
        (LAB, "Lab", "Лаборатори", 2 + widest / 5, "36"),
        (COMPUTERS, "Computer room", "Компьютерийн өрөө", 1 + widest / 6, "20"),
        (GYM, "Gym", "Спорт заал", 1 + widest / 8, ""),
        (WORKSHOP, "Workshop", "Цех", 1 + widest / 8, "36"),
    ];
    for (kind, en, mn, n, cap) in special {
        for i in 1..=n {
            let kind = kind.map_or(String::new(), |k| t(k.0, k.1));
            room_rows.push(vec![format!("{} {i}", lang.pick(en, mn)), kind, cap.into()]);
        }
    }

    let mut times = vec![];
    for (start, n) in [(8 * 60, shift), (13 * 60 + 40, shift)] {
        for i in 0..n {
            let a = start + i * 45;
            let b = a + 40;
            times.push(format!("{:02}:{:02}-{:02}:{:02}", a / 60, a % 60, b / 60, b % 60));
        }
    }
    let settings = vec![
        if lang == Lang::En {
            row(&["key", "value"])
        } else {
            row(&["түлхүүр", "утга"])
        },
        vec![t("school", "сургууль"), t("Example School", "Жишээ сургууль")],
        vec![t("language", "хэл"), t("en", "mn")],
        vec![t("days", "өдөр"), "5".into()],
        vec![t("periods", "цаг"), (2 * shift).to_string()],
        vec![t("period_times", "цагийн_хуваарь"), times.join("|")],
    ];

    // Two class teachers want to open the week with their own class.
    let mut fixed_rows = vec![if lang == Lang::En {
        row(&["class", "subject", "day", "period"])
    } else {
        row(&["анги", "хичээл", "өдөр", "цаг"])
    }];
    for (&(g, l), subject) in list.iter().zip([t("History", "Түүх"), t("Mathematics", "Математик")])
    {
        let first = if morning(g) { 1 } else { shift + 1 };
        fixed_rows.push(vec![
            format!("{g}{l}"),
            subject,
            day_name(0, lang).into(),
            first.to_string(),
        ]);
    }

    vec![
        ("settings.csv", csv::write(&settings)),
        ("classes.csv", csv::write(&class_rows)),
        ("teachers.csv", csv::write(&teacher_rows)),
        ("rooms.csv", csv::write(&room_rows)),
        ("lessons.csv", csv::write(&lesson_rows)),
        ("fixed.csv", csv::write(&fixed_rows)),
    ]
}
