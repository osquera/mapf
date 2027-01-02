//! Prioritized planning (Erdmann and Lozano-Pérez, 1987): plans one agent after the
//! other, around the paths of those before it.

use crate::{
    plan::{Plan, Search},
    Path, World,
};

pub fn solve(world: &mut World) -> Option<Vec<Path>> {
    Some(plan(world, usize::MAX, 29e9)?.paths)
}

/// Plan one agent after the other. Those that get stuck go first in the next try.
pub fn plan(world: &mut World, tries: usize, budget: f64) -> Option<Plan> {
    let n = world.starts.len();
    let mut search = Search::new();
    let mut order: Vec<usize> = (0..n).collect();
    let far: Vec<u32> = (0..n).map(|a| world.shortest(a)).collect();
    order.sort_by_key(|&a| std::cmp::Reverse(far[a]));
    for _ in 0..tries {
        let mut plan = Plan::new(n, world.neighbours.len());
        let stuck = (0..n).find(|&i| {
            let a = order[i];
            if world.instructions() > budget {
                return true;
            }
            let max = far[a] * 2 + plan.horizon + 100;
            match search.path(world, &plan, a, max, 30_000) {
                Some(path) => plan.add(a, path),
                None => return true,
            }
            false
        });
        let Some(i) = stuck else { return Some(plan) };
        if world.instructions() > budget {
            return None;
        }
        order[..=i].rotate_right(1);
    }
    None
}
