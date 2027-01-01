//! Conflict-based search (Sharon et al. 2015) for a group of agents: plan everyone
//! alone, and as long as two paths conflict, try both ways to forbid the conflict. The
//! cheapest attempt without conflicts is optimal, as each split keeps every solution.
//!
//! The additions that make it fast enough are from the work of Jiaoyang Li et al. on
//! symmetry reasoning (<https://doi.org/10.1016/j.artint.2021.103574>) and heuristics
//! (<https://doi.org/10.24963/ijcai.2019/63>), and of Boyarski et al. on bypassing
//! conflicts (ICAPS 2015).

use std::{cmp::Reverse, collections::BinaryHeap, rc::Rc, time::Instant};

use crate::{
    cover::min_increase,
    grid::{cost, position, Cell, Grid, Path, UNREACHABLE},
    hash::{FastMap, FastSet},
    single::{all_paths, earliest_arrival, shortest_path, Constraint, Rules, Traffic, FOREVER},
};

/// Attempts for finding out how much two agents get in each other's way
const PAIR_SPLITS: usize = 40;
/// Pairs of positions to look at before assuming that two agents can avoid each other
const MAX_JOINT: usize = 3_000_000;
/// Conflicts to remember of each pair of agents
const MAX_CONFLICTS: usize = 6;
const MAX_CACHED_CELLS: usize = 60_000_000;
/// Per level. Hard ones would otherwise use all memory of the computer.
const MAX_BYTES: usize = 1 << 30;

pub struct Agent {
    pub start: Cell,
    pub goal: Cell,
    /// Steps from every cell
    pub to_goal: Vec<u16>,
}

pub struct World<'a> {
    pub grid: &'a Grid,
    pub agents: Vec<Agent>,
}

pub enum Outcome {
    Optimal(Vec<Rc<Path>>),
    /// Ran out of time or memory. No solution costs less than this.
    AtLeast(u32),
}

#[derive(Clone, Copy)]
struct Conflict {
    a: usize,
    b: usize,
    /// Where `a` came from if they swapped places
    from: Option<Cell>,
    cell: Cell,
    time: u32,
}

/// Conflicts between two paths, the earliest first
fn conflicts<'a>(
    a: usize,
    b: usize,
    p: &'a Path,
    q: &'a Path,
) -> impl Iterator<Item = Conflict> + 'a {
    let conflict = move |t: usize| {
        let (cell, other) = (position(p, t), position(q, t));
        let time = t as u32;
        if cell == other {
            return Some(Conflict {
                a,
                b,
                from: None,
                cell,
                time,
            });
        }
        let swapped = t > 0 && position(p, t - 1) == other && position(q, t - 1) == cell;
        swapped.then_some(Conflict {
            a,
            b,
            from: Some(other),
            cell,
            time,
        })
    };
    (0..p.len().max(q.len()))
        .filter_map(conflict)
        .take(MAX_CONFLICTS)
}

pub fn have_conflict(p: &Path, q: &Path) -> bool {
    conflicts(0, 0, p, q).next().is_some()
}

struct Constraints {
    first: Constraint,
    others: Option<Rc<Constraints>>,
}

/// One attempt: constraints, and the best paths that follow them
struct Node {
    paths: Vec<Rc<Path>>,
    constraints: Vec<Option<Rc<Constraints>>>,
    /// Identifies the constraints of each agent
    ids: Vec<u64>,
    conflicts: Vec<Conflict>,
    /// How much solving the conflicts adds at least
    increase: u32,
    /// Whether the increase is as good as we can make it
    estimated: bool,
}

impl Node {
    fn cost(&self) -> u32 {
        self.paths.iter().map(|path| cost(path)).sum()
    }

    fn at_least(&self) -> u32 {
        self.cost() + self.increase
    }

    fn bytes(&self) -> usize {
        let conflicts = self.conflicts.len() * std::mem::size_of::<Conflict>();
        300 + self.paths.len() * 24 + conflicts
    }
}

