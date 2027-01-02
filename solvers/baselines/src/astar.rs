//! A* over the positions of all agents, with operator decomposition and independence
//! detection (Standley, 2010). Only returns solutions that are optimal.

use crate::{
    collisions::update_pairs,
    table::Table,
    world::{Path, World, NO},
};

/// Marks the cell of an agent that has stopped at its goal for good
const STOPPED: u32 = 1 << 31;

/// More would not fit into the server's 512 MB
const MAX_NODES: usize = 12_000_000;
const MAX_STATES: usize = 4_000_000;

const CHUNK: usize = 1 << 16;

/// Collisions with other groups that are told apart
const COLLISIONS: usize = 16;

/// A lower bound on the steps from a cell to an agent's goal
type Heuristic = fn(&mut World, usize, u32) -> u32;

/// With the distance to the goal if there were no walls
pub fn solve_manhattan(world: &mut World) -> Option<Vec<Path>> {
    solve(world, |world, agent, cell| {
        let position = |cell: u32| {
            let tile = world.tiles[cell as usize];
            (tile % world.width, tile / world.width)
        };
        let (from, to) = (position(cell), position(world.goals[agent]));
        from.0.abs_diff(to.0) + from.1.abs_diff(to.1)
    })
}

/// With the length of the shortest path to the goal
pub fn solve_exact(world: &mut World) -> Option<Vec<Path>> {
    solve(world, |world, agent, cell| {
        world.distances[agent].get(&world.neighbours, cell)
    })
}

/// Solve every agent alone, and as long as two groups collide, solve them together
/// instead (independence detection).
fn solve(world: &mut World, heuristic: Heuristic) -> Option<Vec<Path>> {
    let agents = world.agents();
    let mut paths: Vec<Path> = Vec::new();
    let mut pairs = Vec::new();
    let mut traffic = Traffic::new(world);
    for agent in 0..agents {
        paths.extend(search(world, heuristic, &[agent], &traffic)?);
        traffic.add(&paths[agent]);
        update_pairs(&mut pairs, &paths, agent);
    }

    let mut group_of: Vec<usize> = (0..agents).collect();
    while let Some(&(a, b)) = pairs.first() {
        let (keep, remove) = (group_of[a as usize], group_of[b as usize]);
        for group in group_of.iter_mut().filter(|group| **group == remove) {
            *group = keep;
        }
        let (group, others): (Vec<usize>, Vec<usize>) =
            (0..agents).partition(|&agent| group_of[agent] == keep);
        let mut traffic = Traffic::new(world);
        others.iter().for_each(|&agent| traffic.add(&paths[agent]));
        let found = search(world, heuristic, &group, &traffic)?;
        for (&agent, path) in group.iter().zip(found) {
            paths[agent] = path;
        }
        for &agent in &group {
            update_pairs(&mut pairs, &paths, agent);
        }
    }
    Some(paths)
}

/// The decision of one agent for one time step. The agents of a group decide one after
/// the other (operator decomposition), so its ancestors have the decisions of the others.
#[derive(Clone, Copy)]
struct Node {
    before: u32,
    /// Where the agent goes, and whether it has `STOPPED`
    cell: u32,
    /// Sum of costs so far
    cost: u32,
    /// How many decisions were made, including one for the start of each agent
    decisions: u32,
}

/// Grows without moving the nodes, which would need twice the memory for a moment
#[derive(Default)]
struct Nodes(Vec<Vec<Node>>);

impl Nodes {
    fn len(&self) -> usize {
        self.0
            .last()
            .map_or(0, |last| (self.0.len() - 1) * CHUNK + last.len())
    }

    fn get(&self, node: u32) -> Node {
        self.0[node as usize / CHUNK][node as usize % CHUNK]
    }

    fn push(&mut self, node: Node) -> u32 {
        let id = self.len();
        if id.is_multiple_of(CHUNK) {
            self.0.push(Vec::with_capacity(CHUNK));
        }
        self.0[id / CHUNK].push(node);
        id as u32
    }
}

/// Nodes to look at, those with the lowest total cost first. Of these, those with the
/// fewest collisions with other groups, and then the newest.
#[derive(Default)]
struct Open {
    buckets: Vec<Vec<u32>>,
    /// All buckets before are empty. Costs and collisions never go down along a path.
    first: usize,
}

impl Open {
    fn push(&mut self, extra_cost: u32, collisions: usize, node: u32) {
        let bucket = extra_cost as usize * COLLISIONS + collisions.min(COLLISIONS - 1);
        if bucket >= self.buckets.len() {
            self.buckets.resize_with(bucket + 1, Vec::new);
        }
        self.buckets[bucket].push(node);
    }

    fn pop(&mut self) -> Option<(u32, usize, u32)> {
        while let Some(bucket) = self.buckets.get_mut(self.first) {
            if let Some(node) = bucket.pop() {
                let extra_cost = self.first / COLLISIONS;
                return Some((extra_cost as u32, self.first % COLLISIONS, node));
            }
            *bucket = Vec::new();
            self.first += 1;
        }
        None
    }
}

