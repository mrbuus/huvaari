//! Command line front end.

use huvaari::anneal::Budget;
use huvaari::check::Report;
use huvaari::engine::{self, Event, Options, Solution};
use huvaari::input::{self, Files, Issue, School};
use huvaari::lang::Lang;
use huvaari::sat::proof::{Format, TextProof};
use huvaari::sat::{dimacs, Limits, Outcome, Solver};
use huvaari::{explain, problem};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const HELP_EN: &str = "\
Huvaari builds school and university timetables.

  huvaari solve DIR [options]           find a timetable for the CSV files in DIR
  huvaari check DIR TIMETABLE.csv       check a timetable, also one edited by hand
  huvaari example DIR [--classes N]     write an example school to start from
  huvaari sat FILE.cnf [--proof FILE]   the SAT solver by itself
  huvaari itc FILE.ctt [--out FILE]     solve an ITC-2007 track 3 instance

Options of solve:
  --out DIR        where to write timetable.csv and timetable.html (default: DIR/out)
  --time SECONDS   how long to improve the timetable (default 20)
  --steps N        improve for N steps instead; the same input gives the same result
  --keep FILE      stay close to this earlier timetable.csv
  --seed N         start of the random choices (default 1)
  --threads N      parallel attempts, the best one wins (default 1)
  --sat-time S     give up finding a first timetable after S seconds (default 120)
  --lang en|mn     output language (default: the 'language' setting, else English)
  --quiet          no progress messages

Exit code of solve and check: 0 fine, 1 no timetable exists or rules are broken,
2 the input has errors, 3 not decided within the time limit.
";

const HELP_MN: &str = "\
Хуваарь нь сургуулийн хичээлийн хуваарь зохиодог программ.

  huvaari solve DIR [сонголт]           DIR хавтас дахь CSV файлуудаар хуваарь зохиох
  huvaari check DIR TIMETABLE.csv       хуваарийг (гараар зассан ч бай) шалгах
  huvaari example DIR [--classes N]     жишээ сургуулийн файлууд үүсгэх
  huvaari sat FILE.cnf [--proof FILE]   SAT бодогчийг дангаар нь ажиллуулах
  huvaari itc FILE.ctt [--out FILE]     ITC-2007 тэмцээний 3-р төрлийн бодлого бодох

solve командын сонголтууд:
  --out DIR        timetable.csv, timetable.html бичих хавтас (анхдагч: DIR/out)
  --time СЕКУНД    хуваарийг сайжруулах хугацаа (анхдагч 20)
  --steps N        хугацааны оронд N алхам; ижил оролтод ижил хариу гарна
  --keep FILE      өмнөх timetable.csv-ээс аль болох бага өөрчлөх
  --seed N         санамсаргүй сонголтын эхлэл (анхдагч 1)
  --threads N      зэрэг ажиллах оролдлого, хамгийн сайныг нь авна (анхдагч 1)
  --sat-time S     эхний хуваарийг S секундэд олохгүй бол зогсох (анхдагч 120)
  --lang en|mn     гаралтын хэл (анхдагч: тохиргооны 'хэл', эс бөгөөс англи)
  --quiet          явцын мэдээлэл хэвлэхгүй

solve, check командын гаралтын код: 0 зүгээр, 1 хуваарь зохиох боломжгүй эсвэл
дүрэм зөрчсөн, 2 оролтод алдаатай, 3 хугацаандаа шийдэж чадаагүй.
";

/// A message for the user and the exit code that goes with it.
struct Fail(u8, String);

impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail(2, s)
    }
}

