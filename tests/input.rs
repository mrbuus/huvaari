//! Reading school folders: accepted variants, and no crash on damaged files.

use huvaari::check::check;
use huvaari::input::{self, audience_size, Files};
use huvaari::lang::Lang;
use huvaari::problem::compile;
use huvaari::rng::Rng;

fn files(classes: &str, teachers: &str, rooms: &str, lessons: &str) -> Files {
    let some = |s: &str| (!s.is_empty()).then(|| s.as_bytes().to_vec());
    Files {
        classes: some(classes),
        teachers: some(teachers),
        rooms: some(rooms),
        lessons: some(lessons),
        ..Files::default()
    }
}

#[test]
fn spreadsheet_variants_mean_the_same() {
    let a = files(
        "class,students\n7a,30\n",
        "teacher,unavailable\nT,Mon; Tue:1-3\n",
        "room,type,capacity\n101,,30\n",
        "class,subject,teacher,hours\n7a,Math,T,4\n",
    );
    // A byte order mark, semicolons, Mongolian names, Windows line ends, 4.0.
    let b = files(
        "\u{FEFF}Анги;Сурагч\r\n7a;30\r\n",
        "багш;боломжгүй\r\nt;\"Даваа; мягмар:1-3\"\r\n",
        "өрөө;төрөл;багтаамж\r\n101;;30.0\r\n\r\n",
        "АНГИ;хичээл;багш;цаг\r\n7A;Math; T ;4.0\r\n",
    );
    let (x, y) = (input::parse(&a).0.unwrap(), input::parse(&b).0.unwrap());
    assert_eq!(x.lessons[0].hours, y.lessons[0].hours);
    assert_eq!(x.lessons[0].rooms, y.lessons[0].rooms);
    let spans = |s: &input::School| {
        s.teachers[0].unavailable.iter().map(|s| (s.day, s.from, s.to)).collect::<Vec<_>>()
    };
    assert_eq!(spans(&x), spans(&y));
    assert_eq!(spans(&x), [(Some(0), 0, 7), (Some(1), 0, 2)]);
}

#[test]
fn groups_joint_lessons_and_class_names_with_a_slash() {
    let f = files(
        "class,students\n10/1,31\n10/2,20\n",
        "",
        "room,capacity\nbig,60\nsmall,16\n",
        "class,subject,teacher,hours\n10/1+10/2,Lecture,A,1\n10/1/x,English,B,1\n10/1/y,English,C,1\n",
    );
    let s = input::parse(&f).0.unwrap();
    assert_eq!(audience_size(&s, 0), 51);
    assert_eq!(audience_size(&s, 1), 16);
    assert_eq!(s.lessons[0].rooms, [0]);
    assert_eq!(s.lessons[1].rooms, [0, 1]);
    // Two kinds of student in 10/1, one in 10/2, and three teachers.
    assert_eq!(compile(&s, None).unwrap().people.len(), 6);
}

#[test]
fn too_many_students_is_an_input_error() {
    let f = files(
        "class,students\n7a,30\n",
        "",
        "room,type,capacity\n101,,30\nLab 1,lab,24\n",
        "class,subject,teacher,hours,room\n7a,Chemistry,T,2,lab\n",
    );
    let (s, issues) = input::parse(&f);
    assert!(s.is_none());
    assert!(issues[0]
        .show(Lang::En)
        .contains("30 students, but the largest suitable room holds 24"));
}

#[test]
fn wrong_encoding_is_named() {
    let mut f = files("class\n7a\n", "", "", "x");
    f.lessons = Some(vec![0xE0, 0xED, 0xE3, 0xE8]); // "анги" in windows-1251
    let (_, issues) = input::parse(&f);
    assert!(issues.iter().any(|i| i.show(Lang::En).contains("not in UTF-8")));
}

#[test]
fn html_escapes_user_text() {
    let f = files(
        "class\n<7a>\n",
        "",
        "",
        "class,subject,teacher,hours\n<7a>,\"<script>alert(\"\"1\"\")</script>\",A&B,1\n",
    );
    let s = input::parse(&f).0.unwrap();
    let t = [input::Entry { lesson: 0, day: 0, period: 0, room: None }];
    let html = huvaari::html::render(&s, &t, None, &check(&s, &t, None), Lang::En);
    assert!(!html.contains("<script") && !html.contains("<7a>") && html.contains("A&amp;B"));
}

#[test]
fn damaged_files_never_crash_the_reader() {
    let good = huvaari::example::school(3, 1, Lang::Mn);
    let mut rng = Rng::new(4);
    let mut accepted = 0;
    for _ in 0..4000 {
        let mut parts: Vec<Vec<u8>> = good.iter().map(|f| f.1.clone().into_bytes()).collect();
        for _ in 0..1 + rng.below(3) {
            let i = rng.below(parts.len());
            let p = &mut parts[i];
            let at = rng.below(p.len());
            match rng.below(4) {
                0 => p.truncate(at),
                1 => p[at] = b",;:-+/|\"\n#09"[rng.below(12)],
                2 => {
                    p.remove(at);
                }
                _ => p.insert(at, b",;:-+/|\"\n#09"[rng.below(12)]),
            }
            if p.is_empty() {
                p.push(b'\n');
            }
        }
        let mut it = parts.into_iter().map(Some);
        let mut next = || it.next().unwrap();
        let f = Files {
            settings: next(),
            classes: next(),
            teachers: next(),
            rooms: next(),
            lessons: next(),
            fixed: next(),
        };
        let (school, issues) = input::parse(&f);
        match school {
            Some(s) => {
                accepted += 1;
                let _ = compile(&s, None);
            }
            None => assert!(issues.iter().any(|i| !i.warning)),
        }
    }
    assert!(accepted > 100, "{accepted}");
}
