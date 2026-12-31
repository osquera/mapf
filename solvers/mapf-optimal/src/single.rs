//! Paths of a single agent under constraints.

use std::{cmp::Reverse, collections::BinaryHeap, rc::Rc};

use crate::{
    grid::{cost, Cell, Grid, Path, UNREACHABLE},
    hash::{FastMap, FastSet, Hash64},
};

pub const FOREVER: u32 = u32::MAX / 4;

#[derive(Clone)]
pub enum Constraint {
    /// Not at any of these cells at these times
    Avoid(Rc<Vec<(Cell, u32)>>),
    /// Not from the first to the second cell, arriving at this time
    AvoidMove(Cell, Cell, u32),
    /// Not at this cell from the first to the second time, both included
    AvoidDuring(Cell, u32, u32),
    MinCost(u32),
    MaxCost(u32),
}

impl Constraint {
    pub fn hash(&self) -> u64 {
        let mut hash = Hash64::default();
        match self {
            Self::Avoid(nodes) => {
                hash.add(1);
                nodes.iter().for_each(|&(cell, time)| {
                    hash.add(cell);
                    hash.add(time);
                });
            }
            Self::AvoidMove(a, b, c) => [2, *a, *b, *c].into_iter().for_each(|x| hash.add(x)),
            Self::AvoidDuring(a, b, c) => [3, *a, *b, *c].into_iter().for_each(|x| hash.add(x)),
            Self::MinCost(a) => [4, *a].into_iter().for_each(|x| hash.add(x)),
            Self::MaxCost(a) => [5, *a].into_iter().for_each(|x| hash.add(x)),
        }
        hash.finish()
    }
}

/// Constraints of one agent, prepared for looking them up
#[derive(Default)]
pub struct Rules {
    nodes: FastSet<(Cell, u32)>,
    moves: FastSet<(Cell, Cell, u32)>,
    periods: FastMap<Cell, Vec<(u32, u32)>>,
    min_cost: u32,
    max_cost: u32,
    /// From this time on, time makes no difference
    settled: u32,
}

impl Rules {
    pub fn new<'a>(constraints: impl IntoIterator<Item = &'a Constraint>) -> Self {
        let mut rules = Self {
            max_cost: FOREVER,
            ..Default::default()
        };
        for constraint in constraints {
            let last = match *constraint {
                Constraint::Avoid(ref nodes) => {
                    rules.nodes.extend(nodes.iter().copied());
                    nodes.iter().map(|n| n.1).max().unwrap_or(0)
                }
                Constraint::AvoidMove(from, to, time) => {
                    rules.moves.insert((from, to, time));
                    time
                }
                Constraint::AvoidDuring(cell, from, to) => {
                    rules.periods.entry(cell).or_default().push((from, to));
                    if to >= FOREVER {
                        from
                    } else {
                        to
                    }
                }
                Constraint::MinCost(cost) => {
                    rules.min_cost = rules.min_cost.max(cost);
                    0
                }
                Constraint::MaxCost(cost) => {
                    rules.max_cost = rules.max_cost.min(cost);
                    0
                }
            };
            rules.settled = rules.settled.max(last);
        }
        rules
    }

    fn allows_being(&self, cell: Cell, time: u32) -> bool {
        (self.nodes.is_empty() || !self.nodes.contains(&(cell, time)))
            && self
                .periods
                .get(&cell)
                .is_none_or(|p| p.iter().all(|&(from, to)| time < from || time > to))
    }

    /// Whether an agent may move (or wait), arriving at this time
    pub fn allows(&self, from: Cell, to: Cell, time: u32) -> bool {
        self.allows_being(to, time)
            && (self.moves.is_empty() || !self.moves.contains(&(from, to, time)))
    }

    /// Earliest cost with which an agent may finish at its goal for good
    fn earliest_finish(&self, goal: Cell) -> u32 {
        let nodes = self.nodes.iter().filter(|n| n.0 == goal).map(|n| n.1 + 1);
        let periods = self
            .periods
            .get(&goal)
            .into_iter()
            .flatten()
            .map(|p| p.1.saturating_add(1));
        nodes.chain(periods).max().unwrap_or(0).max(self.min_cost)
    }

    pub fn allow_path(&self, path: &Path) -> bool {
        let goal = path[path.len() - 1];
        cost(path) <= self.max_cost
            && cost(path) >= self.earliest_finish(goal)
            && self.allows_being(path[0], 0)
            && (1..path.len()).all(|t| self.allows(path[t - 1], path[t], t as u32))
    }
}

/// Where other agents are. Only used to choose between equally short paths.
#[derive(Default)]
pub struct Traffic {
    nodes: FastMap<(Cell, u32), u16>,
    /// Moves that would swap places with an agent
    swaps: FastMap<(Cell, Cell, u32), u16>,
    finished: FastMap<Cell, u32>,
    settled: u32,
}