pub fn run(args: &[String]) -> u8 {
    let lang = args
        .iter()
        .position(|a| a == "--lang")
        .and_then(|i| args.get(i + 1))
        .and_then(|l| Lang::parse(l));
    let help = lang.unwrap_or_default().pick(HELP_EN, HELP_MN);
    let rest = args.get(1..).unwrap_or(&[]);
    let command = args.first().map_or("", String::as_str);
    if command == "sat" {
        return sat(rest);
    }
    if rest.iter().any(|a| a == "-h" || a == "--help") {
        print!("{help}");
        return 0;
    }
    let result = match command {
        "solve" => solve(rest, lang),
        "check" => check(rest, lang),
        "example" => example(rest, lang),
        "itc" => itc(rest),
        "" | "-h" | "--help" | "help" | "--lang" => {
            print!("{help}");
            return if command.is_empty() { 2 } else { 0 };
        }
        "-V" | "--version" => {
            println!("huvaari {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        x => Err(Fail(2, format!("unknown command '{x}' (try huvaari --help)"))),
    };
    match result {
        Ok(code) => code,
        Err(Fail(code, text)) => {
            eprintln!("{text}");
            code
        }
    }
}

/// Command line options after the command name.
struct Args {
    files: Vec<String>,
    named: Vec<(String, String)>,
    quiet: bool,
}

impl Args {
    fn parse(args: &[String], known: &[&str], files: usize) -> Result<Args, String> {
        let mut out = Args { files: vec![], named: vec![], quiet: false };
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if a == "--quiet" {
                out.quiet = true;
            } else if a.starts_with("--") {
                if !known.contains(&a.as_str()) && a != "--lang" {
                    return Err(format!("unknown option {a} (try huvaari --help)"));
                }
                let v = it.next().ok_or(format!("{a} needs a value"))?;
                if a == "--lang" && Lang::parse(v).is_none() {
                    return Err(format!("--lang {v}: use en or mn"));
                }
                out.named.push((a.clone(), v.clone()));
            } else {
                out.files.push(a.clone());
            }
        }
        if out.files.len() != files {
            return Err(format!(
                "expected {files} file argument(s), found {} (try huvaari --help)",
                out.files.len()
            ));
        }
        Ok(out)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.named.iter().rev().find(|x| x.0 == name).map(|x| x.1.as_str())
    }

    fn number<T: std::str::FromStr + PartialOrd>(
        &self,
        name: &str,
        default: T,
        lo: T,
        hi: T,
    ) -> Result<T, String> {
        let Some(v) = self.get(name) else {
            return Ok(default);
        };
        match v.parse::<T>() {
            Ok(n) if n >= lo && n <= hi => Ok(n),
            _ => Err(format!("{name}: '{v}' is not a suitable number")),
        }
    }

    fn options(&self) -> Result<Options, String> {
        let time = Duration::from_secs_f64(self.number("--time", 20.0, 0.0, 1e6)?);
        let budget = match self.get("--steps") {
            Some(_) => Budget::Steps(self.number("--steps", 0, 0, u64::MAX)?),
            None => Budget::Time(time),
        };
        Ok(Options {
            budget,
            sat_time: Duration::from_secs_f64(self.number("--sat-time", 120.0, 0.0, 1e6)?),
            seed: self.number("--seed", 1, 0, u64::MAX)?,
            threads: self.number("--threads", 1, 1, 256)?,
        })
    }
}

fn issues_text(list: &[Issue], lang: Lang) -> String {
    list.iter().map(|i| i.show(lang)).collect::<Vec<_>>().join("\n")
}

/// Load a school folder; warnings go to standard error.
fn load(dir: &str, lang: Option<Lang>) -> Result<(School, Lang), Fail> {
    let files = Files::load(Path::new(dir))
        .map_err(|e| Fail(2, issues_text(&e, lang.unwrap_or_default())))?;
    let (school, issues) = input::parse(&files);
    // Without a readable setting, guess from the text of the files.
    let guess = || {
        let text = files.lessons.as_deref().map(String::from_utf8_lossy).unwrap_or_default();
        let head = text.lines().next().unwrap_or("");
        if head.contains("анги") {
            Lang::Mn
        } else {
            Lang::En
        }
    };
    let lang = lang.or(school.as_ref().and_then(|s| s.lang)).unwrap_or_else(guess);
    match school {
        None => {
            let n = issues.iter().filter(|i| !i.warning).count();
            let head = match lang {
                Lang::En => format!("{n} problem(s) in the input:"),
                Lang::Mn => format!("Оролтод {n} алдаа байна:"),
            };
            Err(Fail(2, format!("{head}\n{}", issues_text(&issues, lang))))
        }
        Some(s) => {
            if !issues.is_empty() {
                eprintln!("{}", issues_text(&issues, lang));
            }
            Ok((s, lang))
        }
    }
}

fn load_timetable(
    sc: &School,
    path: &str,
    lenient: bool,
    lang: Lang,
) -> Result<(Vec<input::Entry>, usize), Fail> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    input::parse_timetable(sc, &bytes, lenient).map_err(|e| Fail(2, issues_text(&e, lang)))
}

