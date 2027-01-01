//! LaCAM, a search over the positions of all agents that is fast because it only
//! looks at a few of the ways to get from one step to the next. The plans it finds
//! are valid, but not the shortest.
//!
//! Okumura, "LaCAM: Search-Based Algorithm for Quick Multi-Agent Pathfinding", AAAI
//! 2023, <https://doi.org/10.1609/aaai.v37i10.26377>. Steps are generated with PIBT,
//! <https://doi.org/10.1016/j.artint.2022.103752>, and agents that meet in a corridor
//! back up to where they can pass each other, as in <https://doi.org/10.24963/ijcai.2023/28>.
//! Two agents never trade cells in one step, since that is a collision.

#[cfg(target_arch = "wasm32")]
mod wasm;

use std::collections::{HashMap, HashSet, VecDeque};

/// Position in the map's tiles
pub type Cell = usize;

const NOBODY: usize = usize::MAX;
const UNREACHABLE: u32 = u32::MAX;

/// Agents times nodes to remember before giving up, which takes about 200 MB in a browser
const MAX_POSITIONS: usize = 8_000_000;

/// Returns the cells each agent visits, one per timestep and including its start.
/// Tiles are in rows, and 1 if agents can be there.
pub fn solve(
    tiles: &[u8],
    width: usize,
    agents: &[(Cell, Cell)],
) -> Result<Vec<Vec<Cell>>, String> {
    let (starts, goals): (Vec<Cell>, Vec<Cell>) = agents.iter().copied().unzip();
    for (cells, what) in [(&starts, "start"), (&goals, "goal")] {
        if cells.iter().any(|&cell| tiles.get(cell) != Some(&1)) {
            return Err(format!("An agent's {what} is not on a free cell"));
        }
        if cells.iter().collect::<HashSet<_>>().len() < cells.len() {
            return Err(format!("Two agents have the same {what}"));
        }
    }

    let neighbours = neighbours(tiles, width);
    let distances: Vec<_> = goals.iter().map(|&g| distances(&neighbours, g)).collect();
    if starts
        .iter()
        .zip(&distances)
        .any(|(&s, d)| d[s] == UNREACHABLE)
    {
        return Err("An agent can't reach its goal".to_string());
    }
    let steps = Steps {
        now: vec![NOBODY; tiles.len()],
        next: vec![NOBODY; tiles.len()],
        neighbours,
        distances,
        random: 1,
    };
    search(steps, starts, &goals)
}

fn neighbours(tiles: &[u8], width: usize) -> Vec<Vec<Cell>> {
    let free = |&cell: &Cell| tiles.get(cell) == Some(&1);
    let around = |cell: Cell| {
        let x = cell % width;
        let (left, right) = ((x > 0).then(|| cell - 1), (x + 1 < width).then(|| cell + 1));
        let all = [left, right, cell.checked_sub(width), Some(cell + width)];
        all.into_iter().flatten().filter(free).collect()
    };
    (0..tiles.len()).map(around).collect()
}

fn distances(neighbours: &[Vec<Cell>], goal: Cell) -> Vec<u32> {
    let mut distance = vec![UNREACHABLE; neighbours.len()];
    distance[goal] = 0;
    let mut queue = VecDeque::from([goal]);
    while let Some(cell) = queue.pop_front() {
        for &n in &neighbours[cell] {
            if distance[n] == UNREACHABLE {
                distance[n] = distance[cell] + 1;
                queue.push_back(n);
            }
        }
    }
    distance
}

/// Positions of all agents at one time.
struct Node {
    cells: Vec<Cell>,
    parent: usize,
    /// How long each agent has been on its way; the ones furthest behind go first
    priorities: Vec<f64>,
    order: Vec<usize>,
    /// Where some agents have to go next, for the next steps to try from here
    constraints: VecDeque<Vec<(usize, Cell)>>,
}

