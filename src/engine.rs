//! From a problem to a finished timetable: SAT for a first valid one, then
//! annealing for a good one.

use crate::anneal::{anneal, Budget};
use crate::encode::{Answer, Encoding};
use crate::problem::{Block, Problem};
use crate::sat::{Limits, Lit};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Options {
    pub budget: Budget,
    /// Give up on finding a first timetable after this long.
    pub sat_time: Duration,
    pub seed: u64,
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            budget: Budget::Time(Duration::from_secs(20)),
            sat_time: Duration::from_secs(120),
            seed: 1,
            threads: 1,
        }
    }
}

pub enum Event {
    /// A valid timetable exists; its cost.
    First(Duration, i64),
    /// Of the old hours, this many could be kept.
    Kept(usize, usize),
    Better(Duration, i64),
}

pub enum Solution {
    Found(Vec<Block>, i64),
    Impossible,
    Unknown,
}

/// Solve `p`. `keep` lists hours (course, slot) to hold on to if possible.
pub fn solve(
    p: &Problem,
    keep: &[(usize, usize)],
    opt: &Options,
    report: &mut (dyn FnMut(Event) + Send),
) -> Solution {
    let clock = Instant::now();
    let limits = Limits { conflicts: None, deadline: Some(clock + opt.sat_time) };
    let mut enc = Encoding::new(p, false);
    enc.prefer(keep);
    let first = match enc.solve(&[], limits) {
        Answer::Found(b) => b,
        Answer::Impossible => return Solution::Impossible,
        Answer::Limit | Answer::NewPool => return Solution::Unknown,
    };
    let start = if keep.is_empty() {
        first
    } else {
        let (blocks, kept) = keep_most(&mut enc, keep, first, limits);
        report(Event::Kept(kept, keep.len()));
        blocks
    };
    drop(enc);
    report(Event::First(clock.elapsed(), crate::anneal::cost(p, &start)));

    let threads = opt.threads.max(1);
    let mut results = std::thread::scope(|s| {
        let others: Vec<_> = (1..threads as u64)
            .map(|i| {
                let start = &start;
                s.spawn(move || anneal(p, start, opt.budget, opt.seed + i, &mut |_, _| {}))
            })
            .collect();
        let offset = clock.elapsed();
        let mine = anneal(p, &start, opt.budget, opt.seed, &mut |t, c| {
            report(Event::Better(offset + t, c))
        });
        let mut all = vec![mine];
        all.extend(others.into_iter().map(|h| h.join().expect("annealing thread")));
        all
    });
    let best = (0..results.len()).min_by_key(|&i| results[i].1).unwrap_or(0);
    let (blocks, cost) = results.swap_remove(best);
    Solution::Found(blocks, cost)
}

/// Hold on to as many old hours as possible: drop the hours in each core, then
/// try to take every dropped one back. The result cannot be extended by any
/// single old hour (unless a limit was hit).
fn keep_most(
    enc: &mut Encoding,
    keep: &[(usize, usize)],
    fallback: Vec<Block>,
    limits: Limits,
) -> (Vec<Block>, usize) {
    let step = Limits { conflicts: Some(20_000), ..limits };
    let mut held: Vec<Lit> = keep.iter().filter_map(|&(c, t)| enc.taught(c, t)).collect();
    let mut dropped = vec![];
    let mut best = fallback;
    let mut sure = 0;
    loop {
        match enc.solve(&held, step) {
            Answer::Found(b) => {
                best = b;
                sure = held.len();
                break;
            }
            Answer::Impossible => {
                let core = enc.solver.core().to_vec();
                if core.is_empty() {
                    break;
                }
                held.retain(|l| !core.contains(l));
                dropped.extend(core);
            }
            _ => break,
        }
    }
    if sure == held.len() {
        for l in dropped {
            held.push(l);
            match enc.solve(&held, step) {
                Answer::Found(b) => {
                    best = b;
                    sure += 1;
                }
                _ => {
                    held.pop();
                }
            }
        }
    }
    (best, sure)
}
