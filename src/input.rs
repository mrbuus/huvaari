//! Reading and validating a school folder of CSV files.
//!
//! All problems are collected, each with file and line, instead of stopping at
//! the first one.

use crate::csv;
use crate::lang::{parse_day, Lang, Text};
use std::collections::HashMap;
use std::path::Path;

/// More periods than this would not fit the per-day bit masks.
pub const MAX_PERIODS: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub file: String,
    pub line: usize,
    pub text: Text,
    pub warning: bool,
}

impl Issue {
    pub fn show(&self, lang: Lang) -> String {
        let place = match (self.line, lang) {
            (0, _) => self.file.clone(),
            (n, Lang::En) => format!("{} line {n}", self.file),
            (n, Lang::Mn) => format!("{} {n}-р мөр", self.file),
        };
        let kind = match (self.warning, lang) {
            (false, _) => "",
            (true, Lang::En) => "warning: ",
            (true, Lang::Mn) => "анхааруулга: ",
        };
        format!("{place}: {kind}{}", self.text.get(lang))
    }
}

/// A stretch of periods on one day, or on every day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub day: Option<usize>,
    /// 0-based, inclusive.
    pub from: usize,
    pub to: usize,
}

impl Span {
    pub fn covers(&self, day: usize, period: usize) -> bool {
        self.day.is_none_or(|d| d == day) && (self.from..=self.to).contains(&period)
    }
}

#[derive(Debug, Clone)]
pub struct Teacher {
    pub name: String,
    pub line: usize,
    pub unavailable: Vec<Span>,
    pub unwanted: Vec<Span>,
    pub max_per_day: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Room {
    pub name: String,
    pub kind: String,
    pub capacity: Option<usize>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Class {
    pub name: String,
    pub students: usize,
    /// First and last usable period, 0-based and inclusive (the shift).
    pub first: usize,
    pub last: usize,
    pub max_per_day: Option<usize>,
    pub home_room: Option<usize>,
    pub line: usize,
}

/// A whole class, or one group of it. Groups of the same division have no
/// students in common; groups of different divisions may have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audience {
    pub class: usize,
    pub group: Option<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct Lesson {
    pub line: usize,
    /// The audience as written, e.g. `10a+10b` or `10a/1`.
    pub class_text: String,
    pub audience: Vec<Audience>,
    pub subject: String,
    pub teachers: Vec<usize>,
    pub hours: usize,
    /// How many of the hours come as pairs of consecutive periods.
    pub doubles: usize,
    /// Rooms that suit, after checking capacity. Empty: no room needed.
    pub rooms: Vec<usize>,
    pub room_text: String,
    pub unwanted: Vec<Span>,
}

#[derive(Debug, Clone)]
pub struct Fixed {
    pub line: usize,
    pub lesson: usize,
    pub day: usize,
    pub period: usize,
}

/// How much each soft goal counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Weights {
    pub student_gap: u32,
    pub late_start: u32,
    pub teacher_gap: u32,
    pub spread: u32,
    pub unwanted: u32,
    pub room_change: u32,
    pub moved: u32,
}

impl Default for Weights {
    fn default() -> Weights {
        Weights {
            student_gap: 10,
            late_start: 5,
            teacher_gap: 2,
            spread: 5,
            unwanted: 3,
            room_change: 1,
            moved: 20,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct School {
    pub name: String,
    pub lang: Option<Lang>,
    pub days: usize,
    pub periods: usize,
    pub period_times: Vec<String>,
    pub weights: Weights,
    pub teachers: Vec<Teacher>,
    pub rooms: Vec<Room>,
    pub classes: Vec<Class>,
    pub lessons: Vec<Lesson>,
    pub fixed: Vec<Fixed>,
}

/// One taught hour of a finished timetable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Entry {
    pub lesson: usize,
    pub day: usize,
    pub period: usize,
    pub room: Option<usize>,
}

/// Column names: the English one first, then what else is accepted.
type Columns = &'static [&'static [&'static str]];

const CLASS: &[&str] = &["class", "анги"];
const SUBJECT: &[&str] = &["subject", "хичээл"];
const TEACHER: &[&str] = &["teacher", "багш"];
const ROOM: &[&str] = &["room", "өрөө"];
const DAY: &[&str] = &["day", "өдөр"];
const PERIOD: &[&str] = &["period", "цаг"];
const MAX_DAY: &[&str] = &["max_per_day", "өдөрт_дээд"];
const UNWANTED: &[&str] = &["unwanted", "тааламжгүй"];
const NOTE: &[&str] = &["note", "тайлбар"];

const CLASSES: Columns = &[
    CLASS,
    &["students", "сурагч"],
    &["first_period", "эхний_цаг"],
    &["last_period", "сүүлийн_цаг"],
    MAX_DAY,
    &["home_room", "үндсэн_өрөө"],
    NOTE,
];
const TEACHERS: Columns = &[TEACHER, &["unavailable", "боломжгүй"], UNWANTED, MAX_DAY, NOTE];
const ROOMS: Columns = &[ROOM, &["type", "төрөл"], &["capacity", "багтаамж"], NOTE];
const LESSONS: Columns =
    &[CLASS, SUBJECT, TEACHER, &["hours", "цаг"], &["doubles", "давхар"], ROOM, UNWANTED, NOTE];
const FIXED: Columns = &[CLASS, SUBJECT, TEACHER, DAY, PERIOD, NOTE];
const SETTINGS: Columns = &[&["key", "түлхүүр"], &["value", "утга"], NOTE];
const TIMETABLE: Columns = &[CLASS, SUBJECT, TEACHER, DAY, PERIOD, ROOM];

struct Table {
    file: &'static str,
    /// Position of each known column, if present.
    at: Vec<Option<usize>>,
    rows: Vec<csv::Row>,
}

impl Table {
    fn get<'a>(&self, row: &'a csv::Row, col: usize) -> &'a str {
        self.at[col].and_then(|i| row.cells.get(i)).map_or("", String::as_str)
    }
}

#[derive(Default)]
struct Reader {
    issues: Vec<Issue>,
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join("_")
}

/// Names compare without regard to case and inner spacing.
fn key(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = (diag + usize::from(x != *y)).min(up + 1).min(row[j] + 1);
            diag = up;
        }
    }
    row[b.len()]
}

