//! The printable timetable: one self-contained HTML file without scripts or
//! external resources.

use crate::check::Report;
use crate::input::{Entry, School};
use crate::lang::{day_name, Lang};
use std::fmt::Write;

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

const CSS: &str = "\
:root{color-scheme:light}
*{box-sizing:border-box}
body{font:15px/1.4 system-ui,'Segoe UI',Roboto,'Noto Sans',Arial,sans-serif;color:#1c2430;background:#fff;margin:0 auto;padding:24px;max-width:1100px}
h1{font-size:26px;margin:0 0 4px}
h2{font-size:20px;margin:40px 0 8px;border-bottom:2px solid #1c2430;padding-bottom:4px}
h3{font-size:18px;margin:0 0 8px}
h3 small{font-weight:400;color:#566070;font-size:14px}
nav{margin:12px 0}
nav p{margin:4px 0}
nav a{display:inline-block;padding:2px 8px;margin:2px;border:1px solid #c5ccd6;border-radius:4px;color:#1c2430;text-decoration:none}
nav a:hover,nav a:focus{background:#eef1f5}
section{margin:0 0 32px;overflow-x:auto}
table{border-collapse:collapse;width:100%;table-layout:fixed}
th,td{border:1px solid #aab3bf;padding:4px 6px;text-align:left;vertical-align:top}
thead th{background:#eef1f5}
.g th:first-child{width:92px}
.g tbody th{font-weight:600;white-space:nowrap}
.g tbody th small{display:block;font-weight:400;color:#566070}
.l{border-left:4px solid var(--c);background:var(--b);padding:2px 6px;border-radius:2px;overflow-wrap:anywhere}
.l+.l{margin-top:4px}
.l b{display:block}
.l span{color:#3c4655;font-size:13px}
.m{outline:2px dashed #b3261e}
.s{width:auto;table-layout:auto}
.s td+td{text-align:right}
@media print{
body{padding:0;max-width:none;font-size:12px}
nav,.x{display:none}
h2{display:none}
section{break-after:page;overflow:visible}
section:last-of-type{break-after:auto}
.l,thead th{-webkit-print-color-adjust:exact;print-color-adjust:exact}
@page{size:A4 landscape;margin:12mm}
}";

struct Page<'a> {
    sc: &'a School,
    t: &'a [Entry],
    old: Option<&'a [Entry]>,
    lang: Lang,
    out: String,
}

/// What a table is about; decides which details a cell repeats.
#[derive(Clone, Copy, PartialEq)]
enum View {
    Class(usize),
    Teacher(usize),
    Room(usize),
}

impl Page<'_> {
    fn shows(&self, v: View, e: &Entry) -> bool {
        let l = &self.sc.lessons[e.lesson];
        match v {
            View::Class(c) => l.audience.iter().any(|a| a.class == c),
            View::Teacher(t) => l.teachers.contains(&t),
            View::Room(r) => e.room == Some(r),
        }
    }

    fn cell(&mut self, v: View, day: usize, period: usize) {
        let sc = self.sc;
        self.out.push_str("<td>");
        for e in self.t.iter().filter(|e| (e.day, e.period) == (day, period)) {
            if !self.shows(v, e) {
                continue;
            }
            let l = &sc.lessons[e.lesson];
            // A stable colour per subject name.
            let hash = l.subject.bytes().fold(7u32, |h, b| h.wrapping_mul(31) ^ u32::from(b));
            let hue = hash.wrapping_mul(2_654_435_761) >> 16;
            let hue = hue % 360;
            let moved = self.old.is_some_and(|o| {
                let mut before = o.iter().filter(|x| x.lesson == e.lesson).peekable();
                before.peek().is_none() || !before.any(|x| (x.day, x.period) == (day, period))
            });
            let mut info = vec![];
            let whole = l.audience.len() == 1 && l.audience[0].group.is_none();
            if !matches!(v, View::Class(_)) || !whole {
                info.push(l.class_text.clone());
            }
            if !matches!(v, View::Teacher(_)) || l.teachers.len() > 1 {
                info.extend(l.teachers.iter().map(|&t| sc.teachers[t].name.clone()));
            }
            if let (false, Some(r)) = (matches!(v, View::Room(_)), e.room) {
                info.push(sc.rooms[r].name.clone());
            }
            let _ = write!(
                self.out,
                "<div class=\"l{}\" style=\"--c:hsl({hue} 45% 45%);--b:hsl({hue} 60% 95%)\"><b>{}</b><span>{}</span></div>",
                if moved { " m" } else { "" },
                esc(&l.subject),
                esc(&info.join(" · "))
            );
        }
        self.out.push_str("</td>");
    }

    fn table(&mut self, v: View, id: &str, name: &str) {
        let (sc, lang) = (self.sc, self.lang);
        let used: Vec<usize> =
            self.t.iter().filter(|e| self.shows(v, e)).map(|e| e.period).collect();
        let (lo, hi) = match v {
            View::Class(c) => (sc.classes[c].first, sc.classes[c].last),
            _ => (used.iter().copied().min().unwrap_or(0), used.iter().copied().max().unwrap_or(0)),
        };
        // Hours a group misses are not counted twice for the class.
        let mut distinct: Vec<(usize, usize)> =
            self.t.iter().filter(|e| self.shows(v, e)).map(|e| (e.day, e.period)).collect();
        distinct.sort_unstable();
        distinct.dedup();
        let _ = write!(
            self.out,
            "<section id=\"{id}\"><h3>{} <small>{}</small></h3>\n<table class=\"g\"><thead><tr><th>{}</th>",
            esc(name),
            esc(&lang.hours(distinct.len())),
            lang.pick("Period", "Цаг")
        );
        for d in 0..sc.days {
            let _ = write!(self.out, "<th>{}</th>", day_name(d, lang));
        }
        self.out.push_str("</tr></thead><tbody>\n");
        for p in lo..=hi {
            let time = sc
                .period_times
                .get(p)
                .map_or(String::new(), |t| format!("<small>{}</small>", esc(t)));
            let _ = write!(self.out, "<tr><th>{}{time}</th>", p + 1);
            for d in 0..sc.days {
                self.cell(v, d, p);
            }
            self.out.push_str("</tr>\n");
        }
        self.out.push_str("</tbody></table></section>\n");
    }
}

/// Anchor prefix, heading, and the tables with their names.
type Group<'a> = (&'a str, &'a str, Vec<(View, &'a str)>);

pub fn render(
    sc: &School,
    t: &[Entry],
    old: Option<&[Entry]>,
    report: &Report,
    lang: Lang,
) -> String {
    let name = if sc.name.is_empty() { lang.pick("Timetable", "Хуваарь") } else { &sc.name };
    let mut p = Page { sc, t, old, lang, out: String::new() };
    let _ = write!(
        p.out,
        "<!DOCTYPE html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>{} - {}</title>\n<style>{CSS}</style></head><body>\n<h1>{}</h1>\n",
        lang.pick("en", "mn"),
        esc(name),
        lang.pick("timetable", "хичээлийн хуваарь"),
        esc(name),
    );

    let groups: [Group; 3] = [
        (
            "c",
            lang.pick("Classes", "Ангиуд"),
            sc.classes.iter().enumerate().map(|(i, c)| (View::Class(i), c.name.as_str())).collect(),
        ),
        (
            "t",
            lang.pick("Teachers", "Багш нар"),
            sc.teachers
                .iter()
                .enumerate()
                .map(|(i, x)| (View::Teacher(i), x.name.as_str()))
                .collect(),
        ),
        (
            "r",
            lang.pick("Rooms", "Өрөөнүүд"),
            sc.rooms.iter().enumerate().map(|(i, x)| (View::Room(i), x.name.as_str())).collect(),
        ),
    ];
    p.out.push_str("<nav>");
    for (k, title, list) in &groups {
        if list.is_empty() {
            continue;
        }
        let _ = write!(p.out, "<p><b>{title}</b> ");
        for (i, (_, n)) in list.iter().enumerate() {
            let _ = write!(p.out, "<a href=\"#{k}{i}\">{}</a>", esc(n));
        }
        p.out.push_str("</p>\n");
    }
    p.out.push_str("</nav>\n");
    if old.is_some() {
        let _ = writeln!(
            p.out,
            "<p class=\"x\">{}</p>",
            lang.pick(
                "A dashed frame marks hours that differ from the previous timetable.",
                "Өмнөх хуваариас өөрчлөгдсөн цагийг тасархай хүрээгээр тэмдэглэв."
            )
        );
    }

    let _ = write!(
        p.out,
        "<div class=\"x\"><h2>{}</h2><table class=\"s\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
        lang.pick("Quality", "Чанарын үнэлгээ"),
        lang.pick("Goal", "Зорилго"),
        lang.pick("Count", "Тоо"),
        lang.pick("Weight", "Жин"),
        lang.pick("Points", "Оноо"),
    );
    for x in &report.parts {
        let _ = write!(
            p.out,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(x.name.get(lang)),
            x.count,
            x.weight,
            x.count as i64 * i64::from(x.weight)
        );
    }
    let _ = writeln!(
        p.out,
        "<tr><td><b>{}</b></td><td></td><td></td><td><b>{}</b></td></tr></tbody></table></div>",
        lang.pick("Total (0 is perfect)", "Нийт (0 бол төгс)"),
        report.total()
    );

    for (k, title, list) in &groups {
        if list.is_empty() {
            continue;
        }
        let _ = writeln!(p.out, "<h2>{title}</h2>");
        for (i, (v, n)) in list.iter().enumerate() {
            p.table(*v, &format!("{k}{i}"), n);
        }
    }
    p.out.push_str("</body></html>\n");
    p.out
}
