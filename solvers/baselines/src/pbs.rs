//! Priority-based search (Ma et al., 2019): a depth-first search for who has to give way
//! to whom. Starts with everyone's shortest path, and decides only where two collide.

use std::rc::Rc;

use crate::{
    collisions::{collision, update_pairs},
    plan::{Plan, Search},
    world::cost,
    Path, World,
};

#[derive(Clone)]
struct Node {
    paths: Vec<Rc<Path>>,
    /// Agents that the second one has to give way to
    priorities: Vec<(u32, u32)>,
    /// Agents that collide
    pairs: Vec<(u32, u32)>,
}

impl Node {
    fn cost(&self) -> u32 {
        self.paths.iter().map(|path| cost(path)).sum()
    }

    /// All that an agent has to give way to, or that have to give way to it. The agents
    /// that come last give way to the most others.
    fn related(&self, agent: u32, above: bool) -> Vec<u32> {
        fn visit(node: &Node, agent: u32, above: bool, found: &mut Vec<u32>) {
            for &(high, low) in &node.priorities {
                let (from, to) = if above { (low, high) } else { (high, low) };
                if from == agent && !found.contains(&to) {
                    visit(node, to, above, found);
                }
            }
            found.push(agent);
        }
        let mut found = Vec::new();
        visit(self, agent, above, &mut found);
        found.pop();
        if !above {
            found.reverse();
        }
        found
    }
}

pub fn solve(world: &mut World) -> Option<Vec<Path>> {
    let agents = world.agents();
    let mut search = Search::new();
    // Only has the paths to avoid, while one is planned
    let mut plan = Plan::new(agents, world.neighbours.len());
    let mut root = Node {
        paths: Vec::new(),
        priorities: Vec::new(),
        pairs: Vec::new(),
    };
    for agent in 0..agents {
        let max = world.shortest(agent);
        let path = search.path(world, &plan, agent, max, usize::MAX)?;
        root.paths.push(Rc::new(path));
        update_pairs(&mut root.pairs, &root.paths, agent);
    }

    let mut open = vec![root];
    while let Some(node) = open.pop() {
        let Some(&(a, b)) = node.pairs.first() else {
            return Some(node.paths.iter().map(|path| path.to_vec()).collect());
        };
        if world.out_of_time() {
            return None;
        }
        let mut children: Vec<Node> = [(a, b), (b, a)]
            .into_iter()
            .filter(|&(high, low)| !node.related(high, true).contains(&low))
            .filter_map(|(high, low)| {
                let mut child = node.clone();
                child.priorities.push((high, low));
                give_way(world, &mut search, &mut plan, &mut child, low).then_some(child)
            })
            .collect();
        // The cheaper one first
        children.sort_by_key(|child| std::cmp::Reverse(child.cost()));
        open.extend(children);
    }
    None
}

/// Find new paths for an agent and those below it. `false` if there are none.
fn give_way(
    world: &mut World,
    search: &mut Search,
    plan: &mut Plan,
    node: &mut Node,
    agent: u32,
) -> bool {
    for low in std::iter::once(agent).chain(node.related(agent, false)) {
        let above = node.related(low, true);
        let path = &node.paths[low as usize];
        if !above
            .iter()
            .any(|&high| collision(path, &node.paths[high as usize]).is_some())
        {
            continue;
        }
        for &high in &above {
            plan.add(high as usize, node.paths[high as usize].to_vec());
        }
        let low = low as usize;
        let max = world.shortest(low) * 2 + plan.horizon + 100;
        let path = search.path(world, plan, low, max, 30_000);
        for &high in &above {
            plan.remove(high as usize);
        }
        plan.horizon = 0;
        let Some(path) = path else { return false };
        node.paths[low] = Rc::new(path);
        update_pairs(&mut node.pairs, &node.paths, low);
    }
    true
}