/// "did you mean" for a name that was not found.
fn suggest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> Text {
    let name = key(name);
    // Class names like 7a and 7c are all one letter apart; do not guess there.
    let limit = name.chars().count().div_ceil(4).saturating_sub(1).min(3);
    let best = known.map(|k| (distance(&name, &key(k)), k)).min();
    match best {
        Some((d, k)) if d <= limit && limit > 0 => {
            Text::new(format!(" - did you mean '{k}'?"), format!(" - '{k}' гэж бичих гэсэн үү?"))
        }
        _ => Text::new("", ""),
    }
}

impl Reader {
    fn issue(&mut self, file: &str, line: usize, en: impl Into<String>, mn: impl Into<String>) {
        self.issues.push(Issue {
            file: file.into(),
            line,
            text: Text::new(en, mn),
            warning: false,
        });
    }

    fn warn(&mut self, file: &str, line: usize, en: impl Into<String>, mn: impl Into<String>) {
        self.issue(file, line, en, mn);
        if let Some(i) = self.issues.last_mut() {
            i.warning = true;
        }
    }

    fn table(
        &mut self,
        file: &'static str,
        bytes: &[u8],
        columns: Columns,
        needed: &[usize],
    ) -> Option<Table> {
        let text = match csv::decode(bytes) {
            Ok(t) => t,
            Err(t) => {
                self.issue(file, 0, t.en, t.mn);
                return None;
            }
        };
        let mut rows = match csv::parse(&text) {
            Ok(r) => r,
            Err((line, t)) => {
                self.issue(file, line, t.en, t.mn);
                return None;
            }
        };
        if rows.is_empty() {
            self.issue(file, 0, "the file is empty", "файл хоосон байна");
            return None;
        }
        let head = rows.remove(0);
        let mut at = vec![None; columns.len()];
        let mut good = true;
        for (i, h) in head.cells.iter().enumerate() {
            if h.is_empty() {
                continue;
            }
            match columns.iter().position(|names| names.contains(&norm(h).as_str())) {
                Some(c) if at[c].is_some() => {
                    good = false;
                    self.issue(
                        file,
                        head.line,
                        format!("column '{h}' appears twice"),
                        format!("'{h}' багана хоёр удаа байна"),
                    );
                }
                Some(c) => at[c] = Some(i),
                None => {
                    good = false;
                    let list = |k: usize| {
                        columns.iter().map(|n| n[k.min(n.len() - 1)]).collect::<Vec<_>>().join(", ")
                    };
                    self.issue(
                        file,
                        head.line,
                        format!("unknown column '{h}'; known columns: {}", list(0)),
                        format!("'{h}' гэсэн багана танигдсангүй; боломжит багана: {}", list(1)),
                    );
                }
            }
        }
        for &c in needed {
            if at[c].is_none() {
                good = false;
                self.issue(
                    file,
                    head.line,
                    format!("column '{}' is missing", columns[c][0]),
                    format!("'{}' багана алга", columns[c][columns[c].len() - 1]),
                );
            }
        }
        for r in &rows {
            if r.cells[head.cells.len().min(r.cells.len())..].iter().any(|c| !c.is_empty()) {
                good = false;
                self.issue(
                    file,
                    r.line,
                    "more fields than columns; a field with a separator inside needs quotes",
                    "баганаас олон талбар байна; дотроо таслалтай талбарыг хашилтад авна уу",
                );
            }
        }
        good.then_some(Table { file, at, rows })
    }