impl Traffic {
    pub fn add(&mut self, path: &Path) {
        for t in 0..path.len() {
            *self.nodes.entry((path[t], t as u32)).or_default() += 1;
            if t > 0 && path[t] != path[t - 1] {
                *self
                    .swaps
                    .entry((path[t], path[t - 1], t as u32))
                    .or_default() += 1;
            }
        }
        self.finished
            .insert(path[path.len() - 1], path.len() as u32);
        self.settled = self.settled.max(path.len() as u32);
    }

    fn conflicts(&self, from: Cell, to: Cell, time: u32) -> u32 {
        let nodes = self.nodes.get(&(to, time)).copied().unwrap_or(0);
        let swaps = self.swaps.get(&(from, to, time)).copied().unwrap_or(0);
        let finished = self.finished.get(&to).is_some_and(|&t| time >= t);
        u32::from(nodes) + u32::from(swaps) + u32::from(finished)
    }
}

/// A shortest path that follows the rules, and of those one with few conflicts.
/// `None` if there is none.
pub fn shortest_path(
    grid: &Grid,
    start: Cell,
    goal: Cell,
    to_goal: &[u16],
    rules: &Rules,
    traffic: &[&Traffic],
) -> Option<Path> {
    let min_cost = rules.earliest_finish(goal);
    search(
        grid,
        start,
        goal,
        to_goal,
        rules,
        traffic,
        min_cost,
        rules.max_cost,
    )
}

/// Earliest time an agent can be at a cell, which it doesn't have to stay at
pub fn earliest_arrival(
    grid: &Grid,
    start: Cell,
    cell: Cell,
    to_cell: &[u16],
    rules: &Rules,
) -> Option<u32> {
    search(grid, start, cell, to_cell, rules, &[], 0, FOREVER).map(|path| cost(&path))
}

#[allow(clippy::too_many_arguments)]
fn search(
    grid: &Grid,
    start: Cell,
    goal: Cell,
    to_goal: &[u16],
    rules: &Rules,
    traffic: &[&Traffic],
    min_cost: u32,
    max_cost: u32,
) -> Option<Path> {
    let from_start = to_goal[start as usize];
    if from_start == UNREACHABLE || min_cost >= FOREVER || !rules.allows_being(start, 0) {
        return None;
    }
    let settled = traffic.iter().map(|t| t.settled).max().unwrap_or(0);
    let settled = settled.max(rules.settled).max(min_cost) + 1;

    // Cell, time and the node before
    let mut nodes = vec![(start, 0, usize::MAX)];
    let estimate = u32::from(from_start).max(min_cost);
    let mut best = FastMap::default();
    best.insert((start, 0), (estimate, 0));
    // Lowest cost first, then fewest conflicts, then latest time
    let mut open = BinaryHeap::from([Reverse((estimate, 0, Reverse(0), 0))]);
    while let Some(Reverse((estimate, conflicts, _, index))) = open.pop() {
        if estimate > max_cost {
            return None;
        }
        let (cell, time, _) = nodes[index];
        if best[&(cell, time.min(settled))] < (estimate, conflicts) {
            continue;
        }
        if cell == goal && time >= min_cost {
            let before = |&i: &usize| Some(nodes[i].2).filter(|&i| i != usize::MAX);
            let mut path: Path = std::iter::successors(Some(index), before)
                .map(|i| nodes[i].0)
                .collect();
            path.reverse();
            return Some(path);
        }
        let time = time + 1;
        for next in grid.moves(cell) {
            let left = to_goal[next as usize];
            if left == UNREACHABLE || !rules.allows(cell, next, time) {
                continue;
            }
            let conflicts = conflicts
                + traffic
                    .iter()
                    .map(|t| t.conflicts(cell, next, time))
                    .sum::<u32>();
            let value = ((time + u32::from(left)).max(min_cost), conflicts);
            let known = best
                .entry((next, time.min(settled)))
                .or_insert((u32::MAX, 0));
            if value < *known {
                *known = value;
                nodes.push((next, time, index));
                open.push(Reverse((value.0, value.1, Reverse(time), nodes.len() - 1)));
            }
        }
    }
    None
}

/// For each time, every cell on any path of exactly this cost that follows the rules
pub fn all_paths(
    grid: &Grid,
    start: Cell,
    to_goal: &[u16],
    rules: &Rules,
    cost: u32,
) -> Vec<Vec<Cell>> {
    let mut layers = vec![vec![start]];
    for time in 1..=cost {
        let mut seen = FastSet::default();
        let mut layer = Vec::new();
        for &cell in &layers[time as usize - 1] {
            for next in grid.moves(cell) {
                let left = to_goal[next as usize];
                if left != UNREACHABLE
                    && time + u32::from(left) <= cost
                    && !seen.contains(&next)
                    && rules.allows(cell, next, time)
                {
                    seen.insert(next);
                    layer.push(next);
                }
            }
        }
        layers.push(layer);
    }
    // Remove dead ends
    for time in (0..cost as usize).rev() {
        let next: FastSet<Cell> = layers[time + 1].iter().copied().collect();
        layers[time].retain(|&cell| {
            grid.moves(cell)
                .any(|n| next.contains(&n) && rules.allows(cell, n, time as u32 + 1))
        });
    }
    layers
}