fn print_score(r: &Report, lang: Lang) {
    println!(
        "{}",
        lang.pick(
            "Quality (count x weight = points, 0 is perfect):",
            "Чанар (тоо x жин = оноо, 0 бол төгс):"
        )
    );
    for p in &r.parts {
        let name = p.name.get(lang);
        let pad = " ".repeat(32usize.saturating_sub(name.chars().count()));
        let points = p.count as i64 * i64::from(p.weight);
        println!("  {name}{pad} {:5} x {:3} = {points:6}", p.count, p.weight);
    }
    let name = lang.pick("total", "нийт");
    let pad = " ".repeat(32 - name.chars().count());
    println!("  {name}{pad} {:14} {:6}", "", r.total());
}

fn solve(args: &[String], lang: Option<Lang>) -> Result<u8, Fail> {
    let known = ["--out", "--time", "--steps", "--keep", "--seed", "--threads", "--sat-time"];
    let a = Args::parse(args, &known, 1)?;
    let opt = a.options()?;
    let (sc, lang) = load(&a.files[0], lang)?;
    let quiet = a.quiet;
    let old = match a.get("--keep") {
        Some(f) => {
            let (t, skipped) = load_timetable(&sc, f, true, lang)?;
            if skipped > 0 {
                eprintln!(
                    "{}",
                    match lang {
                        Lang::En => format!(
                            "{f}: {skipped} row(s) no longer match a lesson and are ignored"
                        ),
                        Lang::Mn => format!(
                            "{f}: {skipped} мөр одоогийн хичээлүүдтэй таарахгүй тул алгасав"
                        ),
                    }
                );
            }
            Some(t)
        }
        None => None,
    };
    let p = problem::compile(&sc, old.as_deref()).map_err(|t| t.get(lang).to_string())?;

    // Counting finds most impossible inputs at once, where search might not.
    let early = explain::count_conflicts(&p, &sc, 3);
    if !early.is_empty() {
        let mut all = early;
        if all.len() < 3 {
            all = explain::explain(&p, &sc, 3, Instant::now() + Duration::from_secs(20));
        }
        print_conflicts(&p, &sc, &all, lang);
        return Ok(1);
    }

    let keep: Vec<engine::OldHour> =
        old.iter().flatten().map(|e| (e.lesson, e.day * sc.periods + e.period, e.room)).collect();
    let mut report = |e: Event| {
        if quiet {
            return;
        }
        let secs = |d: Duration| format!("{:6.1}", d.as_secs_f64());
        eprintln!(
            "{}",
            match (e, lang) {
                (Event::First(t, c), Lang::En) =>
                    format!("{} s  first valid timetable, {c} points", secs(t)),
                (Event::First(t, c), Lang::Mn) =>
                    format!("{} с  эхний зөв хуваарь олдлоо, {c} оноо", secs(t)),
                (Event::Kept(k, n), Lang::En) =>
                    format!("{k} of {n} old hours can stay where they are"),
                (Event::Kept(k, n), Lang::Mn) =>
                    format!("өмнөх {n} цагаас {k} нь байрандаа үлдэх боломжтой"),
                (Event::Better(t, c), Lang::En) => format!("{} s  {c} points", secs(t)),
                (Event::Better(t, c), Lang::Mn) => format!("{} с  {c} оноо", secs(t)),
            }
        );
    };
    let blocks = match engine::solve(&p, &keep, &opt, &mut report) {
        Solution::Found(b, _) => b,
        Solution::Unknown => {
            println!(
                "{}",
                lang.pick(
                    "No timetable found in the time allowed, and no proof that none exists. Try a longer --sat-time.",
                    "Өгсөн хугацаанд хуваарь олдсонгүй, боломжгүй гэдэг нь ч батлагдсангүй. --sat-time-ыг уртасгаж үзнэ үү."
                )
            );
            return Ok(3);
        }
        Solution::Impossible => {
            let until = Instant::now() + opt.sat_time;
            print_conflicts(&p, &sc, &explain::explain(&p, &sc, 3, until), lang);
            return Ok(1);
        }
    };

    let entries = problem::entries(&p, &blocks);
    let r = huvaari::check::check(&sc, &entries, old.as_deref());
    if !r.errors.is_empty() {
        // The independent check disagrees with the solver: never hand that out.
        let list: Vec<&str> = r.errors.iter().map(|e| e.get(lang)).collect();
        return Err(Fail(4, format!("internal error, please report it:\n{}", list.join("\n"))));
    }
    let out = a.get("--out").map_or_else(|| Path::new(&a.files[0]).join("out"), PathBuf::from);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let csv = input::write_timetable(&sc, &entries, lang);
    let html = huvaari::html::render(&sc, &entries, old.as_deref(), &r, lang);
    for (name, text) in [("timetable.csv", csv), ("timetable.html", html)] {
        let path = out.join(name);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("{} {}", lang.pick("wrote", "бичсэн:"), path.display());
    }
    print_score(&r, lang);
    Ok(0)
}

