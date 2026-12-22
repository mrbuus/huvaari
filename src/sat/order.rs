//! The two decision orders: an activity heap (EVSIDS) and a move-to-front
//! queue (VMTF). Both are kept up to date all the time; the solver picks from
//! one or the other depending on the search mode.

pub struct Heap {
    heap: Vec<u32>,
    pos: Vec<u32>,
    pub act: Vec<f64>,
    inc: f64,
}

const ABSENT: u32 = u32::MAX;

impl Heap {
    pub fn new() -> Heap {
        Heap { heap: Vec::new(), pos: Vec::new(), act: Vec::new(), inc: 1.0 }
    }

    pub fn add_var(&mut self) {
        let v = self.pos.len() as u32;
        self.pos.push(ABSENT);
        self.act.push(0.0);
        self.insert(v);
    }

    fn up(&mut self, mut i: usize) {
        let v = self.heap[i];
        while i > 0 {
            let p = (i - 1) / 2;
            let pv = self.heap[p];
            if self.act[pv as usize] >= self.act[v as usize] {
                break;
            }
            self.heap[i] = pv;
            self.pos[pv as usize] = i as u32;
            i = p;
        }
        self.heap[i] = v;
        self.pos[v as usize] = i as u32;
    }

    fn down(&mut self, mut i: usize) {
        let v = self.heap[i];
        loop {
            let mut c = 2 * i + 1;
            if c >= self.heap.len() {
                break;
            }
            if c + 1 < self.heap.len()
                && self.act[self.heap[c + 1] as usize] > self.act[self.heap[c] as usize]
            {
                c += 1;
            }
            let cv = self.heap[c];
            if self.act[cv as usize] <= self.act[v as usize] {
                break;
            }
            self.heap[i] = cv;
            self.pos[cv as usize] = i as u32;
            i = c;
        }
        self.heap[i] = v;
        self.pos[v as usize] = i as u32;
    }

    pub fn insert(&mut self, v: u32) {
        if self.pos[v as usize] == ABSENT {
            self.heap.push(v);
            self.up(self.heap.len() - 1);
        }
    }

    pub fn pop(&mut self) -> Option<u32> {
        let top = *self.heap.first()?;
        self.pos[top as usize] = ABSENT;
        let last = self.heap.pop()?;
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.pos[last as usize] = 0;
            self.down(0);
        }
        Some(top)
    }

    pub fn bump(&mut self, v: u32) {
        let a = &mut self.act[v as usize];
        *a += self.inc;
        if *a > 1e150 {
            // Scaling every activity by the same factor keeps the heap order.
            for x in &mut self.act {
                *x *= 1e-150;
            }
            self.inc *= 1e-150;
        }
        let p = self.pos[v as usize];
        if p != ABSENT {
            self.up(p as usize);
        }
    }

    pub fn decay(&mut self, factor: f64) {
        self.inc /= factor;
    }
}

/// Doubly linked list ordered by the time a variable was last bumped.
pub struct Queue {
    prev: Vec<u32>,
    next: Vec<u32>,
    pub stamp: Vec<u64>,
    last: u32,
    clock: u64,
    /// Every variable after this one in the list is assigned.
    pub cursor: u32,
}

const NIL: u32 = u32::MAX;

impl Queue {
    pub fn new() -> Queue {
        Queue { prev: vec![], next: vec![], stamp: vec![], last: NIL, clock: 0, cursor: NIL }
    }

    fn append(&mut self, v: u32) {
        self.prev[v as usize] = self.last;
        self.next[v as usize] = NIL;
        if self.last != NIL {
            self.next[self.last as usize] = v;
        }
        self.last = v;
        self.clock += 1;
        self.stamp[v as usize] = self.clock;
    }

    pub fn add_var(&mut self) {
        let v = self.prev.len() as u32;
        self.prev.push(NIL);
        self.next.push(NIL);
        self.stamp.push(0);
        self.append(v);
        self.cursor = v;
    }

    pub fn move_to_front(&mut self, v: u32, assigned: bool) {
        if self.last == v {
            return;
        }
        let (p, n) = (self.prev[v as usize], self.next[v as usize]);
        if p != NIL {
            self.next[p as usize] = n;
        }
        // `v` is not last, so `n` exists.
        self.prev[n as usize] = p;
        if self.cursor == v {
            // Unassigned variables may lie before or at `v`; `n` is a safe upper bound.
            self.cursor = n;
        }
        self.append(v);
        if !assigned {
            self.cursor = v;
        }
    }

    pub fn unassigned(&mut self, v: u32) {
        if self.cursor == NIL || self.stamp[v as usize] > self.stamp[self.cursor as usize] {
            self.cursor = v;
        }
    }

    pub fn pick(&mut self, is_assigned: impl Fn(u32) -> bool) -> Option<u32> {
        let mut v = self.cursor;
        while v != NIL && is_assigned(v) {
            v = self.prev[v as usize];
        }
        if v == NIL {
            return None;
        }
        self.cursor = v;
        Some(v)
    }
}
