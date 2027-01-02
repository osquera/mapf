//! Enhanced conflict-based search (Barer et al., 2014): like CBS, but takes the solution
//! with the fewest collisions among those that can cost at most 10% more than the best.

use std::rc::Rc;

use crate::{
    collisions::{collision, update_pairs, Collision},
    focal::Focal,
    table::Table,
    world::cost,
    Path, World, NO,
};

/// What an agent may not do
#[derive(Clone, Copy)]
enum Rule {
    /// Be at a cell at a time
    Be { cell: u32, time: u32 },
    /// Arrive at a cell from another at a time
    Move { from: u32, to: u32, time: u32 },
    /// Be at a cell at a time or later
    After { cell: u32, time: u32 },
    /// Stop at its goal at a time or earlier
    Stop { time: u32 },
}

struct Node {
    parent: u32,
    /// The rule that this node adds to those of its parents
    rule: Option<(u32, Rule)>,
    paths: Vec<Rc<Path>>,
    /// Lowest possible cost of each agent under the rules
    bounds: Vec<u32>,
    pairs: Vec<(u32, u32)>,
}

impl Node {
    fn cost(&self) -> u32 {
        self.paths.iter().map(|path| cost(path)).sum()
    }
}

pub fn solve(world: &mut World) -> Option<Vec<Path>> {
    let agents = world.agents();
    let mut traffic = Traffic::new(world.neighbours.len());
    let mut root = Node {
        parent: NO,
        rule: None,
        paths: Vec::new(),
        bounds: Vec::new(),
        pairs: Vec::new(),
    };
    for agent in 0..agents {
        let (path, bound) = find_path(world, &traffic, agent, &[])?;
        traffic.add(&path);
        root.paths.push(Rc::new(path));
        root.bounds.push(bound);
        update_pairs(&mut root.pairs, &root.paths, agent);
    }

    let bound = root.bounds.iter().sum();
    let mut open = Focal::new(bound);
    open.push(bound, root.cost(), 0, 0);
    let mut nodes = vec![root];
    while let Some(index) = open.pop() {
        let node = &nodes[index as usize];
        let Some(&(a, b)) = node.pairs.first() else {
            return Some(node.paths.iter().map(|path| path.to_vec()).collect());
        };
        for rule in rules(a, b, node) {
            if world.out_of_time() {
                return None;
            }
            if let Some(child) = child(world, &mut traffic, &nodes, index, rule) {
                let (bound, cost) = (child.bounds.iter().sum(), child.cost());
                let rank = (child.pairs.len() as u64) << 32 | u64::from(cost);
                open.push(bound, cost, rank, nodes.len() as u32);
                nodes.push(child);
            }
        }
        // Won't be needed again
        nodes[index as usize].paths = Vec::new();
    }
    None
}

/// Two rules, of which every solution follows at least one
fn rules(a: u32, b: u32, node: &Node) -> [(u32, Rule); 2] {
    let [p, q] = [a, b].map(|agent| &node.paths[agent as usize]);
    match collision(p, q).expect("the pair collides") {
        Collision::Meet { cell, time } => {
            [(a, Rule::Be { cell, time }), (b, Rule::Be { cell, time })]
        }
        Collision::Swap { from, to, time } => {
            let back = Rule::Move {
                from: to,
                to: from,
                time,
            };
            [(a, Rule::Move { from, to, time }), (b, back)]
        }
        Collision::Parked { agent, cell, time } => {
            let (stopped, other) = if agent == 0 { (a, b) } else { (b, a) };
            [
                (stopped, Rule::Stop { time }),
                (other, Rule::After { cell, time }),
            ]
        }
    }
}

fn child(
    world: &mut World,
    traffic: &mut Traffic,
    nodes: &[Node],
    parent: u32,
    (agent, rule): (u32, Rule),
) -> Option<Node> {
    let mut rules = vec![rule];
    let mut above = parent;
    while above != NO {
        let node = &nodes[above as usize];
        rules.extend(node.rule.filter(|rule| rule.0 == agent).map(|rule| rule.1));
        above = node.parent;
    }
    let node = &nodes[parent as usize];
    let agent = agent as usize;
    traffic.clear();
    for path in (0..node.paths.len()).filter(|&a| a != agent) {
        traffic.add(&node.paths[path]);
    }
    let (path, bound) = find_path(world, traffic, agent, &rules)?;
    let mut child = Node {
        parent,
        rule: Some((agent as u32, rule)),
        paths: node.paths.clone(),
        bounds: node.bounds.clone(),
        pairs: node.pairs.clone(),
    };
    child.paths[agent] = Rc::new(path);
    child.bounds[agent] = bound.max(child.bounds[agent]);
    update_pairs(&mut child.pairs, &child.paths, agent);
    Some(child)
}