    /// A whole number in `lo..=hi`; an empty field gives `None`.
    fn number(
        &mut self,
        file: &str,
        line: usize,
        what: (&str, &str),
        s: &str,
        lo: usize,
        hi: usize,
    ) -> Option<usize> {
        if s.is_empty() {
            return None;
        }
        // Spreadsheets like to write 5 as 5.0.
        match s.strip_suffix(".0").unwrap_or(s).parse::<usize>() {
            Ok(n) if (lo..=hi).contains(&n) => Some(n),
            _ => {
                self.issue(
                    file,
                    line,
                    format!("{}: expected a whole number from {lo} to {hi}, found '{s}'", what.0),
                    format!("{}: {lo}-{hi} хооронд бүхэл тоо байх ёстой, '{s}' байна", what.1),
                );
                None
            }
        }
    }

    fn day(&mut self, file: &str, line: usize, s: &str, days: usize) -> Option<usize> {
        match parse_day(s) {
            Some(d) if d < days => Some(d),
            Some(_) => {
                self.issue(
                    file,
                    line,
                    format!("'{s}' is outside the {days}-day school week"),
                    format!("'{s}' нь {days} өдрийн хичээлийн долоо хоногт багтахгүй"),
                );
                None
            }
            None => {
                self.issue(
                    file,
                    line,
                    format!("'{s}' is not a day (use Mon, Tue, ... or Даваа, Мягмар, ...)"),
                    format!("'{s}' гэсэн өдөр алга (Даваа, Мягмар, ... эсвэл Mon, Tue, ...)"),
                );
                None
            }
        }
    }

    /// `Mon; Tue:3; Wed:1-3; *:7`
    fn spans(&mut self, file: &str, line: usize, s: &str, sc: &School) -> Vec<Span> {
        let mut out = vec![];
        for tok in s.split(';').map(str::trim).filter(|t| !t.is_empty()) {
            let (d, p) = match tok.split_once(':') {
                Some((d, p)) => (d.trim(), Some(p.trim())),
                None => (tok, None),
            };
            let day = if ["*", "all", "бүх"].contains(&d.to_lowercase().as_str()) {
                None
            } else {
                match self.day(file, line, d, sc.days) {
                    Some(d) => Some(d),
                    None => continue,
                }
            };
            let (from, to) = match p {
                None => (0, sc.periods - 1),
                Some(p) => {
                    let (a, b) = p.split_once('-').unwrap_or((p, p));
                    let what = ("period", "цаг");
                    let a = self.number(file, line, what, a.trim(), 1, sc.periods);
                    let b = self.number(file, line, what, b.trim(), 1, sc.periods);
                    match (a, b) {
                        (Some(a), Some(b)) if a <= b => (a - 1, b - 1),
                        (Some(_), Some(_)) => {
                            self.issue(
                                file,
                                line,
                                format!("'{tok}': the first period is after the last"),
                                format!("'{tok}': эхний цаг нь сүүлийн цагаас хойно байна"),
                            );
                            continue;
                        }
                        _ => {
                            if p.is_empty() || p.starts_with('-') || p.ends_with('-') {
                                self.issue(
                                    file,
                                    line,
                                    format!("'{tok}': write it like Mon:3 or Mon:1-3"),
                                    format!("'{tok}': Даваа:3 эсвэл Даваа:1-3 гэж бичнэ үү"),
                                );
                            }
                            continue;
                        }
                    }
                }
            };
            out.push(Span { text: tok.to_string(), day, from, to });
        }
        out
    }

    fn unique(
        &mut self,
        t: &Table,
        row: &csv::Row,
        name: &str,
        seen: &mut HashMap<String, usize>,
    ) -> bool {
        if name.is_empty() {
            self.issue(t.file, row.line, "the name is empty", "нэр хоосон байна");
            return false;
        }
        if let Some(first) = seen.get(&key(name)) {
            self.issue(
                t.file,
                row.line,
                format!("'{name}' is already on line {first}"),
                format!("'{name}' аль хэдийн {first}-р мөрөнд байна"),
            );
            return false;
        }
        seen.insert(key(name), row.line);
        true
    }

