//! Finds the lowest possible sum of costs of a MAPF problem, or a cost that no
//! solution can be below. Follows the arena's rules: agents move up, down, left, right
//! or wait, can't share a cell or swap places, and stay at their goals.

mod cover;
mod grid;
mod group;
mod hash;
mod single;

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use grid::{cost, UNREACHABLE};
pub use grid::{Cell, Grid, Path};
use group::{have_conflict, Agent, Cache, Outcome, Search, World};
use hash::FastSet;
use single::{shortest_path, Rules, Traffic};

pub struct Bound {
    /// No solution costs less
    pub cost: u32,
    /// Paths with exactly this cost, if found
    pub paths: Option<Vec<Path>>,
}

/// `None` if an agent can't reach its goal.
pub fn solve(grid: &Grid, starts: &[Cell], goals: &[Cell], limit: Duration) -> Option<Bound> {
    let deadline = Instant::now() + limit;
    let agents = starts.iter().zip(goals).map(|(&start, &goal)| {
        let to_goal = grid.distances(goal, &[]);
        (to_goal[start as usize] != UNREACHABLE).then_some(Agent {
            start,
            goal,
            to_goal,
        })
    });
    let world = World {
        grid,
        agents: agents.collect::<Option<_>>()?,
    };

    let mut paths: Vec<Rc<Path>> = Vec::new();
    let mut traffic = Traffic::default();
    for Agent {
        start,
        goal,
        to_goal,
    } in &world.agents
    {
        let path = shortest_path(grid, *start, *goal, to_goal, &Rules::new([]), &[&traffic])?;
        traffic.add(&path);
        paths.push(Rc::new(path));
    }

    // Solve every agent alone, and as long as two groups are in conflict, solve them
    // together instead (independence detection, Standley 2010)
    let mut groups: Vec<Group> = (0..paths.len())
        .map(|i| Group {
            agents: vec![i],
            cost: cost(&paths[i]),
            solved: true,
        })
        .collect();
    let mut group_of: Vec<usize> = (0..paths.len()).collect();
    let mut conflicts = FastSet::default();
    for b in 0..paths.len() {
        conflicts.extend(
            (0..b)
                .filter(|&a| have_conflict(&paths[a], &paths[b]))
                .map(|a| (a, b)),
        );
    }

    let mut cache = Cache::default();
    // Those of groups that we gave up on don't matter
    while let Some(&(a, b)) = conflicts
        .iter()
        .filter(|(a, b)| groups[group_of[*a]].solved && groups[group_of[*b]].solved)
        .min()
    {
        let (keep, remove) = (group_of[a], group_of[b]);
        let empty = Group {
            agents: Vec::new(),
            cost: 0,
            solved: true,
        };
        let removed = std::mem::replace(&mut groups[remove], empty);
        let group = &mut groups[keep];
        group.agents.extend(removed.agents);
        group.agents.sort_unstable();
        group.cost += removed.cost;
        group
            .agents
            .iter()
            .for_each(|&agent| group_of[agent] = keep);

        let mut outside = Traffic::default();
        let others = (0..paths.len()).filter(|&i| group_of[i] != keep);
        others.for_each(|i| outside.add(&paths[i]));
        // Leave time for the other groups
        let now = Instant::now();
        let deadline = now + deadline.saturating_duration_since(now) / 2;
        let search = Search::new(&world, &mut cache, group.agents.clone(), &outside, deadline);
        match search.solve(group.cost) {
            Outcome::Optimal(found) => {
                group.cost = found.iter().map(|path| cost(path)).sum();
                for (&agent, path) in group.agents.iter().zip(found) {
                    paths[agent] = path;
                }
            }
            Outcome::AtLeast(cost) => {
                group.cost = group.cost.max(cost);
                group.solved = false;
                continue;
            }
        }
        conflicts.retain(|(a, b)| group_of[*a] != keep && group_of[*b] != keep);
        for &a in &group.agents {
            for b in (0..paths.len()).filter(|&b| group_of[b] != keep) {
                if have_conflict(&paths[a], &paths[b]) {
                    conflicts.insert((a.min(b), a.max(b)));
                }
            }
        }
    }

    let solved = groups.iter().all(|group| group.solved);
    Some(Bound {
        cost: groups.iter().map(|group| group.cost).sum(),
        paths: solved.then(|| paths.iter().map(|path| path.to_vec()).collect()),
    })
}

struct Group {
    agents: Vec<usize>,
    /// The group's agents can't cost less, even without the others
    cost: u32,
    /// Whether `cost` is that of their current paths
    solved: bool,
}
