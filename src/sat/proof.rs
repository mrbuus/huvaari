//! Proof output. The solver reports every clause it derives together with the
//! ids of the clauses that justify it by unit propagation, in propagation
//! order. DRAT drops the hints, LRAT prints them.

use super::Lit;
use std::io::{self, Write};

pub trait ProofSink {
    fn add(&mut self, id: u32, lits: &[Lit], hints: &[u32]);
    fn delete(&mut self, id: u32, lits: &[Lit]);
    /// Flush, and report the first write error if there was one.
    fn finish(&mut self) -> io::Result<()>;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Drat,
    Lrat,
}

pub struct TextProof<W: Write> {
    out: W,
    format: Format,
    last_id: u32,
    error: Option<io::Error>,
}

impl<W: Write> TextProof<W> {
    /// `originals` is the number of clauses in the input formula.
    pub fn new(out: W, format: Format, originals: u32) -> Self {
        TextProof { out, format, last_id: originals, error: None }
    }

    fn write(&mut self, line: &str) {
        if self.error.is_none() {
            self.error = self.out.write_all(line.as_bytes()).err();
        }
    }
}

fn push_lits(s: &mut String, lits: &[Lit]) {
    use std::fmt::Write;
    for l in lits {
        let _ = write!(s, "{} ", l.to_dimacs());
    }
}

impl<W: Write> ProofSink for TextProof<W> {
    fn add(&mut self, id: u32, lits: &[Lit], hints: &[u32]) {
        use std::fmt::Write;
        let mut s = String::with_capacity(8 * (lits.len() + hints.len()) + 16);
        if self.format == Format::Lrat {
            let _ = write!(s, "{id} ");
        }
        push_lits(&mut s, lits);
        s.push('0');
        if self.format == Format::Lrat {
            for h in hints {
                let _ = write!(s, " {h}");
            }
            s.push_str(" 0");
        }
        s.push('\n');
        self.last_id = id;
        self.write(&s);
    }

    fn delete(&mut self, id: u32, lits: &[Lit]) {
        let s = match self.format {
            Format::Lrat => format!("{} d {id} 0\n", self.last_id),
            Format::Drat => {
                let mut s = String::from("d ");
                push_lits(&mut s, lits);
                s.push_str("0\n");
                s
            }
        };
        self.write(&s);
    }

    fn finish(&mut self) -> io::Result<()> {
        match self.error.take() {
            Some(e) => Err(e),
            None => self.out.flush(),
        }
    }
}