    fn settings(&mut self, sc: &mut School, bytes: Option<&[u8]>) {
        sc.days = 5;
        sc.periods = 8;
        let Some(t) = bytes.and_then(|b| self.table("settings.csv", b, SETTINGS, &[0, 1])) else {
            return;
        };
        for r in &t.rows {
            let (k, v) = (norm(t.get(r, 0)), t.get(r, 1));
            let f = t.file;
            let weight = |me: &mut Reader, slot: &mut u32| {
                if let Some(n) = me.number(f, r.line, (&k, &k), v, 0, 1000) {
                    *slot = n as u32;
                }
            };
            match k.as_str() {
                "school" | "сургууль" => sc.name = v.to_string(),
                "language" | "хэл" => match Lang::parse(v) {
                    Some(l) => sc.lang = Some(l),
                    None => self.issue(
                        f,
                        r.line,
                        format!("language '{v}': use en or mn"),
                        format!("'{v}' хэл: mn эсвэл en гэж бичнэ үү"),
                    ),
                },
                "days" | "өдөр" => {
                    if let Some(n) = self.number(f, r.line, ("days", "өдөр"), v, 1, 7) {
                        sc.days = n;
                    }
                }
                "periods" | "цаг" => {
                    let what = ("periods", "цаг");
                    if let Some(n) = self.number(f, r.line, what, v, 1, MAX_PERIODS) {
                        sc.periods = n;
                    }
                }
                "period_times" | "цагийн_хуваарь" => {
                    sc.period_times = v.split('|').map(|s| s.trim().to_string()).collect();
                }
                "weight_student_gap" | "жин_сурагчийн_цонх" => {
                    weight(self, &mut sc.weights.student_gap)
                }
                "weight_late_start" | "жин_хожуу_эхлэх" => {
                    weight(self, &mut sc.weights.late_start)
                }
                "weight_teacher_gap" | "жин_багшийн_цонх" => {
                    weight(self, &mut sc.weights.teacher_gap)
                }
                "weight_spread" | "жин_тархалт" => weight(self, &mut sc.weights.spread),
                "weight_unwanted" | "жин_тааламжгүй" => {
                    weight(self, &mut sc.weights.unwanted)
                }
                "weight_room_change" | "жин_өрөө_солих" => {
                    weight(self, &mut sc.weights.room_change)
                }
                "weight_moved" | "жин_зөөсөн" => weight(self, &mut sc.weights.moved),
                _ => self.issue(
                    f,
                    r.line,
                    format!("unknown setting '{}'", t.get(r, 0)),
                    format!("'{}' гэсэн тохиргоо алга", t.get(r, 0)),
                ),
            }
        }
        if !sc.period_times.is_empty() && sc.period_times.len() != sc.periods {
            let (a, b) = (sc.period_times.len(), sc.periods);
            self.issue(
                t.file,
                0,
                format!("period_times lists {a} periods but periods is {b}"),
                format!("period_times {a} цагтай боловч periods нь {b} байна"),
            );
        }
    }

    fn rooms(&mut self, sc: &mut School, bytes: Option<&[u8]>) {
        let Some(t) = bytes.and_then(|b| self.table("rooms.csv", b, ROOMS, &[0])) else {
            return;
        };
        let mut seen = HashMap::new();
        for r in &t.rows {
            let name = t.get(r, 0);
            if !self.unique(&t, r, name, &mut seen) {
                continue;
            }
            let what = ("capacity", "багтаамж");
            let capacity = self.number(t.file, r.line, what, t.get(r, 2), 1, 100_000);
            sc.rooms.push(Room {
                name: name.into(),
                kind: t.get(r, 1).into(),
                capacity,
                line: r.line,
            });
        }
        for r in &sc.rooms {
            // A gym called "Gym" of type "gym" is fine while it is the only one.
            let alone = sc.rooms.iter().filter(|x| key(&x.kind) == key(&r.kind)).count() == 1;
            let named_so = seen.contains_key(&key(&r.kind));
            if !r.kind.is_empty() && named_so && !(alone && key(&r.name) == key(&r.kind)) {
                self.issue(
                    t.file,
                    r.line,
                    format!("'{}' is both a room and a room type", r.kind),
                    format!("'{}' нь өрөөний нэр, төрөл хоёрт зэрэг ашиглагдсан", r.kind),
                );
            }
        }
    }

    fn classes(&mut self, sc: &mut School, bytes: Option<&[u8]>) {
        let Some(t) = bytes.and_then(|b| self.table("classes.csv", b, CLASSES, &[0])) else {
            return;
        };
        let mut seen = HashMap::new();
        for r in &t.rows {
            let name = t.get(r, 0);
            if !self.unique(&t, r, name, &mut seen) {
                continue;
            }
            let (f, p) = (t.file, sc.periods);
            let students = self.number(f, r.line, ("students", "сурагч"), t.get(r, 1), 0, 100_000);
            let first = self.number(f, r.line, ("first_period", "эхний цаг"), t.get(r, 2), 1, p);
            let last = self.number(f, r.line, ("last_period", "сүүлийн цаг"), t.get(r, 3), 1, p);
            let max = self.number(f, r.line, ("max_per_day", "өдөрт дээд"), t.get(r, 4), 1, p);
            let (first, last) = (first.unwrap_or(1) - 1, last.unwrap_or(p) - 1);
            if first > last {
                self.issue(
                    f,
                    r.line,
                    "first_period is after last_period",
                    "эхний цаг нь сүүлийн цагаас хойно байна",
                );
            }
            let home = t.get(r, 5);
            let home_room = sc.rooms.iter().position(|x| key(&x.name) == key(home));
            if !home.is_empty() && home_room.is_none() {
                let s = suggest(home, sc.rooms.iter().map(|x| x.name.as_str()));
                self.issue(
                    f,
                    r.line,
                    format!("room '{home}' is not in rooms.csv{}", s.en),
                    format!("'{home}' өрөө rooms.csv-д алга{}", s.mn),
                );
            }
            sc.classes.push(Class {
                name: name.into(),
                students: students.unwrap_or(0),
                first,
                last,
                max_per_day: max,
                home_room,
                line: r.line,
            });
        }
    }