/// Paths of a group of agents with the lowest possible cost. Of these, it prefers those
/// that collide less with others, but that is not guaranteed.
fn search(
    world: &mut World,
    heuristic: Heuristic,
    group: &[usize],
    traffic: &Traffic,
) -> Option<Vec<Path>> {
    let size = group.len();
    let mut nodes = Nodes::default();
    let mut open = Open::default();
    // Lowest cost to get to the positions of all agents, by a hash of 63 bits
    let mut seen = Table::new(1 << 11);
    let mut states = 0;
    for (i, &agent) in group.iter().enumerate() {
        let start = world.starts[agent];
        if heuristic(world, agent, start) == NO {
            return None;
        }
        nodes.push(Node {
            before: (i as u32).wrapping_sub(1),
            cell: start,
            cost: 0,
            decisions: i as u32 + 1,
        });
    }
    open.push(0, 0, size as u32 - 1);

    // Where the agents are, and where those that have decided go next
    let (mut now, mut next) = (vec![NO; size], vec![NO; size]);
    let mut looked_at = 0;
    while let Some((extra_cost, collisions, id)) = open.pop() {
        looked_at += 1;
        let full = nodes.len() > MAX_NODES || states >= MAX_STATES;
        if full || looked_at % 1024 == 0 && world.out_of_time() {
            return None;
        }
        let node = nodes.get(id);
        let (decided, time) = (
            node.decisions as usize % size,
            node.decisions / size as u32 - 1,
        );
        let mut ancestor = node;
        for cell in next[..decided].iter_mut().rev() {
            *cell = ancestor.cell;
            ancestor = nodes.get(ancestor.before);
        }
        for (i, cell) in now.iter_mut().enumerate().rev() {
            *cell = ancestor.cell;
            if i > 0 {
                ancestor = nodes.get(ancestor.before);
            }
        }
        if decided == 0 && now.iter().all(|cell| cell & STOPPED != 0) {
            return Some(paths(&nodes, id, size));
        }

        let (agent, from) = (group[decided], now[decided]);
        let stopped = from & STOPPED != 0;
        let mut options = [NO; 6];
        if stopped {
            options[0] = from;
        } else {
            options[..4].copy_from_slice(&world.neighbours[from as usize]);
            options[4] = from;
            if from == world.goals[agent] {
                options[5] = from | STOPPED;
            }
        }
        let estimate = if stopped {
            0
        } else {
            heuristic(world, agent, from)
        };
        for to in options.into_iter().filter(|&to| to != NO) {
            let (stops, cell) = (to & STOPPED != 0, to & !STOPPED);
            let in_the_way = (0..decided).any(|other| {
                let (theirs, before) = (next[other] & !STOPPED, now[other] & !STOPPED);
                theirs == cell || before == cell && theirs == from & !STOPPED
            });
            let parked = now[decided + 1..].contains(&(cell | STOPPED));
            if in_the_way || parked {
                continue;
            }
            let cost = node.cost + u32::from(!stops);
            next[decided] = to;
            if decided + 1 == size {
                let key = hash(&next);
                let known = seen.get(key);
                // `NO` is more than any cost
                if known <= cost {
                    continue;
                }
                states += usize::from(known == NO);
                seen.insert(key, cost);
            }
            let left = if stops {
                0
            } else {
                heuristic(world, agent, cell)
            };
            let collides = match (stopped, stops) {
                (true, _) => false,
                (false, true) => traffic.passes_after(cell, time),
                (false, false) => traffic.collides(from, cell, time),
            };
            let child = nodes.push(Node {
                before: id,
                cell: to,
                cost,
                decisions: node.decisions + 1,
            });
            let extra_cost = extra_cost + u32::from(!stops) + left - estimate;
            open.push(extra_cost, collisions + usize::from(collides), child);
        }
    }
    None
}

fn hash(cells: &[u32]) -> u64 {
    let mix = |hash: u64, &cell: &u32| {
        let hash = (hash ^ u64::from(cell)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        hash ^ hash >> 32
    };
    cells.iter().fold(0, mix) >> 1
}

/// The decisions that led to a node, by agent
fn paths(nodes: &Nodes, last: u32, size: usize) -> Vec<Path> {
    let mut paths = vec![Path::new(); size];
    let mut id = last;
    while id != NO {
        let node = nodes.get(id);
        if node.cell & STOPPED == 0 {
            paths[(node.decisions as usize - 1) % size].push(node.cell);
        }
        id = node.before;
    }
    paths.iter_mut().for_each(|path| path.reverse());
    paths
}

/// Where the agents of other groups are
struct Traffic {
    /// Agent by cell and time. If two collide, only one of them.
    at: Table,
    /// From when on an agent stays at a cell for good
    parked: Vec<u32>,
    /// When the last agent passes a cell
    last: Vec<u32>,
    agents: u32,
}

impl Traffic {
    fn new(world: &World) -> Self {
        let cells = world.neighbours.len();
        Self {
            at: Table::new(1 << 12),
            parked: vec![NO; cells],
            last: vec![0; cells],
            agents: 0,
        }
    }

    fn key(cell: u32, time: u32) -> u64 {
        u64::from(cell) << 32 | u64::from(time)
    }

    fn add(&mut self, path: &Path) {
        for (time, &cell) in path.iter().enumerate() {
            self.at.insert(Self::key(cell, time as u32), self.agents);
            let last = &mut self.last[cell as usize];
            *last = (*last).max(time as u32);
        }
        self.parked[path[path.len() - 1] as usize] = path.len() as u32 - 1;
        self.agents += 1;
    }

    /// Does an agent that leaves a cell at a time get in the way of others?
    fn collides(&self, from: u32, to: u32, time: u32) -> bool {
        let at = |cell, time| self.at.get(Self::key(cell, time));
        let other = at(to, time);
        self.parked[to as usize] <= time + 1
            || at(to, time + 1) != NO
            || from != to && other != NO && at(from, time + 1) == other
    }

    fn passes_after(&self, cell: u32, time: u32) -> bool {
        self.last[cell as usize] > time
    }
}
