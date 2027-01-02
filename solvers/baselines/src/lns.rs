//! Large neighbourhood search (Li et al., 2021): starts with prioritized planning, or
//! LaCAM where that fails, and then replans a few agents at a time. Stops when shorter
//! paths are no longer worth the instructions.

use crate::{
    lacam,
    plan::{Plan, Search},
    prioritized,
    world::Rng,
    Path, World, NO,
};

pub fn solve(world: &mut World) -> Option<Vec<Path>> {
    let (agents, cells) = (world.agents(), world.neighbours.len());
    // Mostly for the distances. In a crowd, LaCAM is the better choice
    let budget = agents as f64 * (2e5 + 80.0 * cells as f64);
    let plan = match prioritized::plan(world, 4, budget) {
        Some(plan) => plan,
        None => {
            let mut plan = Plan::new(agents, cells);
            for (agent, path) in lacam::solve(world)?.into_iter().enumerate() {
                plan.add(agent, path);
            }
            plan
        }
    };
    let mut solver = Solver {
        world,
        search: Search::new(),
        rng: Rng::new(),
    };
    Some(solver.improve(plan).paths)
}

struct Solver<'a> {
    world: &'a mut World,
    search: Search,
    rng: Rng,
}

impl Solver<'_> {
    /// An agent with a detour, and those that are in its way
    fn neighbourhood(&mut self, plan: &Plan, size: usize) -> Vec<usize> {
        let n = plan.paths.len();
        let mut seed = self.rng.below(n);
        let mut worst = 0;
        for _ in 0..6 {
            let a = self.rng.below(n);
            let delay = plan.cost(a) - self.world.shortest(a);
            if delay > worst {
                (seed, worst) = (a, delay);
            }
        }
        let mut agents = vec![seed];
        let mut walker = seed;
        for _ in 0..size * 2 {
            let (path, cost) = (&plan.paths[walker], plan.cost(walker));
            if cost > 0 {
                let mut t = self.rng.below(cost as usize) as u32;
                let mut c = path[t as usize];
                for _ in 0..60 {
                    // Steps with which it would arrive earlier than now
                    let mut next = NO;
                    let mut count = 0;
                    for to in self.world.neighbours[c as usize].into_iter().chain([c]) {
                        if to == NO
                            || t + 1 + self.world.distances[walker].get(&self.world.neighbours, to)
                                >= cost
                        {
                            continue;
                        }
                        let other = plan.blocker(self.world, c, to, t);
                        if other != NO
                            && other as usize != walker
                            && !agents.contains(&(other as usize))
                        {
                            agents.push(other as usize);
                            if agents.len() >= size {
                                return agents;
                            }
                        }
                        count += 1;
                        if self.rng.below(count) == 0 {
                            next = to;
                        }
                    }
                    if next == NO {
                        break;
                    }
                    (c, t) = (next, t + 1);
                }
            }
            walker = agents[self.rng.below(agents.len())];
        }
        agents
    }

    fn improve(&mut self, mut plan: Plan) -> Plan {
        let n = plan.paths.len();
        let best: u32 = (0..n).map(|a| self.world.shortest(a)).sum();
        let mut cost: u32 = (0..n).map(|a| plan.cost(a)).sum();
        let (mut mark, mut mark_cost) = (self.world.instructions(), cost);
        let mut dry = 0;
        while cost > best {
            let size = [2, 4, 8, 16][self.rng.below(4)].min(n);
            let mut agents = self.neighbourhood(&plan, size);
            for i in (1..agents.len()).rev() {
                agents.swap(i, self.rng.below(i + 1));
            }
            let old: Vec<(usize, Vec<u32>)> = agents.iter().map(|&a| (a, plan.remove(a))).collect();
            let before: u32 = old.iter().map(|(_, p)| p.len() as u32 - 1).sum();
            let mut left: u32 = agents.iter().map(|&a| self.world.shortest(a)).sum();
            let mut spent = 0;
            let mut done = 0;
            for &a in &agents {
                let least = self.world.shortest(a);
                left -= least;
                // Equally good paths help to get out of dead ends
                let max = before - spent - left;
                let Some(path) = self.search.path(self.world, &plan, a, max, 20_000) else {
                    break;
                };
                spent += path.len() as u32 - 1;
                plan.add(a, path);
                done += 1;
            }
            if done == agents.len() {
                cost -= before - spent;
            } else {
                for &a in &agents[..done] {
                    plan.remove(a);
                }
                for (a, path) in old {
                    plan.add(a, path);
                }
            }
            // The score falls with the logarithm of the instructions: go on while the
            // cost makes up for it
            let t = self.world.instructions();
            if t > 27e9 {
                break;
            }
            if t > mark * 1.15 + 2e6 {
                let gain = 50.0 * best as f64 * (1.0 / cost as f64 - 1.0 / mark_cost as f64);
                let loss = 30.0 / 1e4f64.ln() * (t.max(1e6) / mark.max(1e6)).ln();
                dry = if gain < loss { dry + 1 } else { 0 };
                if dry >= 3 {
                    break;
                }
                (mark, mark_cost) = (t, cost);
            }
        }
        plan
    }
}