    fn teachers(&mut self, sc: &mut School, bytes: Option<&[u8]>) {
        let Some(t) = bytes.and_then(|b| self.table("teachers.csv", b, TEACHERS, &[0])) else {
            return;
        };
        let mut seen = HashMap::new();
        for r in &t.rows {
            let name = t.get(r, 0);
            if !self.unique(&t, r, name, &mut seen) {
                continue;
            }
            let unavailable = self.spans(t.file, r.line, t.get(r, 1), sc);
            let unwanted = self.spans(t.file, r.line, t.get(r, 2), sc);
            let what = ("max_per_day", "өдөрт дээд");
            let max_per_day = self.number(t.file, r.line, what, t.get(r, 3), 1, sc.periods);
            sc.teachers.push(Teacher {
                name: name.into(),
                line: r.line,
                unavailable,
                unwanted,
                max_per_day,
            });
        }
    }

    fn audience(&mut self, file: &str, line: usize, s: &str, sc: &School) -> Vec<Audience> {
        let find = |n: &str| sc.classes.iter().position(|c| key(&c.name) == key(n));
        let mut out: Vec<Audience> = vec![];
        for part in s.split('+').map(str::trim) {
            // A class may itself be called "10/1", so try the full name first.
            let found = match (find(part), part.rsplit_once('/')) {
                (Some(class), _) => Some(Audience { class, group: None }),
                (None, Some((c, g))) if !g.trim().is_empty() => find(c).map(|class| {
                    let (div, g) = g.split_once(':').unwrap_or(("", g));
                    Audience { class, group: Some((key(div), key(g))) }
                }),
                _ => None,
            };
            match found {
                Some(a) if out.contains(&a) => self.issue(
                    file,
                    line,
                    format!("'{part}' is listed twice"),
                    format!("'{part}' хоёр удаа бичигдсэн"),
                ),
                Some(a) => out.push(a),
                None => {
                    let s = suggest(part, sc.classes.iter().map(|c| c.name.as_str()));
                    self.issue(
                        file,
                        line,
                        format!("class '{part}' is not in classes.csv{}", s.en),
                        format!("'{part}' анги classes.csv-д алга{}", s.mn),
                    );
                }
            }
        }
        out
    }

    fn lessons(&mut self, sc: &mut School, bytes: Option<&[u8]>, teachers_given: bool) {
        let Some(t) = bytes.and_then(|b| self.table("lessons.csv", b, LESSONS, &[0, 1, 2, 3]))
        else {
            return;
        };
        let mut seen: HashMap<(String, String, String), usize> = HashMap::new();
        let mut wanted: Vec<String> = vec![];
        for r in &t.rows {
            let f = t.file;
            let (class_text, subject) = (t.get(r, 0), t.get(r, 1));
            let audience = self.audience(f, r.line, class_text, sc);
            if subject.is_empty() {
                self.issue(f, r.line, "the subject is empty", "хичээлийн нэр хоосон байна");
            }
            let mut teachers = vec![];
            for n in t.get(r, 2).split('+').map(str::trim).filter(|n| !n.is_empty()) {
                match sc.teachers.iter().position(|x| key(&x.name) == key(n)) {
                    Some(i) if teachers.contains(&i) => {}
                    Some(i) => teachers.push(i),
                    None if !teachers_given => {
                        teachers.push(sc.teachers.len());
                        sc.teachers.push(Teacher {
                            name: n.into(),
                            line: 0,
                            unavailable: vec![],
                            unwanted: vec![],
                            max_per_day: None,
                        });
                    }
                    None => {
                        let s = suggest(n, sc.teachers.iter().map(|x| x.name.as_str()));
                        self.issue(
                            f,
                            r.line,
                            format!("teacher '{n}' is not in teachers.csv{}", s.en),
                            format!("'{n}' багш teachers.csv-д алга{}", s.mn),
                        );
                    }
                }
            }
            let slots = sc.days * sc.periods;
            if t.get(r, 3).is_empty() {
                self.issue(f, r.line, "hours is empty", "цаг хоосон байна");
            }
            let hours = self.number(f, r.line, ("hours", "цаг"), t.get(r, 3), 1, slots);
            let hours = hours.unwrap_or(1);
            let what = ("doubles (pairs of consecutive periods)", "давхар (хос цагийн тоо)");
            let doubles = self.number(f, r.line, what, t.get(r, 4), 0, hours / 2).unwrap_or(0);
            let unwanted = self.spans(f, r.line, t.get(r, 6), sc);
            let k = (key(class_text), key(subject), key(t.get(r, 2)));
            if let Some(first) = seen.insert(k, r.line) {
                self.issue(
                    f,
                    r.line,
                    format!("the same class, subject and teacher as line {first}; join the rows"),
                    format!("анги, хичээл, багш нь {first}-р мөртэй давхцаж байна; нэгтгэнэ үү"),
                );
            }
            wanted.push(t.get(r, 5).into());
            sc.lessons.push(Lesson {
                line: r.line,
                class_text: class_text.into(),
                audience,
                subject: subject.into(),
                teachers,
                hours,
                doubles,
                rooms: vec![],
                room_text: t.get(r, 5).into(),
                unwanted,
            });
        }
        if self.issues.iter().all(|i| i.warning) {
            for i in 0..sc.lessons.len() {
                let rooms = self.suitable_rooms(sc, i);
                sc.lessons[i].rooms = rooms;
            }
        }
        if t.rows.is_empty() {
            self.issue(t.file, 0, "there are no lessons", "хичээл алга байна");
        }
    }