/// Where the other agents are, to collide with few of them
struct Traffic {
    /// How many are at a cell at a time, and how many go from one cell to another
    counts: Table,
    /// When an agent stops at each cell for good
    parked: Vec<u32>,
    stopped: Vec<u32>,
}

impl Traffic {
    fn new(cells: usize) -> Self {
        Self {
            counts: Table::new(1 << 12),
            parked: vec![NO; cells],
            stopped: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.counts.clear();
        for cell in self.stopped.drain(..) {
            self.parked[cell as usize] = NO;
        }
    }

    /// Cells are below 2^20, so that both fit with the time
    fn key(from: u32, to: u32, time: u32) -> u64 {
        u64::from(from) << 44 | u64::from(to) << 24 | u64::from(time)
    }

    fn add(&mut self, path: &Path) {
        for (time, &cell) in path.iter().enumerate() {
            self.counts.count(Self::key(cell, cell, time as u32));
            if time > 0 && path[time - 1] != cell {
                self.counts
                    .count(Self::key(path[time - 1], cell, time as u32));
            }
        }
        let goal = path[path.len() - 1];
        self.parked[goal as usize] = cost(path);
        self.stopped.push(goal);
    }

    fn collisions(&self, from: u32, to: u32, time: u32) -> u32 {
        let count = |from, to| match self.counts.get(Self::key(from, to, time)) {
            NO => 0,
            count => count,
        };
        let swaps = if from == to { 0 } else { count(to, from) };
        count(to, to) + swaps + u32::from(self.parked[to as usize] < time)
    }
}

/// A path that follows the rules, and the cost that no such path can be below
fn find_path(
    world: &mut World,
    traffic: &Traffic,
    agent: usize,
    rules: &[Rule],
) -> Option<(Path, u32)> {
    let (start, goal) = (world.starts[agent], world.goals[agent]);
    let shortest = world.shortest(agent);
    if shortest == NO {
        return None;
    }
    let earliest = rules.iter().map(|&rule| match rule {
        Rule::Stop { time } => time + 1,
        Rule::Be { cell, time } if cell == goal => time + 1,
        _ => 0,
    });
    let earliest = earliest.max().unwrap_or(0);
    let allows = |from: u32, to: u32, at: u32| {
        rules.iter().all(|&rule| match rule {
            Rule::Be { cell, time } => cell != to || time != at,
            Rule::Move {
                from: a,
                to: b,
                time,
            } => a != from || b != to || time != at,
            Rule::After { cell, time } => cell != to || at < time,
            Rule::Stop { .. } => true,
        })
    };

    let first = shortest.max(earliest);
    let mut open = Focal::new(first);
    let mut seen = Table::new(1 << 10);
    // Cell, time, collisions so far, and the node before
    let mut nodes = vec![(start, 0, 0, NO)];
    open.push(first, first, 0, 0);
    while let Some(bound) = open.lowest_bound() {
        let index = open.pop()?;
        let (cell, time, collisions, _) = nodes[index as usize];
        if cell == goal && time >= earliest {
            let mut path = Vec::new();
            let mut index = index;
            while index != NO {
                path.push(nodes[index as usize].0);
                index = nodes[index as usize].3;
            }
            path.reverse();
            return Some((path, bound));
        }
        if nodes.len() > 1_000_000 {
            return None;
        }
        for to in world.neighbours[cell as usize].into_iter().chain([cell]) {
            let time = time + 1;
            if to == NO
                || !allows(cell, to, time)
                || !seen.insert_new(u64::from(to) << 32 | u64::from(time))
            {
                continue;
            }
            let left = world.distances[agent].get(&world.neighbours, to);
            let total = (time + left).max(earliest);
            let collisions = collisions + traffic.collisions(cell, to, time);
            // Few collisions, then a short path, then close to the goal
            let rank = u64::from(collisions) << 40 | u64::from(total) << 20;
            let rank = rank | u64::from(0xf_ffff - time.min(0xf_ffff));
            open.push(total, total, rank, nodes.len() as u32);
            nodes.push((to, time, collisions, index));
        }
    }
    None
}