fn print_conflicts(p: &problem::Problem, sc: &School, list: &[explain::Conflict], lang: Lang) {
    println!("{}", lang.pick("No timetable can exist.", "Ийм хуваарь зохиох боломжгүй."));
    if list.is_empty() {
        println!(
            "{}",
            lang.pick(
                "This is proven, but the reason could not be narrowed down in the time allowed.",
                "Энэ нь батлагдсан боловч шалтгааныг өгсөн хугацаанд нарийвчилж чадсангүй."
            )
        );
    }
    for (i, c) in list.iter().enumerate() {
        println!("\n{} {}: {}", lang.pick("Conflict", "Зөрчил"), i + 1, c.headline(sc).get(lang));
        for l in c.lines(p, sc) {
            println!("  - {}", l.get(lang));
        }
        println!(
            "  {}",
            if c.minimal {
                lang.pick(
                    "Relaxing any one of these resolves this conflict.",
                    "Эдгээрийн аль нэгийг нь сулруулбал энэ зөрчил арилна.",
                )
            } else {
                lang.pick(
                    "Some of these may not be needed for the conflict.",
                    "Эдгээрийн зарим нь зөрчилд хамаагүй байж магадгүй.",
                )
            }
        );
    }
}

fn check(args: &[String], lang: Option<Lang>) -> Result<u8, Fail> {
    let a = Args::parse(args, &["--keep"], 2)?;
    let (sc, lang) = load(&a.files[0], lang)?;
    let (t, _) = load_timetable(&sc, &a.files[1], false, lang)?;
    let old = match a.get("--keep") {
        Some(f) => Some(load_timetable(&sc, f, true, lang)?.0),
        None => None,
    };
    let r = huvaari::check::check(&sc, &t, old.as_deref());
    if r.errors.is_empty() {
        println!("{}", lang.pick("The timetable is valid.", "Хуваарь зөв байна."));
    } else {
        let n = r.errors.len();
        println!(
            "{}",
            match lang {
                Lang::En => format!("{n} broken rule(s):"),
                Lang::Mn => format!("{n} дүрэм зөрчсөн байна:"),
            }
        );
        for e in &r.errors {
            println!("  - {}", e.get(lang));
        }
    }
    print_score(&r, lang);
    Ok(u8::from(!r.errors.is_empty()))
}

fn example(args: &[String], lang: Option<Lang>) -> Result<u8, Fail> {
    let a = Args::parse(args, &["--classes", "--seed"], 1)?;
    let classes = a.number("--classes", 8, 1, 70)?;
    let lang = lang.unwrap_or_default();
    let dir = Path::new(&a.files[0]);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let files = huvaari::example::school(classes, a.number("--seed", 1, 0, u64::MAX)?, lang);
    if let Some((name, _)) = files.iter().find(|(n, _)| dir.join(n).exists()) {
        return Err(Fail(
            2,
            format!("{} already exists; choose an empty folder", dir.join(name).display()),
        ));
    }
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    println!(
        "{} huvaari solve {}",
        lang.pick("Done. Next:", "Бэлэн. Дараагийн алхам:"),
        dir.display()
    );
    Ok(0)
}

fn itc(args: &[String]) -> Result<u8, Fail> {
    let known = ["--out", "--time", "--steps", "--seed", "--threads", "--sat-time"];
    let a = Args::parse(args, &known, 1)?;
    let opt = a.options()?;
    let f = &a.files[0];
    let text = std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?;
    let inst = huvaari::itc::parse(&text).map_err(|e| format!("{f}: {e}"))?;
    let quiet = a.quiet;
    let mut report = |e: Event| match e {
        _ if quiet => {}
        Event::First(t, c) => eprintln!("{:6.1} s  first solution, cost {c}", t.as_secs_f64()),
        Event::Better(t, c) => eprintln!("{:6.1} s  cost {c}", t.as_secs_f64()),
        Event::Kept(..) => {}
    };
    match engine::solve(&inst.problem, &[], &opt, &mut report) {
        Solution::Found(b, cost) => {
            if let Some(o) = a.get("--out") {
                std::fs::write(o, huvaari::itc::write(&inst, &b))
                    .map_err(|e| format!("{o}: {e}"))?;
            }
            println!("cost {cost}");
            Ok(0)
        }
        Solution::Impossible => {
            println!("no feasible timetable exists");
            Ok(1)
        }
        Solution::Unknown => {
            println!("not decided within the time limit");
            Ok(3)
        }
    }
}

