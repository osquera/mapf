//! LaCAM (Okumura, 2023): a depth-first search over the positions of all agents, with
//! PIBT to find the next ones. Coming back to the same positions adds constraints.

use std::collections::{HashMap, VecDeque};

use crate::{
    pibt::{remove_waiting_at_goal, Pibt},
    Path, World, NO,
};

/// Positions of all agents
struct Node {
    cells: Vec<u32>,
    parent: u32,
    priorities: Vec<f32>,
    /// Agents by priority
    order: Vec<u32>,
    /// Where some agents have to go next, for the next times we come here
    constraints: VecDeque<Vec<(u32, u32)>>,
}

impl Node {
    fn new(cells: Vec<u32>, parent: u32, priorities: Vec<f32>) -> Self {
        let mut order: Vec<u32> = (0..cells.len() as u32).collect();
        order.sort_by(|&a, &b| priorities[b as usize].total_cmp(&priorities[a as usize]));
        Self {
            cells,
            parent,
            priorities,
            order,
            constraints: VecDeque::from([Vec::new()]),
        }
    }
}

pub fn solve(world: &mut World) -> Option<Vec<Path>> {
    let agents = world.agents();
    let far: Vec<f32> = (0..agents)
        .map(|a| world.shortest(a) as f32 / 1e5)
        .collect();
    let mut nodes = vec![Node::new(world.starts.clone(), NO, far)];
    let mut known = HashMap::from([(world.starts.clone(), 0)]);
    let mut open = vec![0];
    let mut pibt = Pibt::new(world.neighbours.len());
    let end = loop {
        let current = *open.last()?;
        let node = &mut nodes[current as usize];
        if node.cells == world.goals {
            break current;
        }
        let Some(constraint) = node.constraints.pop_front() else {
            open.pop();
            continue;
        };
        if constraint.len() < agents {
            let agent = node.order[constraint.len()];
            let cell = node.cells[agent as usize];
            let mut options: Vec<u32> = world.neighbours[cell as usize]
                .into_iter()
                .filter(|&cell| cell != NO)
                .chain([cell])
                .collect();
            let count = options.len();
            options.rotate_left(pibt.rng.below(count));
            for cell in options {
                let mut longer = constraint.clone();
                longer.push((agent, cell));
                node.constraints.push_back(longer);
            }
        }
        let Some(cells) = next_cells(world, &mut pibt, node, &constraint) else {
            continue;
        };
        if let Some(&node) = known.get(&cells) {
            open.push(node);
            continue;
        }
        let priorities = (0..agents).map(|a| match cells[a] == world.goals[a] {
            true => node.priorities[a].fract(),
            false => node.priorities[a] + 1.0,
        });
        let next = Node::new(cells.clone(), current, priorities.collect());
        open.push(nodes.len() as u32);
        known.insert(cells, nodes.len() as u32);
        nodes.push(next);
    };

    let mut paths = vec![Path::new(); agents];
    let mut current = end;
    while current != NO {
        let node = &nodes[current as usize];
        for (path, &cell) in paths.iter_mut().zip(&node.cells) {
            path.push(cell);
        }
        current = node.parent;
    }
    for path in &mut paths {
        path.reverse();
        remove_waiting_at_goal(path);
    }
    Some(paths)
}

fn next_cells(
    world: &mut World,
    pibt: &mut Pibt,
    node: &Node,
    constraint: &[(u32, u32)],
) -> Option<Vec<u32>> {
    pibt.start(&node.cells);
    for &(agent, cell) in constraint {
        if !pibt.force(agent as usize, cell) {
            return None;
        }
    }
    for &agent in &node.order {
        let agent = agent as usize;
        if pibt.next_of(agent).is_none()
            && !pibt.step(agent, &mut world.distances, &world.neighbours)
        {
            return None;
        }
    }
    let cells: Vec<u32> = (0..node.cells.len())
        .map(|agent| pibt.next_of(agent))
        .collect::<Option<_>>()?;
    // Agents that had to stay may be where a constraint sends another
    pibt.start(&node.cells);
    let valid = (0..cells.len()).all(|agent| pibt.force(agent, cells[agent]));
    valid.then_some(cells)
}
