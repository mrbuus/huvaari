//! Giving rooms to the blocks of one day whose times are already chosen.

use crate::problem::{Block, Problem};
use crate::sat::{Limits, Lit, Outcome, Solver};

/// Why a day cannot be given rooms.
#[derive(Debug)]
pub enum Clash {
    /// More lessons at one moment than there are rooms in this set (Hall's
    /// condition is violated).
    Pool(Vec<usize>),
    /// These blocks cannot get rooms together, for a less simple reason
    /// (double lessons need the same room twice).
    Blocks(Vec<usize>),
}

/// Assign rooms on one day. `blocks` must all lie on the same day; those that
/// need no room are left alone.
pub fn assign_day(p: &Problem, blocks: &mut [Block]) -> Result<(), Clash> {
    let need: Vec<usize> =
        (0..blocks.len()).filter(|&i| !p.courses[blocks[i].course].rooms.is_empty()).collect();
    let rooms = |i: usize| &p.courses[blocks[i].course].rooms;
    let mut slots: Vec<usize> =
        need.iter().flat_map(|&i| blocks[i].slot..blocks[i].slot + blocks[i].len).collect();
    slots.sort_unstable();
    slots.dedup();

    let mut result = vec![None; blocks.len()];
    for &s in &slots {
        let here: Vec<usize> = need
            .iter()
            .copied()
            .filter(|&i| (blocks[i].slot..blocks[i].slot + blocks[i].len).contains(&s))
            .collect();
        let mut owner: Vec<Option<usize>> = vec![None; p.rooms];
        for &i in &here {
            let mut visited = vec![false; p.rooms];
            if !augment(i, &rooms, &mut owner, &mut visited) {
                // The rooms reached form a set that is wanted by too many.
                return Err(Clash::Pool((0..p.rooms).filter(|&r| visited[r]).collect()));
            }
        }
        for (r, o) in owner.iter().enumerate() {
            if let Some(i) = o {
                result[*i] = Some(r);
            }
        }
    }
    if need.iter().any(|&i| blocks[i].len > 1) {
        // Periods depend on each other now: a small SAT problem.
        result = assign_exact(p, blocks, &need)?;
    }
    for i in need {
        blocks[i].room = result[i];
    }
    Ok(())
}

fn augment<'a>(
    i: usize,
    rooms: &impl Fn(usize) -> &'a Vec<usize>,
    owner: &mut [Option<usize>],
    visited: &mut [bool],
) -> bool {
    for &r in rooms(i) {
        if visited[r] {
            continue;
        }
        visited[r] = true;
        if owner[r].is_none_or(|j| augment(j, rooms, owner, visited)) {
            owner[r] = Some(i);
            return true;
        }
    }
    false
}

fn assign_exact(
    p: &Problem,
    blocks: &[Block],
    need: &[usize],
) -> Result<Vec<Option<usize>>, Clash> {
    let mut s = Solver::new();
    let mut vars = vec![vec![]; blocks.len()];
    let mut picks = vec![];
    for &i in need {
        let pick = Lit::pos(s.new_var());
        vars[i] =
            p.courses[blocks[i].course].rooms.iter().map(|&r| (r, Lit::pos(s.new_var()))).collect();
        let mut c: Vec<Lit> = vars[i].iter().map(|x| x.1).collect();
        c.push(!pick);
        s.add_clause(&c);
        picks.push(pick);
    }
    for (a, &i) in need.iter().enumerate() {
        for &j in &need[..a] {
            let (x, y) = (&blocks[i], &blocks[j]);
            if x.slot < y.slot + y.len && y.slot < x.slot + x.len {
                for (r, l) in &vars[i] {
                    if let Some((_, m)) = vars[j].iter().find(|v| v.0 == *r) {
                        s.add_clause(&[!*l, !*m]);
                    }
                }
            }
        }
    }
    if s.solve_with(&picks, Limits::default()) == Outcome::Unsat {
        let core = s.core();
        let bad = need.iter().zip(&picks).filter(|(_, l)| core.contains(l)).map(|(&i, _)| i);
        return Err(Clash::Blocks(bad.collect()));
    }
    let mut out = vec![None; blocks.len()];
    for &i in need {
        out[i] = vars[i].iter().find(|v| s.model_value(v.1)).map(|v| v.0);
    }
    Ok(out)
}