    fn suitable_rooms(&mut self, sc: &School, lesson: usize) -> Vec<usize> {
        let l = &sc.lessons[lesson];
        let need = l.room_text.trim();
        if sc.rooms.is_empty() && need.is_empty() || need == "-" {
            return vec![];
        }
        let f = "lessons.csv";
        let mut rooms: Vec<usize> = vec![];
        if need.is_empty() {
            let home = match &l.audience[..] {
                [a] if a.group.is_none() => sc.classes[a.class].home_room,
                _ => None,
            };
            match home {
                Some(h) => rooms.push(h),
                None => rooms.extend((0..sc.rooms.len()).filter(|&r| sc.rooms[r].kind.is_empty())),
            }
            if rooms.is_empty() {
                self.issue(
                    f,
                    l.line,
                    "no room given, and rooms.csv has no room without a type (write '-' if no room is needed)",
                    "өрөө заагаагүй бөгөөд rooms.csv-д төрөлгүй (энгийн) өрөө алга (өрөө хэрэггүй бол '-' гэж бичнэ)",
                );
                return rooms;
            }
        } else {
            for part in need.split('|').map(str::trim).filter(|p| !p.is_empty()) {
                let k = key(part);
                let found: Vec<usize> = (0..sc.rooms.len())
                    .filter(|&r| key(&sc.rooms[r].name) == k || key(&sc.rooms[r].kind) == k)
                    .collect();
                if found.is_empty() {
                    let names = sc.rooms.iter().flat_map(|r| [r.name.as_str(), r.kind.as_str()]);
                    let s = suggest(part, names.filter(|n| !n.is_empty()));
                    self.issue(
                        f,
                        l.line,
                        format!("'{part}' is neither a room nor a room type in rooms.csv{}", s.en),
                        format!("'{part}' гэсэн өрөө ч, өрөөний төрөл ч rooms.csv-д алга{}", s.mn),
                    );
                }
                rooms.extend(found);
            }
            rooms.sort_unstable();
            rooms.dedup();
            if rooms.is_empty() {
                return rooms;
            }
        }
        let size = audience_size(sc, lesson);
        let fits = |&r: &usize| sc.rooms[r].capacity.is_none_or(|c| c >= size);
        let ok: Vec<usize> = rooms.iter().copied().filter(fits).collect();
        if ok.is_empty() {
            let largest = rooms.iter().filter_map(|&r| sc.rooms[r].capacity).max().unwrap_or(0);
            let name = format!("{} {}", l.class_text, l.subject);
            self.issue(
                f,
                l.line,
                format!("{name}: {size} students, but the largest suitable room holds {largest}"),
                format!("{name}: {size} сурагчтай, харин тохирох хамгийн том өрөө {largest} хүний багтаамжтай"),
            );
        }
        ok
    }

