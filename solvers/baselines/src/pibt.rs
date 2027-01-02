//! PIBT (Okumura et al., 2019): every agent takes the best free step towards its goal,
//! and the one in its way has to move first. No search, so it can get stuck forever.

use crate::{
    world::{Distances, Rng},
    Path, World, NO,
};

pub fn solve(world: &mut World) -> Option<Vec<Path>> {
    let agents = world.agents();
    let longest = (0..agents).map(|a| world.shortest(a)).max()?;
    if longest == NO {
        return None;
    }
    let mut pibt = Pibt::new(world.neighbours.len());
    let mut cells = world.starts.clone();
    let mut paths: Vec<Path> = cells.iter().map(|&cell| vec![cell]).collect();
    // Time since each agent was last at its goal. Those who wait longest go first
    let mut waited = vec![0u32; agents];
    let mut order: Vec<usize> = (0..agents).collect();
    while cells != world.goals {
        if paths[0].len() as u32 > 10 * longest + 1000 || world.out_of_time() {
            return None;
        }
        order.sort_by_key(|&a| std::cmp::Reverse(waited[a]));
        pibt.start(&cells);
        for &agent in &order {
            if pibt.next_of(agent).is_none() {
                pibt.step(agent, &mut world.distances, &world.neighbours);
            }
        }
        for agent in 0..agents {
            cells[agent] = pibt.next_of(agent)?;
            paths[agent].push(cells[agent]);
            waited[agent] = match cells[agent] == world.goals[agent] {
                true => 0,
                false => waited[agent] + 1,
            };
        }
    }
    for path in &mut paths {
        remove_waiting_at_goal(path);
    }
    Some(paths)
}

pub fn remove_waiting_at_goal(path: &mut Path) {
    while path.len() > 1 && path[path.len() - 2] == path[path.len() - 1] {
        path.pop();
    }
}

/// Plans one step of all agents
pub struct Pibt {
    /// Agent at each cell now, and after the step
    now: Vec<u32>,
    next: Vec<u32>,
    /// Cell of each agent, with `DECIDED` if it is the one after the step
    to: Vec<u32>,
    /// Cells to clear before the next step
    touched: Vec<u32>,
    pub rng: Rng,
}

const DECIDED: u32 = 1 << 31;

impl Pibt {
    pub fn new(cells: usize) -> Self {
        Self {
            now: vec![NO; cells],
            next: vec![NO; cells],
            to: Vec::new(),
            touched: Vec::new(),
            rng: Rng::new(),
        }
    }

    pub fn start(&mut self, cells: &[u32]) {
        for cell in self.touched.drain(..) {
            self.now[cell as usize] = NO;
            self.next[cell as usize] = NO;
        }
        for (agent, &cell) in cells.iter().enumerate() {
            self.now[cell as usize] = agent as u32;
        }
        self.touched.extend(cells);
        self.to.clear();
        self.to.extend(cells);
    }

    pub fn next_of(&self, agent: usize) -> Option<u32> {
        let to = self.to[agent];
        (to & DECIDED != 0).then_some(to & !DECIDED)
    }

    /// Whether the agent can go to a cell, as far as has been decided
    fn is_free(&self, agent: u32, from: u32, cell: u32) -> bool {
        let there = self.now[cell as usize];
        let swaps = there != NO && there != agent && self.next[from as usize] == there;
        self.next[cell as usize] == NO && !swaps
    }

    fn decide(&mut self, agent: usize, cell: u32) {
        self.next[cell as usize] = agent as u32;
        self.to[agent] = cell | DECIDED;
        self.touched.push(cell);
    }

    /// Decide where an agent goes, whether that is good for it or not
    pub fn force(&mut self, agent: usize, cell: u32) -> bool {
        let free = self.is_free(agent as u32, self.to[agent], cell);
        if free {
            self.decide(agent, cell);
        }
        free
    }

    /// Decide where an agent goes, and those in its way. `false` if it has to stay
    /// because nothing else is possible.
    pub fn step(
        &mut self,
        agent: usize,
        distances: &mut [Distances],
        neighbours: &[[u32; 4]],
    ) -> bool {
        let from = self.to[agent];
        let mut options = [(NO, 0, NO); 5];
        let mut count = 0;
        for cell in neighbours[from as usize].into_iter().chain([from]) {
            if cell != NO {
                let there = self.now[cell as usize];
                let busy = u32::from(there != NO && there != agent as u32);
                let distance = distances[agent].get(neighbours, cell);
                options[count] = (distance * 2 + busy, self.rng.next(), cell);
                count += 1;
            }
        }
        options[..count].sort_unstable();
        for &(_, _, cell) in &options[..count] {
            if !self.is_free(agent as u32, from, cell) {
                continue;
            }
            self.decide(agent, cell);
            let there = self.now[cell as usize];
            let waits = there != NO && there != agent as u32;
            if waits
                && self.to[there as usize] & DECIDED == 0
                && !self.step(there as usize, distances, neighbours)
            {
                // It stays, and has taken the cell back
                self.to[agent] = from;
                continue;
            }
            return true;
        }
        self.decide(agent, from);
        false
    }
}
