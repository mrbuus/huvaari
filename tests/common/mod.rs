//! Independent checkers used by the tests. Nothing here uses solver code
//! beyond the plain `Lit`/`Cnf` data types.
#![allow(dead_code)]

use huvaari::sat::proof::ProofSink;
use huvaari::sat::{dimacs::Cnf, Lit};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Check a textual LRAT proof of unsatisfiability (RUP steps only, which is
/// all this solver emits). Every hint must be unit or, for the last one,
/// falsified; nothing is searched for.
pub fn check_lrat(cnf: &Cnf, proof: &str) -> Result<(), String> {
    let mut db: HashMap<u64, Vec<i32>> = HashMap::new();
    for (i, c) in cnf.clauses.iter().enumerate() {
        db.insert(i as u64 + 1, c.iter().map(|l| l.to_dimacs()).collect());
    }
    let mut last = cnf.clauses.len() as u64;
    for (n, line) in proof.lines().enumerate() {
        let err = |m: String| Err(format!("proof line {}: {m} [{line}]", n + 1));
        let mut tok = line.split_ascii_whitespace();
        let id: u64 = tok.next().unwrap_or("").parse().map_err(|_| "bad id".to_string())?;
        let rest: Vec<&str> = tok.collect();
        if rest.first() == Some(&"d") {
            for t in &rest[1..rest.len() - 1] {
                let d: u64 = t.parse().map_err(|_| "bad deletion".to_string())?;
                if db.remove(&d).is_none() {
                    return err(format!("deletes unknown clause {d}"));
                }
            }
            continue;
        }
        if id <= last {
            return err("ids must increase".into());
        }
        last = id;
        let nums: Vec<i64> = rest.iter().map(|t| t.parse().unwrap()).collect();
        let z = nums.iter().position(|&x| x == 0).unwrap();
        let clause: Vec<i32> = nums[..z].iter().map(|&x| x as i32).collect();
        let hints = &nums[z + 1..];
        if hints.last() != Some(&0) {
            return err("no final 0".into());
        }
        let mut truth: HashSet<i32> = clause.iter().map(|&l| -l).collect();
        let mut closed = false;
        for &h in &hints[..hints.len() - 1] {
            if closed {
                return err("hints after the conflict".into());
            }
            let Some(c) = db.get(&(h as u64)) else {
                return err(format!("hint {h} is not a live clause"));
            };
            let mut open = c.iter().filter(|&&l| !truth.contains(&-l));
            match (open.next(), open.next()) {
                (None, _) => closed = true,
                (Some(&l), None) => {
                    truth.insert(l);
                }
                // The same literal twice still counts as unit.
                (Some(a), Some(b)) if a == b && open.all(|x| x == a) => {
                    truth.insert(*a);
                }
                _ => return err(format!("hint {h} is not unit")),
            }
        }
        if !closed {
            return err("hints do not lead to a conflict".into());
        }
        if clause.is_empty() {
            return Ok(());
        }
        db.insert(id, clause);
    }
    Err("the proof never derives the empty clause".into())
}

/// Check a DRAT proof with a naive forward RUP test (small formulas only).
pub fn check_drat(cnf: &Cnf, proof: &str) -> Result<(), String> {
    let sorted = |c: &[i32]| {
        let mut c = c.to_vec();
        c.sort_unstable();
        c
    };
    let mut db: Vec<Vec<i32>> = cnf
        .clauses
        .iter()
        .map(|c| sorted(&c.iter().map(|l| l.to_dimacs()).collect::<Vec<_>>()))
        .collect();
    for line in proof.lines() {
        let (del, body) = match line.strip_prefix("d ") {
            Some(b) => (true, b),
            None => (false, line),
        };
        let mut c: Vec<i32> = body.split_ascii_whitespace().map(|t| t.parse().unwrap()).collect();
        assert_eq!(c.pop(), Some(0));
        let c = sorted(&c);
        if del {
            let i = db.iter().position(|d| *d == c).ok_or(format!("unknown clause {line}"))?;
            db.swap_remove(i);
            continue;
        }
        let mut truth: HashSet<i32> = c.iter().map(|&l| -l).collect();
        let mut conflict = false;
        let mut changed = true;
        while changed && !conflict {
            changed = false;
            for d in &db {
                if d.iter().any(|l| truth.contains(l)) {
                    continue;
                }
                let open: Vec<i32> = d.iter().copied().filter(|l| !truth.contains(&-l)).collect();
                if open.is_empty() {
                    conflict = true;
                    break;
                }
                if open.iter().all(|&l| l == open[0]) {
                    truth.insert(open[0]);
                    changed = true;
                }
            }
        }
        if !conflict {
            return Err(format!("not RUP: {line}"));
        }
        if c.is_empty() {
            return Ok(());
        }
        db.push(c);
    }
    Err("no empty clause".into())
}

/// Satisfying assignment by trying everything, for at most 20 or so variables.
pub fn brute_force(cnf: &Cnf) -> Option<u32> {
    let masks: Vec<(u32, u32)> = cnf
        .clauses
        .iter()
        .map(|c| {
            let mut m = (0, 0);
            for l in c {
                if l.is_pos() {
                    m.0 |= 1 << l.var()
                } else {
                    m.1 |= 1 << l.var()
                }
            }
            m
        })
        .collect();
    (0..1u32 << cnf.vars).find(|a| masks.iter().all(|(p, n)| a & p != 0 || !a & n != 0))
}

pub fn satisfies(cnf: &Cnf, model: &[bool]) -> bool {
    cnf.clauses.iter().all(|c| c.iter().any(|l: &Lit| model[l.var()] == l.is_pos()))
}

/// A `Write` target the test can read back.
#[derive(Clone, Default)]
pub struct Shared(pub Rc<RefCell<Vec<u8>>>);

impl std::io::Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Shared {
    pub fn text(&self) -> String {
        String::from_utf8(self.0.borrow().clone()).unwrap()
    }
}

pub fn _assert_object_safe(_: &dyn ProofSink) {}
