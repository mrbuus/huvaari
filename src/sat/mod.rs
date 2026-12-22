//! A conflict-driven clause-learning SAT solver.

pub mod dimacs;
mod order;
pub mod proof;
mod solver;

pub use solver::{Limits, Outcome, Solver, Stats};

/// A literal: variable index shifted left by one, lowest bit set when negated.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lit(u32);

impl Lit {
    pub fn pos(var: u32) -> Lit {
        Lit(var << 1)
    }

    pub fn new(var: u32, positive: bool) -> Lit {
        Lit(var << 1 | u32::from(!positive))
    }

    pub fn var(self) -> usize {
        (self.0 >> 1) as usize
    }

    pub fn is_pos(self) -> bool {
        self.0 & 1 == 0
    }

    /// Dense index, used to address per-literal arrays.
    pub fn code(self) -> usize {
        self.0 as usize
    }

    /// From the signed, 1-based DIMACS form. `n` must not be zero.
    pub fn from_dimacs(n: i32) -> Lit {
        debug_assert!(n != 0);
        Lit::new(n.unsigned_abs() - 1, n > 0)
    }

    pub fn to_dimacs(self) -> i32 {
        let v = self.var() as i32 + 1;
        if self.is_pos() {
            v
        } else {
            -v
        }
    }
}

impl std::ops::Not for Lit {
    type Output = Lit;
    fn not(self) -> Lit {
        Lit(self.0 ^ 1)
    }
}

impl std::fmt::Debug for Lit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_dimacs())
    }
}
