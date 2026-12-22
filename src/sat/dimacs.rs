//! Reading and writing DIMACS CNF.

use super::Lit;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cnf {
    pub vars: usize,
    pub clauses: Vec<Vec<Lit>>,
}

/// Parse DIMACS CNF. Clauses may span lines; `c` lines are ignored and a line
/// starting with `%` ends the input (as in the SATLIB files). The clause count
/// and the variable range of the header are checked.
pub fn parse(text: &str) -> Result<Cnf, String> {
    let mut header: Option<(usize, usize)> = None;
    let mut clauses = Vec::new();
    let mut cur: Vec<Lit> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        if line.starts_with('%') {
            break;
        }
        if let Some(rest) = line.strip_prefix('p') {
            if header.is_some() {
                return Err(format!("line {n}: second 'p' line"));
            }
            let mut it = rest.split_whitespace();
            let (kind, v, c) = (it.next(), it.next(), it.next());
            let nums = (v.and_then(|x| x.parse().ok()), c.and_then(|x| x.parse().ok()));
            match (kind, nums, it.next()) {
                (Some("cnf"), (Some(v), Some(c)), None) if v <= (i32::MAX / 2) as usize => {
                    header = Some((v, c))
                }
                _ => return Err(format!("line {n}: expected 'p cnf VARIABLES CLAUSES'")),
            }
            continue;
        }
        let Some((vars, _)) = header else {
            return Err(format!("line {n}: clause before the 'p cnf' line"));
        };
        for tok in line.split_whitespace() {
            let x: i32 =
                tok.parse().map_err(|_| format!("line {n}: '{tok}' is not a literal"))?;
            if x == 0 {
                clauses.push(std::mem::take(&mut cur));
            } else if x.unsigned_abs() as usize > vars {
                return Err(format!("line {n}: literal {x} but only {vars} variables declared"));
            } else {
                cur.push(Lit::from_dimacs(x));
            }
        }
    }
    let Some((vars, count)) = header else {
        return Err("no 'p cnf' line found".into());
    };
    if !cur.is_empty() {
        return Err("the last clause is not ended by 0".into());
    }
    if clauses.len() != count {
        return Err(format!("the header promises {count} clauses, found {}", clauses.len()));
    }
    Ok(Cnf { vars, clauses })
}

pub fn write(cnf: &Cnf) -> String {
    use std::fmt::Write;
    let mut s = format!("p cnf {} {}\n", cnf.vars, cnf.clauses.len());
    for c in &cnf.clauses {
        for l in c {
            let _ = write!(s, "{} ", l.to_dimacs());
        }
        s.push_str("0\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_multi_line_clause() {
        let c = parse("c hi\np cnf 3 2\n1 -2\n 0 3 0\n").unwrap();
        assert_eq!(c.vars, 3);
        assert_eq!(c.clauses.len(), 2);
        assert_eq!(parse(&write(&c)).unwrap(), c);
    }

    #[test]
    fn errors_name_the_line() {
        for (text, want) in [
            ("1 0\n", "line 1: clause before"),
            ("p cnf 1 1\n2 0\n", "line 2: literal 2"),
            ("p cnf 1 1\nx 0\n", "line 2: 'x'"),
            ("p cnf 1 1\n1\n", "not ended"),
            ("p cnf 1 2\n1 0\n", "promises 2"),
            ("p dnf 1 2\n", "line 1: expected"),
            ("", "no 'p cnf'"),
        ] {
            let e = parse(text).unwrap_err();
            assert!(e.contains(want), "{text:?}: {e}");
        }
    }
}