fn sat(args: &[String]) -> u8 {
    match sat_inner(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("huvaari sat: {e}");
            2
        }
    }
}

const SAT_HELP: &str = "\
Usage: huvaari sat FILE.cnf [--proof FILE] [--format drat|lrat] [--time SECONDS] [--quiet]

Decides a DIMACS CNF formula ('-' reads standard input). The answer is printed
in the usual competition format. Exit code: 10 satisfiable, 20 unsatisfiable,
0 unknown (time limit), 2 error.
The proof format is LRAT when the file name ends in .lrat, DRAT otherwise.
";

fn sat_inner(args: &[String]) -> Result<u8, String> {
    let (mut file, mut proof, mut format, mut limits, mut quiet) =
        (None, None, None, Limits::default(), false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{SAT_HELP}");
                return Ok(0);
            }
            "--proof" => proof = Some(value()?.clone()),
            "--format" => {
                format = Some(match value()?.as_str() {
                    "drat" => Format::Drat,
                    "lrat" => Format::Lrat,
                    x => return Err(format!("unknown proof format '{x}'")),
                })
            }
            "--time" => {
                let s: f64 = value()?.parse().map_err(|_| "--time needs a number".to_string())?;
                if !(0.0..1e9).contains(&s) {
                    return Err("--time is out of range".into());
                }
                limits.deadline = Some(Instant::now() + Duration::from_secs_f64(s));
            }
            "--quiet" => quiet = true,
            x if x.starts_with("--") => return Err(format!("unknown option {x}")),
            _ if file.is_none() => file = Some(a.clone()),
            x => return Err(format!("unexpected argument {x}")),
        }
    }
    let file = file.ok_or("no input file (try --help)")?;
    let mut text = String::new();
    if file == "-" {
        std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
    } else {
        text = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
    }
    let cnf = dimacs::parse(&text).map_err(|e| format!("{file}: {e}"))?;
    drop(text);

    let mut s = Solver::new();
    if let Some(p) = &proof {
        let f = std::fs::File::create(p).map_err(|e| format!("{p}: {e}"))?;
        let lrat = p.ends_with(".lrat");
        let format = format.unwrap_or(if lrat { Format::Lrat } else { Format::Drat });
        let n = cnf.clauses.len() as u32;
        s.set_proof(Box::new(TextProof::new(BufWriter::new(f), format, n)), n);
    }
    for _ in 0..cnf.vars {
        s.new_var();
    }
    for (i, c) in cnf.clauses.iter().enumerate() {
        if proof.is_some() {
            s.add_numbered_clause(c, i as u32 + 1);
        } else {
            s.add_clause(c);
        }
    }
    let r = s.solve_with(&[], limits);
    if let Some(mut p) = s.take_proof() {
        p.finish().map_err(|e| format!("cannot write the proof: {e}"))?;
    }

    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut print = || -> std::io::Result<()> {
        let st = s.stats();
        writeln!(
            out,
            "c conflicts {} decisions {} propagations {} restarts {}",
            st.conflicts, st.decisions, st.propagations, st.restarts
        )?;
        match r {
            Outcome::Sat => {
                writeln!(out, "s SATISFIABLE")?;
                if !quiet {
                    let mut line = String::from("v");
                    for (v, &x) in s.model().iter().enumerate() {
                        let t = format!(" {}{}", if x { "" } else { "-" }, v + 1);
                        if line.len() + t.len() > 78 {
                            writeln!(out, "{line}")?;
                            line = String::from("v");
                        }
                        line.push_str(&t);
                    }
                    writeln!(out, "{line} 0")?;
                }
            }
            Outcome::Unsat => writeln!(out, "s UNSATISFIABLE")?,
            Outcome::Unknown => writeln!(out, "s UNKNOWN")?,
        }
        out.flush()
    };
    print().map_err(|e| e.to_string())?;
    if r == Outcome::Sat {
        let m = s.model();
        let ok = cnf.clauses.iter().all(|c| c.iter().any(|l| m[l.var()] == l.is_pos()));
        assert!(ok, "internal error: the model does not satisfy the formula");
    }
    Ok(match r {
        Outcome::Sat => 10,
        Outcome::Unsat => 20,
        Outcome::Unknown => 0,
    })
}