/// Attempts that haven't been looked at, the most promising first
#[derive(Default)]
struct Open {
    /// Lowest cost first, then fewest conflicts, then newest
    order: BinaryHeap<(Reverse<u32>, Reverse<usize>, usize)>,
    nodes: Vec<Option<Node>>,
    bytes: usize,
}

impl Open {
    fn push(&mut self, node: Node) {
        self.bytes += node.bytes();
        let conflicts = node.conflicts.len();
        self.order.push((
            Reverse(node.at_least()),
            Reverse(conflicts),
            self.nodes.len(),
        ));
        self.nodes.push(Some(node));
    }

    fn pop(&mut self) -> Option<Node> {
        let (_, _, index) = self.order.pop()?;
        let node = self.nodes[index].take()?;
        self.bytes -= node.bytes();
        Some(node)
    }
}

type Nodes = Rc<Vec<(Cell, u32)>>;

/// What two agents mean for each other, given their constraints and costs
struct Pair {
    /// If they can't both keep their cost: positions of each that rule out all the
    /// positions of the other. So one of the two agents has to avoid its own.
    barriers: Option<(Nodes, Nodes)>,
    /// How much they add to the cost at least
    increase: u32,
}

/// Agent, constraints and cost
type PathsKey = (usize, u64, u32);

/// Results that are often needed again
#[derive(Default)]
pub struct Cache {
    rules: FastMap<(usize, u64), Rc<Rules>>,
    all_paths: FastMap<PathsKey, Rc<Vec<Vec<Cell>>>>,
    pairs: FastMap<(PathsKey, PathsKey), Rc<Pair>>,
    to_cell: FastMap<Cell, Rc<Vec<u16>>>,
    cells: usize,
}

/// Constraints for some agents. Every solution follows those of one side of a split.
type Side = Vec<(usize, Constraint)>;

pub struct Search<'a> {
    world: &'a World<'a>,
    cache: &'a mut Cache,
    /// The group's agents in the world. Everything else here uses the index in this.
    agents: Vec<usize>,
    /// Agents of other groups
    outside: &'a Traffic,
    deadline: Instant,
    max_splits: usize,
    /// Estimate the increase of each node, which needs searches for two agents
    estimate: bool,
}

impl<'a> Search<'a> {
    pub fn new(
        world: &'a World<'a>,
        cache: &'a mut Cache,
        agents: Vec<usize>,
        outside: &'a Traffic,
        deadline: Instant,
    ) -> Self {
        Self {
            world,
            cache,
            agents,
            outside,
            deadline,
            max_splits: usize::MAX,
            estimate: true,
        }
    }

    /// Find the cheapest paths, given that they cost at least `known`
    pub fn solve(mut self, known: u32) -> Outcome {
        let rules = Rules::new([]);
        let mut traffic = Traffic::default();
        let mut paths = Vec::new();
        for &agent in &self.agents {
            let Agent {
                start,
                goal,
                to_goal,
            } = &self.world.agents[agent];
            let traffic_now = [self.outside, &traffic];
            let path = shortest_path(
                self.world.grid,
                *start,
                *goal,
                to_goal,
                &rules,
                &traffic_now,
            )
            .expect("goals can be reached");
            traffic.add(&path);
            paths.push(Rc::new(path));
        }
        let n = paths.len();
        let mut root = Node {
            conflicts: Vec::new(),
            constraints: vec![None; n],
            ids: vec![0; n],
            increase: 0,
            estimated: false,
            paths,
        };
        root.increase = known.saturating_sub(root.cost());
        for b in 0..n {
            for a in 0..b {
                root.conflicts
                    .extend(conflicts(a, b, &root.paths[a], &root.paths[b]));
            }
        }
        self.run(root)
    }