    fn fixed(&mut self, sc: &mut School, bytes: Option<&[u8]>) {
        let Some(t) = bytes.and_then(|b| self.table("fixed.csv", b, FIXED, &[0, 1, 3, 4])) else {
            return;
        };
        for r in &t.rows {
            let day = self.day(t.file, r.line, t.get(r, 3), sc.days);
            if t.get(r, 4).is_empty() {
                self.issue(t.file, r.line, "the period is empty", "цаг хоосон байна");
            }
            let what = ("period", "цаг");
            let period = self.number(t.file, r.line, what, t.get(r, 4), 1, sc.periods);
            let found = matching_lessons(sc, t.get(r, 0), t.get(r, 1), t.get(r, 2));
            let label = format!("{} {}", t.get(r, 0), t.get(r, 1));
            let lesson = match found[..] {
                [l] => l,
                [] => {
                    self.issue(
                        t.file,
                        r.line,
                        format!("lesson '{label}' is not in lessons.csv"),
                        format!("'{label}' хичээл lessons.csv-д алга"),
                    );
                    continue;
                }
                _ => {
                    self.issue(
                        t.file,
                        r.line,
                        format!("several teachers teach '{label}'; fill in the teacher"),
                        format!("'{label}' хичээлийг хэд хэдэн багш заадаг; багшийг бичнэ үү"),
                    );
                    continue;
                }
            };
            let (Some(day), Some(period)) = (day, period) else {
                continue;
            };
            let period = period - 1;
            if sc.fixed.iter().any(|x| (x.lesson, x.day, x.period) == (lesson, day, period)) {
                self.issue(t.file, r.line, "this row repeats an earlier one", "давхардсан мөр");
                continue;
            }
            sc.fixed.push(Fixed { line: r.line, lesson, day, period });
            let n = sc.fixed.iter().filter(|x| x.lesson == lesson).count();
            if n > sc.lessons[lesson].hours {
                let h = sc.lessons[lesson].hours;
                self.issue(
                    t.file,
                    r.line,
                    format!("'{label}' has {h} hours a week but {n} are fixed"),
                    format!("'{label}' долоо хоногт {h} цагтай боловч {n} цагийг тогтоосон байна"),
                );
            }
        }
    }

    fn leftovers(&mut self, sc: &School) {
        for (i, x) in sc.teachers.iter().enumerate() {
            if !sc.lessons.iter().any(|l| l.teachers.contains(&i)) {
                self.warn(
                    "teachers.csv",
                    x.line,
                    format!("'{}' has no lessons", x.name),
                    format!("'{}' багшид хичээл алга", x.name),
                );
            }
        }
        for (i, x) in sc.classes.iter().enumerate() {
            if !sc.lessons.iter().any(|l| l.audience.iter().any(|a| a.class == i)) {
                self.warn(
                    "classes.csv",
                    x.line,
                    format!("'{}' has no lessons", x.name),
                    format!("'{}' ангид хичээл алга", x.name),
                );
            }
        }
    }
}

/// The number of groups a division of a class has.
pub fn groups_in_division(sc: &School, class: usize, div: &str) -> usize {
    let mut names: Vec<&str> = vec![];
    for a in sc.lessons.iter().flat_map(|l| &l.audience) {
        if let (true, Some((d, g))) = (a.class == class, &a.group) {
            if d == div && !names.contains(&g.as_str()) {
                names.push(g);
            }
        }
    }
    names.len()
}

/// Students in a lesson; a group gets its equal share of the class.
pub fn audience_size(sc: &School, lesson: usize) -> usize {
    let share = |a: &Audience| {
        let n = sc.classes[a.class].students;
        a.group.as_ref().map_or(n, |(d, _)| n.div_ceil(groups_in_division(sc, a.class, d).max(1)))
    };
    sc.lessons[lesson].audience.iter().map(share).sum()
}

/// Lessons with this class, subject and (when not empty) teacher.
fn matching_lessons(sc: &School, class: &str, subject: &str, teacher: &str) -> Vec<usize> {
    let names = |l: &Lesson| {
        l.teachers.iter().map(|&t| key(&sc.teachers[t].name)).collect::<Vec<_>>().join("+")
    };
    let same: Vec<usize> = (0..sc.lessons.len())
        .filter(|&i| {
            let l = &sc.lessons[i];
            key(&l.class_text) == key(class) && key(&l.subject) == key(subject)
        })
        .collect();
    let want = teacher.split('+').map(key).collect::<Vec<_>>().join("+");
    let exact: Vec<usize> =
        same.iter().copied().filter(|&i| names(&sc.lessons[i]) == want).collect();
    if teacher.is_empty() {
        same
    } else {
        exact
    }
}

/// The files of a school folder, already loaded.
#[derive(Default, Clone)]
pub struct Files {
    pub settings: Option<Vec<u8>>,
    pub classes: Option<Vec<u8>>,
    pub teachers: Option<Vec<u8>>,
    pub rooms: Option<Vec<u8>>,
    pub lessons: Option<Vec<u8>>,
    pub fixed: Option<Vec<u8>>,
}

