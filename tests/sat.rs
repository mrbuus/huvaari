//! The SAT solver against brute force and against independent proof checkers.

mod common;

use common::*;
use huvaari::rng::Rng;
use huvaari::sat::dimacs::Cnf;
use huvaari::sat::proof::{Format, TextProof};
use huvaari::sat::{Limits, Lit, Outcome, Solver};

fn load(s: &mut Solver, cnf: &Cnf) {
    for _ in 0..cnf.vars {
        s.new_var();
    }
    for c in &cnf.clauses {
        s.add_clause(c);
    }
}

fn solve_with_proof(cnf: &Cnf, format: Format) -> (Outcome, Vec<bool>, String) {
    let out = Shared::default();
    let mut s = Solver::new();
    let n = cnf.clauses.len() as u32;
    s.set_proof(Box::new(TextProof::new(out.clone(), format, n)), n);
    for _ in 0..cnf.vars {
        s.new_var();
    }
    for (i, c) in cnf.clauses.iter().enumerate() {
        s.add_numbered_clause(c, i as u32 + 1);
    }
    let r = s.solve();
    s.take_proof().unwrap().finish().unwrap();
    (r, s.model().to_vec(), out.text())
}

/// Random clauses of mixed length, sometimes with repeated or opposite
/// literals and sometimes empty, as real input files may have.
fn random_cnf(rng: &mut Rng, max_vars: usize) -> Cnf {
    let vars = 1 + rng.below(max_vars);
    let width = 1 + rng.below(4);
    let ratio = 0.5 + 5.0 * rng.unit();
    let n = (vars as f64 * ratio) as usize;
    let clauses = (0..n)
        .map(|_| {
            let len = if rng.chance(0.002) { 0 } else { 1 + rng.below(width) + rng.below(2) };
            (0..len).map(|_| Lit::new(rng.below(vars) as u32, rng.chance(0.5))).collect()
        })
        .collect();
    Cnf { vars, clauses }
}

fn random_ksat(rng: &mut Rng, vars: usize, clauses: usize, k: usize) -> Cnf {
    let clauses = (0..clauses)
        .map(|_| {
            let mut c: Vec<Lit> = vec![];
            while c.len() < k {
                let v = rng.below(vars);
                if c.iter().all(|l| l.var() != v) {
                    c.push(Lit::new(v as u32, rng.chance(0.5)));
                }
            }
            c
        })
        .collect();
    Cnf { vars, clauses }
}

fn pigeons(holes: usize) -> Cnf {
    let var = |p: usize, h: usize| Lit::pos((p * holes + h) as u32);
    let mut clauses: Vec<Vec<Lit>> =
        (0..=holes).map(|p| (0..holes).map(|h| var(p, h)).collect()).collect();
    for h in 0..holes {
        for p in 0..=holes {
            for q in 0..p {
                clauses.push(vec![!var(p, h), !var(q, h)]);
            }
        }
    }
    Cnf { vars: (holes + 1) * holes, clauses }
}

#[test]
fn agrees_with_brute_force_and_every_refutation_checks() {
    let mut rng = Rng::new(1);
    let (mut sat, mut unsat) = (0, 0);
    for i in 0..12_000 {
        let cnf = if i % 3 == 0 {
            let v = 8 + rng.below(7);
            random_ksat(&mut rng, v, (v as f64 * 4.4) as usize, 3)
        } else {
            random_cnf(&mut rng, 13)
        };
        let format = if i % 4 == 0 { Format::Drat } else { Format::Lrat };
        let (r, model, proof) = solve_with_proof(&cnf, format);
        match brute_force(&cnf) {
            Some(_) => {
                assert_eq!(r, Outcome::Sat, "{cnf:?}");
                assert!(satisfies(&cnf, &model), "{cnf:?}");
                sat += 1;
            }
            None => {
                assert_eq!(r, Outcome::Unsat, "{cnf:?}");
                let checked = match format {
                    Format::Drat => check_drat(&cnf, &proof),
                    Format::Lrat => check_lrat(&cnf, &proof),
                };
                checked.unwrap_or_else(|e| panic!("{e}\n{cnf:?}\n{proof}"));
                unsat += 1;
            }
        }
    }
    assert!(sat > 3000 && unsat > 3000, "unbalanced: {sat} sat, {unsat} unsat");
}