    fn run(&mut self, root: Node) -> Outcome {
        let mut open = Open::default();
        open.push(root);
        let mut splits = 0;
        while let Some(mut node) = open.pop() {
            let at_least = node.at_least();
            if node.conflicts.is_empty() {
                return Outcome::Optimal(node.paths);
            }
            let out_of_time = splits >= self.max_splits || Instant::now() > self.deadline;
            if out_of_time || open.bytes > MAX_BYTES {
                return Outcome::AtLeast(at_least);
            }
            if self.estimate && !node.estimated {
                node.increase = node.increase.max(self.increase(&node));
                node.estimated = true;
                if node.at_least() > at_least {
                    open.push(node);
                    continue;
                }
            }
            let children = 'split: loop {
                splits += 1;
                let mut children = Vec::new();
                for side in self.split(&node) {
                    let Some(mut child) = self.child(&node, &side) else {
                        continue;
                    };
                    let bypass = side.len() == 1
                        && child.cost() == node.cost()
                        && child.conflicts.len() < node.conflicts.len();
                    if bypass {
                        // These paths are as short and better, so no need to split
                        node.paths = child.paths;
                        node.conflicts = child.conflicts;
                        if node.conflicts.is_empty() {
                            return Outcome::Optimal(node.paths);
                        }
                        continue 'split;
                    }
                    child.increase = node.at_least().saturating_sub(child.cost());
                    children.push(child);
                }
                break children;
            };
            children.into_iter().for_each(|child| open.push(child));
        }
        // Every attempt failed, so the constraints we started with allow no solution
        Outcome::AtLeast(FOREVER)
    }

    /// The node with more constraints, `None` if an agent can't follow them
    fn child(&mut self, node: &Node, side: &Side) -> Option<Node> {
        let mut constraints = node.constraints.clone();
        let mut ids = node.ids.clone();
        let mut outdated = Vec::new();
        for (agent, constraint) in side {
            let agent = *agent;
            ids[agent] = ids[agent].wrapping_add(constraint.hash());
            let others = constraints[agent].take();
            constraints[agent] = Some(Rc::new(Constraints {
                first: constraint.clone(),
                others,
            }));
            let rules = self.rules(agent, ids[agent], &constraints[agent]);
            if !rules.allow_path(&node.paths[agent]) {
                outdated.push((agent, rules));
            }
        }

        let mut paths = node.paths.clone();
        for (agent, rules) in &outdated {
            let mut traffic = Traffic::default();
            for (other, path) in paths.iter().enumerate() {
                if other != *agent {
                    traffic.add(path);
                }
            }
            let Agent {
                start,
                goal,
                to_goal,
            } = self.agent(*agent);
            let traffic = [self.outside, &traffic];
            let path = shortest_path(self.world.grid, *start, *goal, to_goal, rules, &traffic)?;
            paths[*agent] = Rc::new(path);
        }

        let changed = |agent| outdated.iter().any(|(other, _)| *other == agent);
        let kept = node
            .conflicts
            .iter()
            .filter(|c| !changed(c.a) && !changed(c.b));
        let mut found: Vec<Conflict> = kept.copied().collect();
        for b in 0..paths.len() {
            for a in (0..b).filter(|&a| changed(a) || changed(b)) {
                found.extend(conflicts(a, b, &paths[a], &paths[b]));
            }
        }
        Some(Node {
            paths,
            constraints,
            ids,
            conflicts: found,
            increase: 0,
            estimated: false,
        })
    }

    /// Two sets of constraints, at least one of which each solution follows
    fn split(&mut self, node: &Node) -> [Side; 2] {
        let conflict = self.most_important(node);
        let Conflict {
            a,
            b,
            from,
            cell,
            time,
        } = conflict;

        // An agent waits at its goal when another comes by: either it has to arrive
        // later, or everyone else has to stay away from then on
        let waiting = [a, b].into_iter().find(|&x| time >= cost(&node.paths[x]));
        if let (None, Some(waiting)) = (from, waiting) {
            let others = (0..self.agents.len()).filter(|&x| x != waiting);
            let stay_away = |x| (x, Constraint::AvoidDuring(cell, time, FOREVER));
            let on_time = (waiting, Constraint::MaxCost(time));
            return [
                vec![(waiting, Constraint::MinCost(time + 1))],
                std::iter::once(on_time)
                    .chain(others.map(stay_away))
                    .collect(),
            ];
        }
        if let Some(sides) = self.split_corridor(node, &conflict) {
            return sides;
        }
        let (for_a, for_b) = if let Some((for_a, for_b)) = &self.pair(node, a, b).barriers {
            (
                Constraint::Avoid(for_a.clone()),
                Constraint::Avoid(for_b.clone()),
            )
        } else if let Some(from) = from {
            (
                Constraint::AvoidMove(from, cell, time),
                Constraint::AvoidMove(cell, from, time),
            )
        } else {
            let here = Constraint::Avoid(Rc::new(vec![(cell, time)]));
            (here.clone(), here)
        };
        [vec![(a, for_a)], vec![(b, for_b)]]
    }

    /// The conflict that increases the cost most
    fn most_important(&mut self, node: &Node) -> Conflict {
        let mut rank = |conflict: &Conflict| {
            let Conflict { a, b, time, .. } = *conflict;
            let pair = self.pair(node, a, b);
            let mut has_alternative = |agent: usize| {
                let layers = self.all_paths(node, agent);
                layers
                    .get(time as usize)
                    .is_some_and(|cells| cells.len() > 1)
            };
            let alternatives = if pair.increase > 0 {
                0
            } else {
                u32::from(has_alternative(a)) + u32::from(has_alternative(b))
            };
            (
                pair.barriers.is_none(),
                pair.increase == 0,
                alternatives,
                Reverse(pair.increase),
                time,
            )
        };
        *node
            .conflicts
            .iter()
            .min_by_key(|c| rank(c))
            .expect("there are conflicts")
    }

    /// Two agents that meet in a corridor without room to pass: one of them has to let
    /// the other through first, or take another way.
    fn split_corridor(&mut self, node: &Node, conflict: &Conflict) -> Option<[Side; 2]> {
        let Conflict {
            a,
            b,
            from,
            cell,
            time,
        } = *conflict;
        let grid = self.world.grid;
        let ends = [self.agent(a), self.agent(b)]
            .map(|agent| [agent.start, agent.goal])
            .concat();
        let inside = |cell| grid.neighbours(cell).len() == 2 && !ends.contains(&cell);
        let middle = [Some(cell), from]
            .into_iter()
            .flatten()
            .find(|&cell| inside(cell))?;

        let mut corridor = vec![middle];
        let mut exits = [0; 2];
        for (side, exit) in exits.iter_mut().enumerate() {
            let (mut last, mut cell) = (middle, grid.neighbours(middle)[side]);
            while inside(cell) {
                if cell == middle {
                    return None; // a circle
                }
                corridor.push(cell);
                let next = *grid.neighbours(cell).iter().find(|&&n| n != last)?;
                (last, cell) = (cell, next);
            }
            *exit = cell;
        }
        if exits[0] == exits[1] {
            return None;
        }

        // Both have to be on their way through, in opposite directions
        let exit_of = |path: &Path| {
            let exit = (time as usize..path.len())
                .map(|t| path[t])
                .find(|c| exits.contains(c))?;
            let before = (0..time as usize).rev().map(|t| position(path, t));
            let entrance = before.into_iter().find(|c| exits.contains(c))?;
            (entrance != exit).then_some(exit)
        };
        let (exit_a, exit_b) = (exit_of(&node.paths[a])?, exit_of(&node.paths[b])?);
        if exit_a == exit_b {
            return None;
        }

        // Earliest time at the exit, and the same without going through the corridor
        let mut arrival = |x: usize, exit: Cell| {
            let to_exit = self.distances_to(exit);
            let rules = self.rules(x, node.ids[x], &node.constraints[x]);
            let start = self.agent(x).start;
            let first = earliest_arrival(grid, start, exit, &to_exit, &rules)?;
            let around = match grid.distances(start, &corridor)[exit as usize] {
                UNREACHABLE => FOREVER,
                steps => u32::from(steps),
            };
            Some((first, around.checked_sub(1)?))
        };
        let (first_a, around_a) = arrival(a, exit_a)?;
        let (first_b, around_b) = arrival(b, exit_b)?;
        // Whoever goes second can only enter after the first has left
        let length = corridor.len() as u32 + 1;
        let until_a = around_a.min(first_b + length);
        let until_b = around_b.min(first_a + length);

        let too_early = |path: &Path, exit, until| {
            (0..=until as usize)
                .take(path.len())
                .any(|t| path[t] == exit)
        };
        let both_change = too_early(&node.paths[a], exit_a, until_a)
            && too_early(&node.paths[b], exit_b, until_b);
        both_change.then(|| {
            [
                vec![(a, Constraint::AvoidDuring(exit_a, 0, until_a))],
                vec![(b, Constraint::AvoidDuring(exit_b, 0, until_b))],
            ]
        })
    }

    fn increase(&mut self, node: &Node) -> u32 {
        let pairs: FastSet<(usize, usize)> = node.conflicts.iter().map(|c| (c.a, c.b)).collect();
        let mut pairs: Vec<_> = pairs.into_iter().collect();
        pairs.sort_unstable();
        let edge = |(a, b)| (a, b, self.pair(node, a, b).increase);
        min_increase(
            pairs
                .into_iter()
                .map(edge)
                .filter(|edge| edge.2 > 0)
                .collect(),
        )
    }

    fn pair(&mut self, node: &Node, a: usize, b: usize) -> Rc<Pair> {
        let key = (self.key(node, a), self.key(node, b));
        if let Some(pair) = self.cache.pairs.get(&key) {
            return pair.clone();
        }
        let barriers = self.barriers(node, a, b);
        let mut increase = u32::from(barriers.is_some());
        if self.estimate {
            // Solve the two alone
            let pick = |x: usize| (node.paths[x].clone(), node.constraints[x].clone());
            let ((path_a, constraints_a), (path_b, constraints_b)) = (pick(a), pick(b));
            let root = Node {
                conflicts: conflicts(0, 1, &path_a, &path_b).collect(),
                paths: vec![path_a, path_b],
                constraints: vec![constraints_a, constraints_b],
                ids: vec![node.ids[a], node.ids[b]],
                increase: 0,
                estimated: false,
            };
            let now = root.cost();
            let mut search = Search {
                world: self.world,
                cache: &mut *self.cache,
                agents: vec![self.agents[a], self.agents[b]],
                outside: self.outside,
                deadline: self.deadline,
                max_splits: PAIR_SPLITS,
                estimate: false,
            };
            let least = match search.run(root) {
                Outcome::Optimal(paths) => paths.iter().map(|path| cost(path)).sum(),
                Outcome::AtLeast(cost) => cost,
            };
            increase = increase.max(least - now);
        }
        let pair = Rc::new(Pair { barriers, increase });
        self.cache.pairs.insert(key, pair.clone());
        pair
    }

    /// Follow all shortest paths of both agents together. If they always end up in a
    /// conflict, return the positions of each that rule out every position of the other.
    ///
    /// They do so in any solution: a path to one of these positions can't be a detour,
    /// so it's among the shortest ones that we follow here.
    fn barriers(&mut self, node: &Node, a: usize, b: usize) -> Option<(Nodes, Nodes)> {
        let grid = self.world.grid;
        let layers = [self.all_paths(node, a), self.all_paths(node, b)];
        let rules = [a, b].map(|x| self.rules(x, node.ids[x], &node.constraints[x]));

        let mut together = vec![(layers[0][0][0], layers[1][0][0])];
        // Cells at each time that the agent can't be at if the other keeps its cost
        let mut excluded: [Vec<FastSet<Cell>>; 2] =
            [vec![FastSet::default()], vec![FastSet::default()]];
        let mut work = 0;
        for time in 1..layers[0].len().min(layers[1].len()) {
            let possible = [0, 1].map(|i| layers[i][time].iter().copied().collect::<FastSet<_>>());
            let moves = |i: usize, from: Cell| {
                let (possible, rules): (&FastSet<Cell>, &Rules) = (&possible[i], &rules[i]);
                grid.moves(from)
                    .filter(move |to| possible.contains(to) && rules.allows(from, *to, time as u32))
            };
            let mut next = FastSet::default();
            for &(from_a, from_b) in &together {
                for to_a in moves(0, from_a) {
                    let free = |&to_b: &Cell| to_a != to_b && (to_a, to_b) != (from_b, from_a);
                    next.extend(moves(1, from_b).filter(free).map(|to_b| (to_a, to_b)));
                }
            }
            work += next.len();
            if work > MAX_JOINT {
                return None;
            }
            together = next.into_iter().collect();

            let reached_a: FastSet<Cell> = together.iter().map(|p| p.0).collect();
            let reached_b: FastSet<Cell> = together.iter().map(|p| p.1).collect();
            excluded[0].push(possible[0].difference(&reached_a).copied().collect());
            excluded[1].push(possible[1].difference(&reached_b).copied().collect());
            if together.is_empty() {
                // The first excluded positions on each path are enough
                let barrier = |i: usize| {
                    let mut nodes = Vec::new();
                    for time in 1..excluded[i].len() {
                        let before = |cell: &Cell| {
                            layers[i][time - 1].contains(cell)
                                && !excluded[i][time - 1].contains(cell)
                        };
                        let is_first = |cell: &Cell| {
                            grid.moves(*cell).any(|from| {
                                before(&from) && rules[i].allows(from, *cell, time as u32)
                            })
                        };
                        let first = excluded[i][time].iter().filter(|cell| is_first(cell));
                        nodes.extend(first.map(|&cell| (cell, time as u32)));
                    }
                    nodes.sort_unstable();
                    Rc::new(nodes)
                };
                return Some((barrier(0), barrier(1)));
            }
        }
        None
    }

    fn agent(&self, agent: usize) -> &'a Agent {
        &self.world.agents[self.agents[agent]]
    }

    fn key(&self, node: &Node, agent: usize) -> PathsKey {
        (
            self.agents[agent],
            node.ids[agent],
            cost(&node.paths[agent]),
        )
    }

    fn rules(&mut self, agent: usize, id: u64, constraints: &Option<Rc<Constraints>>) -> Rc<Rules> {
        let list = std::iter::successors(constraints.as_ref(), |c| c.others.as_ref());
        let rules = self.cache.rules.entry((self.agents[agent], id));
        rules
            .or_insert_with(|| Rc::new(Rules::new(list.map(|c| &c.first))))
            .clone()
    }

    fn all_paths(&mut self, node: &Node, agent: usize) -> Rc<Vec<Vec<Cell>>> {
        let key = self.key(node, agent);
        if let Some(layers) = self.cache.all_paths.get(&key) {
            return layers.clone();
        }
        let rules = self.rules(agent, node.ids[agent], &node.constraints[agent]);
        let Agent { start, to_goal, .. } = self.agent(agent);
        let layers = Rc::new(all_paths(self.world.grid, *start, to_goal, &rules, key.2));
        self.cache.cells += layers.iter().map(|layer| layer.len() + 6).sum::<usize>();
        if self.cache.cells > MAX_CACHED_CELLS {
            *self.cache = Cache::default();
        }
        self.cache.all_paths.insert(key, layers.clone());
        layers
    }

    fn distances_to(&mut self, cell: Cell) -> Rc<Vec<u16>> {
        if self.cache.to_cell.len() > 300 {
            self.cache.to_cell.clear();
        }
        let grid = self.world.grid;
        let distances = self.cache.to_cell.entry(cell);
        distances
            .or_insert_with(|| Rc::new(grid.distances(cell, &[])))
            .clone()
    }
}