impl Files {
    pub fn load(dir: &Path) -> Result<Files, Vec<Issue>> {
        let mut r = Reader::default();
        let mut get = |name: &str, needed: bool| match std::fs::read(dir.join(name)) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if needed {
                    r.issue(name, 0, "the file is missing", "файл алга байна");
                }
                None
            }
            Err(e) => {
                r.issue(name, 0, format!("cannot read: {e}"), format!("уншиж чадсангүй: {e}"));
                None
            }
        };
        let f = Files {
            settings: get("settings.csv", false),
            classes: get("classes.csv", true),
            teachers: get("teachers.csv", false),
            rooms: get("rooms.csv", false),
            lessons: get("lessons.csv", true),
            fixed: get("fixed.csv", false),
        };
        if r.issues.is_empty() {
            Ok(f)
        } else {
            Err(r.issues)
        }
    }
}

/// Parse and validate. The second part holds warnings on success and all
/// problems on failure.
pub fn parse(files: &Files) -> (Option<School>, Vec<Issue>) {
    let mut r = Reader::default();
    let mut sc = School::default();
    r.settings(&mut sc, files.settings.as_deref());
    r.rooms(&mut sc, files.rooms.as_deref());
    r.classes(&mut sc, files.classes.as_deref());
    r.teachers(&mut sc, files.teachers.as_deref());
    r.lessons(&mut sc, files.lessons.as_deref(), files.teachers.is_some());
    let clean = |r: &Reader| r.issues.iter().all(|i| i.warning);
    if clean(&r) {
        r.fixed(&mut sc, files.fixed.as_deref());
    }
    let ok = clean(&r);
    if ok {
        r.leftovers(&sc);
    }
    (ok.then_some(sc), r.issues)
}

/// Read a timetable written by `write_timetable`, possibly edited by hand.
/// With `lenient`, rows that no longer match a lesson are skipped and counted.
pub fn parse_timetable(
    sc: &School,
    bytes: &[u8],
    lenient: bool,
) -> Result<(Vec<Entry>, usize), Vec<Issue>> {
    let mut r = Reader::default();
    let mut out = vec![];
    let mut skipped = 0;
    if let Some(t) = r.table("timetable.csv", bytes, TIMETABLE, &[0, 1, 3, 4]) {
        for row in &t.rows {
            let before = r.issues.len();
            let day = r.day(t.file, row.line, t.get(row, 3), sc.days);
            let what = ("period", "цаг");
            let period = r.number(t.file, row.line, what, t.get(row, 4), 1, sc.periods);
            let (class, subject, teacher) = (t.get(row, 0), t.get(row, 1), t.get(row, 2));
            let mut found = matching_lessons(sc, class, subject, teacher);
            if found.is_empty() && lenient {
                // The teacher may have been replaced since.
                found = matching_lessons(sc, class, subject, "");
            }
            let room = t.get(row, 5);
            let room_index = sc.rooms.iter().position(|x| key(&x.name) == key(room));
            if !room.is_empty() && room_index.is_none() {
                r.issue(
                    t.file,
                    row.line,
                    format!("room '{room}' is not in rooms.csv"),
                    format!("'{room}' өрөө rooms.csv-д алга"),
                );
            }
            if found.len() != 1 {
                r.issue(
                    t.file,
                    row.line,
                    format!("'{class} {subject} {teacher}' does not name exactly one lesson"),
                    format!("'{class} {subject} {teacher}' нь яг нэг хичээлд харгалзахгүй байна"),
                );
            }
            match (day, period, &found[..]) {
                (Some(day), Some(p), &[lesson]) if r.issues.len() == before || lenient => {
                    r.issues.truncate(before);
                    out.push(Entry { lesson, day, period: p - 1, room: room_index });
                }
                _ if lenient => {
                    r.issues.truncate(before);
                    skipped += 1;
                }
                (None, _, _) | (_, None, _) if r.issues.len() == before => {
                    r.issue(t.file, row.line, "day or period is empty", "өдөр эсвэл цаг хоосон");
                }
                _ => {}
            }
        }
    }
    if r.issues.is_empty() {
        out.sort_unstable();
        Ok((out, skipped))
    } else {
        Err(r.issues)
    }
}

pub fn write_timetable(sc: &School, entries: &[Entry], lang: Lang) -> String {
    let k = usize::from(lang == Lang::Mn);
    let mut rows = vec![TIMETABLE.iter().map(|n| n[k].to_string()).collect::<Vec<_>>()];
    let mut sorted = entries.to_vec();
    sorted.sort_unstable();
    for e in sorted {
        let l = &sc.lessons[e.lesson];
        let teachers: Vec<&str> =
            l.teachers.iter().map(|&t| sc.teachers[t].name.as_str()).collect();
        rows.push(vec![
            l.class_text.clone(),
            l.subject.clone(),
            teachers.join("+"),
            crate::lang::day_name(e.day, lang).into(),
            (e.period + 1).to_string(),
            e.room.map_or(String::new(), |r| sc.rooms[r].name.clone()),
        ]);
    }
    csv::write(&rows)
}