/// Large enough to exercise restarts, reduction, compaction and vivification.
#[test]
fn long_proofs_check() {
    let mut rng = Rng::new(7);
    let mut cases = vec![pigeons(7)];
    for _ in 0..4 {
        cases.push(random_ksat(&mut rng, 150, 720, 3));
    }
    for cnf in cases {
        let (r, model, proof) = solve_with_proof(&cnf, Format::Lrat);
        match r {
            Outcome::Unsat => check_lrat(&cnf, &proof).unwrap(),
            _ => assert!(satisfies(&cnf, &model)),
        }
    }
}

#[test]
fn checker_rejects_broken_proofs() {
    let cnf = pigeons(3);
    let (_, _, proof) = solve_with_proof(&cnf, Format::Lrat);
    check_lrat(&cnf, &proof).unwrap();
    let lines: Vec<&str> = proof.lines().collect();
    let cut = lines[..lines.len() - 1].join("\n");
    assert!(check_lrat(&cnf, &cut).is_err());
    let mut easier = cnf.clone();
    easier.clauses[0].clear();
    easier.clauses[0].extend([Lit::pos(0), Lit::new(0, false)]);
    assert!(check_lrat(&easier, &proof).is_err());
}

#[test]
fn assumptions_and_cores() {
    let mut rng = Rng::new(3);
    let mut unsat = 0;
    for _ in 0..3000 {
        let cnf = random_cnf(&mut rng, 11);
        let mut s = Solver::new();
        load(&mut s, &cnf);
        // Several calls on one solver: incremental use must stay correct.
        for _ in 0..4 {
            let n = rng.below(cnf.vars + 1);
            let assume: Vec<Lit> =
                (0..n).map(|_| Lit::new(rng.below(cnf.vars) as u32, rng.chance(0.5))).collect();
            let with = |units: &[Lit]| {
                let mut c = cnf.clone();
                c.clauses.extend(units.iter().map(|&l| vec![l]));
                c
            };
            let truth = brute_force(&with(&assume)).is_some();
            match s.solve_with(&assume, Limits::default()) {
                Outcome::Sat => {
                    assert!(truth);
                    assert!(satisfies(&with(&assume), s.model()));
                }
                Outcome::Unsat => {
                    assert!(!truth);
                    let core = s.core().to_vec();
                    assert!(core.iter().all(|l| assume.contains(l)));
                    assert!(brute_force(&with(&core)).is_none(), "{core:?} {cnf:?}");
                    unsat += 1;
                }
                Outcome::Unknown => unreachable!(),
            }
        }
    }
    assert!(unsat > 1000);
}

#[test]
fn clauses_added_between_calls() {
    let mut rng = Rng::new(5);
    for _ in 0..1000 {
        let cnf = random_ksat(&mut rng, 10, 60, 3);
        let mut s = Solver::new();
        for _ in 0..cnf.vars {
            s.new_var();
        }
        let mut so_far = Cnf { vars: cnf.vars, clauses: vec![] };
        for chunk in cnf.clauses.chunks(12) {
            for c in chunk {
                s.add_clause(c);
            }
            so_far.clauses.extend(chunk.iter().cloned());
            let want = if brute_force(&so_far).is_some() { Outcome::Sat } else { Outcome::Unsat };
            assert_eq!(s.solve(), want);
        }
    }
}

#[test]
fn conflict_limit_is_respected() {
    let mut s = Solver::new();
    load(&mut s, &pigeons(10));
    let r = s.solve_with(&[], Limits { conflicts: Some(100), deadline: None });
    assert_eq!(r, Outcome::Unknown);
    assert_eq!(s.stats().conflicts, 100);
}
