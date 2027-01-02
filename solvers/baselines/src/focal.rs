//! The open list of a focal search: takes the best-ranked of all nodes that cost at most
//! `WEIGHT` times as much as the lowest possible cost.

use std::{cmp::Reverse, collections::BinaryHeap};

/// How much more a solution may cost than the best one
const WEIGHT: f64 = 1.1;

pub struct Focal {
    /// Lower than any cost
    base: u32,
    /// Number of open nodes by their lower bound
    bounds: Vec<u32>,
    lowest: usize,
    /// Open nodes that cost too much so far, by cost
    waiting: Vec<Vec<(u64, u32, u32)>>,
    /// How many costs are not waiting anymore
    admitted: usize,
    /// Rank, lower bound and node
    ready: BinaryHeap<Reverse<(u64, u32, u32)>>,
}

impl Focal {
    pub fn new(base: u32) -> Self {
        Self {
            base,
            bounds: Vec::new(),
            lowest: 0,
            waiting: Vec::new(),
            admitted: 0,
            ready: BinaryHeap::new(),
        }
    }

    /// Add a node. Its bound can't be below that of the node it comes from.
    pub fn push(&mut self, bound: u32, cost: u32, rank: u64, node: u32) {
        let index = (bound - self.base) as usize;
        if self.bounds.len() <= index {
            self.bounds.resize(index + 1, 0);
        }
        self.bounds[index] += 1;
        let index = (cost - self.base) as usize;
        if index < self.admitted {
            self.ready.push(Reverse((rank, bound, node)));
        } else {
            if self.waiting.len() <= index {
                self.waiting.resize(index + 1, Vec::new());
            }
            self.waiting[index].push((rank, bound, node));
        }
    }

    /// No node that is still open has a lower bound than this
    pub fn lowest_bound(&mut self) -> Option<u32> {
        while *self.bounds.get(self.lowest)? == 0 {
            self.lowest += 1;
        }
        Some(self.base + self.lowest as u32)
    }

    pub fn pop(&mut self) -> Option<u32> {
        let allowed = (f64::from(self.lowest_bound()?) * WEIGHT) as u32 - self.base;
        while self.admitted <= allowed as usize {
            if let Some(nodes) = self.waiting.get_mut(self.admitted) {
                self.ready.extend(nodes.drain(..).map(Reverse));
            }
            self.admitted += 1;
        }
        let Reverse((_, bound, node)) = self.ready.pop()?;
        self.bounds[(bound - self.base) as usize] -= 1;
        Some(node)
    }
}
