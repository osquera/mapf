//! Paths that were planned one after the other, and the search for one more

use crate::{
    table::Table,
    world::{World, NO},
};

/// Paths of agents that are planned, and where that keeps others from going
pub struct Plan {
    pub paths: Vec<Vec<u32>>,
    /// Who is where at which time, up to when they reach their goal
    table: Table,
    /// From when on an agent stays at a cell for good
    parked: Vec<u32>,
    /// At least as long as the longest path
    pub horizon: u32,
}

impl Plan {
    pub fn new(agents: usize, cells: usize) -> Self {
        Self {
            paths: vec![vec![]; agents],
            table: Table::new(1 << 12),
            parked: vec![NO; cells],
            horizon: 0,
        }
    }
    fn key(&self, cell: u32, t: u32) -> u64 {
        (cell as u64) << 32 | t as u64
    }
    pub fn add(&mut self, a: usize, path: Vec<u32>) {
        for (t, &c) in path.iter().enumerate() {
            self.table.insert(self.key(c, t as u32), a as u32);
        }
        let end = path.len() as u32 - 1;
        self.parked[path[end as usize] as usize] = end;
        self.horizon = self.horizon.max(end);
        self.paths[a] = path;
    }
    pub fn remove(&mut self, a: usize) -> Vec<u32> {
        let path = std::mem::take(&mut self.paths[a]);
        for (t, &c) in path.iter().enumerate() {
            self.table.remove(self.key(c, t as u32));
        }
        self.parked[path[path.len() - 1] as usize] = NO;
        path
    }
    fn at(&self, cell: u32, t: u32) -> u32 {
        self.table.get(self.key(cell, t))
    }
    /// Can an agent go from one cell at time `t` to another at `t + 1`?
    fn allows(&self, from: u32, to: u32, t: u32) -> bool {
        if self.parked[to as usize] <= t + 1 || self.at(to, t + 1) != NO {
            return false;
        }
        if from == to {
            return true;
        }
        let other = self.at(to, t);
        other == NO || self.at(from, t + 1) != other
    }
    pub fn blocker(&self, world: &World, from: u32, to: u32, t: u32) -> u32 {
        if self.parked[to as usize] <= t + 1 {
            return world
                .goals
                .iter()
                .position(|&g| g == to)
                .map_or(NO, |a| a as u32);
        }
        let there = self.at(to, t + 1);
        if there != NO {
            return there;
        }
        let other = self.at(to, t);
        if other != NO && from != to && self.at(from, t + 1) == other {
            other
        } else {
            NO
        }
    }
    pub fn cost(&self, a: usize) -> u32 {
        self.paths[a].len() as u32 - 1
    }
}

/// Memory of the path search, kept between searches
pub struct Search {
    /// Cell, time, and the node before
    nodes: Vec<(u32, u32, u32)>,
    buckets: Vec<Vec<u32>>,
    seen: Table,
}

impl Search {
    pub fn new() -> Self {
        Self {
            nodes: vec![],
            buckets: vec![],
            seen: Table::new(1 << 10),
        }
    }

    /// Cheapest path of an agent around the planned ones, if it costs at most `max`
    pub fn path(
        &mut self,
        world: &mut World,
        plan: &Plan,
        a: usize,
        max: u32,
        limit: usize,
    ) -> Option<Vec<u32>> {
        let (nb, dist) = (&world.neighbours, &mut world.distances[a]);
        let (start, goal) = (world.starts[a], world.goals[a]);
        let h = dist.get(nb, start);
        if h > max {
            return None;
        }
        // It can't stay at the goal while others still pass
        let free_from = (0..=plan.horizon)
            .rev()
            .find(|&t| plan.at(goal, t) != NO)
            .map_or(0, |t| t + 1);
        if free_from > max {
            return None;
        }
        self.nodes.clear();
        self.buckets.iter_mut().for_each(Vec::clear);
        self.seen.clear();
        let first = h.max(free_from);
        self.nodes.push((start, 0, NO));
        self.push(0, 0);
        let mut f = 0;
        while first + f <= max && (f as usize) < self.buckets.len() {
            let Some(x) = self.buckets[f as usize].pop() else {
                f += 1;
                continue;
            };
            let (c, t, _) = self.nodes[x as usize];
            if c == goal && t >= free_from {
                let mut path = vec![];
                let mut x = x;
                while x != NO {
                    path.push(self.nodes[x as usize].0);
                    x = self.nodes[x as usize].2;
                }
                path.reverse();
                return Some(path);
            }
            if self.nodes.len() > limit {
                return None;
            }
            for to in nb[c as usize].into_iter().chain([c]) {
                if to == NO || !plan.allows(c, to, t) {
                    continue;
                }
                let total = (t + 1 + dist.get(nb, to)).max(free_from);
                if total > max || !self.seen.insert_new((to as u64) << 32 | (t + 1) as u64) {
                    continue;
                }
                self.nodes.push((to, t + 1, x));
                self.push(total - first, self.nodes.len() as u32 - 1);
            }
        }
        None
    }
    fn push(&mut self, f: u32, node: u32) {
        while self.buckets.len() <= f as usize {
            self.buckets.push(vec![]);
        }
        self.buckets[f as usize].push(node);
    }
}