impl Node {
    fn new(cells: Vec<Cell>, parent: usize, priorities: Vec<f64>) -> Self {
        let mut order: Vec<usize> = (0..cells.len()).collect();
        order.sort_by(|&a, &b| priorities[b].total_cmp(&priorities[a]));
        Self {
            cells,
            parent,
            priorities,
            order,
            constraints: VecDeque::from([Vec::new()]),
        }
    }
}

fn search(mut steps: Steps, starts: Vec<Cell>, goals: &[Cell]) -> Result<Vec<Vec<Cell>>, String> {
    // Below 1, and higher for agents that are further away
    let size = steps.now.len() as f64;
    let far = starts.iter().zip(&steps.distances);
    let priorities = far.map(|(&s, d)| f64::from(d[s]) / size).collect();

    let mut known = HashMap::from([(starts.clone(), 0)]);
    let mut nodes = vec![Node::new(starts, 0, priorities)];
    let mut open = vec![0];
    while let Some(&current) = open.last() {
        let node = &mut nodes[current];
        if node.cells == goals {
            return Ok(paths(&nodes, current));
        }
        let Some(constraint) = node.constraints.pop_front() else {
            open.pop();
            continue;
        };
        if let Some(&agent) = node.order.get(constraint.len()) {
            let cell = node.cells[agent];
            for &to in steps.neighbours[cell].iter().chain([&cell]) {
                let mut longer = constraint.clone();
                longer.push((agent, to));
                node.constraints.push_back(longer);
            }
        }
        let Some(cells) = steps.generate(node, &constraint) else {
            continue;
        };
        if let Some(&seen) = known.get(&cells) {
            open.push(seen);
            continue;
        }
        let waited = node.priorities.iter().zip(cells.iter().zip(goals));
        let priorities = waited
            .map(|(p, (cell, goal))| if cell == goal { p.fract() } else { p + 1.0 })
            .collect();
        if nodes.len() * goals.len() > MAX_POSITIONS {
            return Err("Gave up, this is too hard for a browser".to_string());
        }
        known.insert(cells.clone(), nodes.len());
        open.push(nodes.len());
        nodes.push(Node::new(cells, current, priorities));
    }
    Err("There is no solution".to_string())
}

fn paths(nodes: &[Node], last: usize) -> Vec<Vec<Cell>> {
    let mut times = vec![last];
    while let Some(&node) = times.last().filter(|&&node| node != 0) {
        times.push(nodes[node].parent);
    }
    let path = |agent: usize| {
        let mut path: Vec<Cell> = times.iter().rev().map(|&t| nodes[t].cells[agent]).collect();
        while path.len() > 1 && path[path.len() - 2] == path[path.len() - 1] {
            path.pop();
        }
        path
    };
    (0..nodes[last].cells.len()).map(path).collect()
}

/// Moves all agents one step without collisions, each towards its goal if it can.
struct Steps {
    neighbours: Vec<Vec<Cell>>,
    /// To each agent's goal
    distances: Vec<Vec<u32>>,
    /// Which agent is in a cell before and after the step
    now: Vec<usize>,
    next: Vec<usize>,
    random: u32,
}

impl Steps {
    fn generate(&mut self, node: &Node, constraint: &[(usize, Cell)]) -> Option<Vec<Cell>> {
        for (agent, &cell) in node.cells.iter().enumerate() {
            self.now[cell] = agent;
        }
        let mut to = vec![NOBODY; node.cells.len()];
        let allowed = constraint.iter().all(|&(agent, cell)| {
            let free = self.is_free(&node.cells, &to, agent, cell);
            if free {
                to[agent] = cell;
                self.next[cell] = agent;
            }
            free
        });
        let moved = allowed
            && node
                .order
                .iter()
                .all(|&agent| to[agent] != NOBODY || self.step(&node.cells, &mut to, agent));

        for &cell in &node.cells {
            self.now[cell] = NOBODY;
            self.next[cell] = NOBODY;
        }
        for &cell in to.iter().filter(|&&cell| cell != NOBODY) {
            self.next[cell] = NOBODY;
        }
        moved.then_some(to)
    }

