//! Command line front end.

use huvaari::sat::proof::{Format, TextProof};
use huvaari::sat::{dimacs, Limits, Outcome, Solver};
use std::io::{BufWriter, Read, Write};
use std::time::{Duration, Instant};

pub fn run(args: &[String]) -> u8 {
    match args.first().map(String::as_str) {
        Some("sat") => sat(&args[1..]),
        _ => 2,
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
