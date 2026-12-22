//! The command line program from the outside: exit codes and exact output.
//! Run with UPDATE_GOLDEN=1 to rewrite the expected files after a deliberate
//! change, and review the difference.

mod common;

use huvaari::sat::dimacs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_huvaari"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(args)
        .output()
        .unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

fn golden(name: &str, got: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, got).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
    assert!(got == want, "{name} differs\n--- expected\n{want}\n--- got\n{got}");
}

/// A fresh directory for one test.
fn temp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn input_mistakes_are_listed_with_lines() {
    for lang in ["en", "mn"] {
        let o = run(&["solve", "tests/broken", "--lang", lang]);
        assert_eq!(o.status.code(), Some(2));
        assert!(o.stdout.is_empty());
        golden(&format!("broken.{lang}.txt"), &text(&o.stderr));
    }
}

#[test]
fn impossible_requirements_are_explained() {
    for lang in ["en", "mn"] {
        let o = run(&["solve", "examples/impossible", "--lang", lang, "--quiet"]);
        assert_eq!(o.status.code(), Some(1));
        golden(&format!("impossible.{lang}.txt"), &text(&o.stdout));
    }
}

#[test]
fn a_hand_edited_timetable_is_checked() {
    for (file, code) in [("good", 0), ("edited", 1)] {
        let path = format!("tests/golden/{file}.csv");
        let o = run(&["check", "examples/university", &path]);
        assert_eq!(o.status.code(), Some(code), "{}", text(&o.stderr));
        golden(&format!("{file}.txt"), &text(&o.stdout));
    }
}

#[test]
fn solve_writes_files_that_check_accepts() {
    let dir = temp("solve");
    let out = dir.to_str().unwrap();
    let args = ["solve", "examples/school", "--steps", "300000", "--out", out, "--quiet"];
    let o = run(&args);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let csv = dir.join("timetable.csv");
    let html = std::fs::read_to_string(dir.join("timetable.html")).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>") && html.ends_with("</html>\n"));
    // Self-contained: nothing is loaded from elsewhere.
    assert!(!html.contains("http") && !html.contains("<script") && !html.contains("src="));
    for c in ["12а", "6а", "Математик", "Спорт заал 1", "Пүрэв"] {
        assert!(html.contains(c), "{c}");
    }
    let c = run(&["check", "examples/school", csv.to_str().unwrap()]);
    assert_eq!(c.status.code(), Some(0));
    // The checker reports the same score.
    let score = |s: &str| s[s.find("Чанар").unwrap()..].to_string();
    assert_eq!(score(&text(&o.stdout)), score(&text(&c.stdout)));

    let first = std::fs::read(&csv).unwrap();
    assert_eq!(run(&args).status.code(), Some(0));
    assert_eq!(first, std::fs::read(&csv).unwrap(), "same input and steps, same result");

    let keep = csv.to_str().unwrap();
    let again = temp("keep");
    let out2 = again.to_str().unwrap();
    let o = run(&[
        "solve",
        "examples/school",
        "--keep",
        keep,
        "--steps",
        "50000",
        "--out",
        out2,
        "--quiet",
    ]);
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(first, std::fs::read(again.join("timetable.csv")).unwrap());
}

#[test]
fn example_does_not_overwrite() {
    let dir = temp("example");
    let d = dir.to_str().unwrap();
    assert_eq!(run(&["example", d, "--classes", "3"]).status.code(), Some(0));
    assert_eq!(run(&["example", d]).status.code(), Some(2));
    assert_eq!(run(&["solve", d, "--steps", "1000", "--quiet"]).status.code(), Some(0));
}

#[test]
fn wrong_arguments() {
    for args in [
        &["solve"][..],
        &["solve", "examples/school", "--tiem", "3"],
        &["solve", "examples/school", "--time", "-3"],
        &["solve", "examples/school", "--lang", "fr"],
        &["solve", "no/such/folder"],
        &["frobnicate"],
        &["sat", "no-such-file.cnf"],
        &[],
    ] {
        assert_eq!(run(args).status.code(), Some(2), "{args:?}");
    }
    assert_eq!(run(&["--help"]).status.code(), Some(0));
    assert!(text(&run(&["--help", "--lang", "mn"]).stdout).contains("Хуваарь"));
}

#[test]
fn sat_command() {
    let dir = temp("sat");
    let file = |name: &str, body: &str| {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p.to_str().unwrap().to_string()
    };
    let sat = file("sat.cnf", "p cnf 3 2\n1 -2 0\n2 3 0\n");
    let o = run(&["sat", &sat]);
    assert_eq!(o.status.code(), Some(10));
    let out = text(&o.stdout);
    assert!(out.contains("s SATISFIABLE\nv "));
    let model: Vec<i32> = out
        .lines()
        .filter_map(|l| l.strip_prefix("v "))
        .flat_map(|l| l.split(' ').map(|x| x.parse().unwrap()))
        .collect();
    assert_eq!(model.len(), 4);
    assert!(model.contains(&2) || (model.contains(&-2) && model.contains(&3)));

    let body = "p cnf 2 4\n1 2 0\n-1 2 0\n1 -2 0\n-1 -2 0\n";
    let unsat = file("unsat.cnf", body);
    let cnf = dimacs::parse(body).unwrap();
    let lrat = dir.join("p.lrat");
    let o = run(&["sat", &unsat, "--proof", lrat.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(20));
    assert!(text(&o.stdout).contains("s UNSATISFIABLE"));
    common::check_lrat(&cnf, &std::fs::read_to_string(&lrat).unwrap()).unwrap();
    let drat = dir.join("p.drat");
    run(&["sat", &unsat, "--proof", drat.to_str().unwrap()]);
    common::check_drat(&cnf, &std::fs::read_to_string(&drat).unwrap()).unwrap();

    let bad = file("bad.cnf", "p cnf 1 1\n5 0\n");
    let o = run(&["sat", &bad]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("line 2"));
}