    /// Whether nobody else goes to a cell, or comes from there to the agent's own.
    fn is_free(&self, from: &[Cell], to: &[Cell], agent: usize, cell: Cell) -> bool {
        let there = self.now[cell];
        let trades = there != NOBODY && there != agent && to[there] == from[agent];
        self.next[cell] == NOBODY && !trades
    }

    /// Choose where an agent goes, after making those in its way move.
    fn step(&mut self, from: &[Cell], to: &mut [Cell], agent: usize) -> bool {
        let here = from[agent];
        let mut options = self.neighbours[here].clone();
        options.push(here);
        for i in (1..options.len()).rev() {
            options.swap(i, self.random_below(i + 1));
        }
        options.sort_by_key(|&cell| self.distances[agent][cell]);
        let best = options[0];
        let partner = self.passing_partner(from, to, agent, best);
        if partner.is_some() {
            options.reverse(); // back up, with the other agent following
        }
        let first = options[0];

        for cell in options {
            if !self.is_free(from, to, agent, cell) {
                continue;
            }
            to[agent] = cell;
            self.next[cell] = agent;
            let there = self.now[cell];
            if there == NOBODY || to[there] != NOBODY || self.step(from, to, there) {
                if let Some(partner) = partner.filter(|&p| cell == first && to[p] == NOBODY) {
                    if self.next[here] == NOBODY {
                        to[partner] = here;
                        self.next[here] = partner;
                    }
                }
                return true;
            }
        }
        to[agent] = here;
        self.next[here] = agent;
        false
    }

    /// An agent that has to get past this one in a corridor, if this one can back up to
    /// where there is room for that.
    fn passing_partner(
        &self,
        from: &[Cell],
        to: &[Cell],
        agent: usize,
        best: Cell,
    ) -> Option<usize> {
        let here = from[agent];
        let ahead = self.now[best];
        if ahead != NOBODY
            && ahead != agent
            && to[ahead] == NOBODY
            && self.must_pass(agent, ahead, here, best)
            && self.can_pass(best, here)
        {
            return Some(ahead);
        }
        let others = self.neighbours[here].iter().filter(|&&cell| cell != best);
        others
            .map(|&cell| self.now[cell])
            .filter(|&other| other != NOBODY)
            .find(|&other| self.must_pass(other, agent, here, best) && self.can_pass(best, here))
    }

    /// Follow a corridor, with one agent pushing another ahead of it, until it ends.
    fn must_pass(&self, pusher: usize, pulled: usize, mut behind: Cell, mut front: Cell) -> bool {
        let (pusher, pulled) = (&self.distances[pusher], &self.distances[pulled]);
        while pusher[front] < pusher[behind] {
            match self.exits(front, behind)[..] {
                [] => break,
                [next] => (behind, front) = (front, next),
                _ => return false,
            }
        }
        pulled[behind] < pulled[front] && (pusher[behind] == 0 || pusher[front] < pusher[behind])
    }

    /// Whether a corridor leads to a place with room to pass.
    fn can_pass(&self, start: Cell, mut front: Cell) -> bool {
        let mut behind = start;
        while front != start {
            match self.exits(front, behind)[..] {
                [] => return false,
                [next] => (behind, front) = (front, next),
                _ => return true,
            }
        }
        false
    }

    /// Ways on from a cell, without dead ends where an agent has arrived.
    fn exits(&self, cell: Cell, from: Cell) -> Vec<Cell> {
        let taken = |cell: Cell| {
            let agent = self.now[cell];
            self.neighbours[cell].len() == 1 && agent != NOBODY && self.distances[agent][cell] == 0
        };
        let around = self.neighbours[cell].iter().copied();
        around
            .filter(|&next| next != from && !taken(next))
            .collect()
    }

    /// Xorshift, which gives the same numbers every time
    fn random_below(&mut self, n: usize) -> usize {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        self.random as usize % n
    }
}
