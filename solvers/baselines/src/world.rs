use std::{collections::VecDeque, time::Instant};

/// No cell, agent or time
pub const NO: u32 = u32::MAX;

/// An agent's cell at every time step. It stays at the last one.
pub type Path = Vec<u32>;

pub fn cost(path: &Path) -> u32 {
    path.len() as u32 - 1
}

/// The problem to solve. Cells are numbered without the walls.
pub struct World {
    /// Cells next to each cell, or `NO`
    pub neighbours: Vec<[u32; 4]>,
    /// Where each cell is on the map, row by row
    pub tiles: Vec<u32>,
    /// Of the map
    pub width: u32,
    pub starts: Vec<u32>,
    pub goals: Vec<u32>,
    /// One per agent
    pub distances: Vec<Distances>,
    started: Instant,
}

impl World {
    /// Starts and goals are indices into the map. A tile of 1 is free.
    pub fn new(map: &[u8], width: usize, starts: &[u32], goals: &[u32]) -> Self {
        let started = Instant::now();
        let mut id = vec![NO; map.len()];
        let mut tiles = Vec::new();
        for tile in (0..map.len()).filter(|&tile| map[tile] == 1) {
            id[tile] = tiles.len() as u32;
            tiles.push(tile as u32);
        }
        let neighbours = tiles.iter().map(|&tile| {
            let (tile, x) = (tile as usize, tile as usize % width);
            let at = |on_map: bool, tile: usize| match id.get(tile) {
                Some(&id) if on_map => id,
                _ => NO,
            };
            [
                at(x > 0, tile.wrapping_sub(1)),
                at(x + 1 < width, tile + 1),
                at(tile >= width, tile.wrapping_sub(width)),
                at(true, tile + width),
            ]
        });
        let cells = |tiles: &[u32]| -> Vec<u32> { tiles.iter().map(|&t| id[t as usize]).collect() };
        let goals = cells(goals);
        Self {
            neighbours: neighbours.collect(),
            starts: cells(starts),
            distances: goals
                .iter()
                .map(|&goal| Distances::new(goal, tiles.len()))
                .collect(),
            goals,
            tiles,
            width: width as u32,
            started,
        }
    }

    pub fn agents(&self) -> usize {
        self.starts.len()
    }

    /// Length of an agent's shortest path, `NO` if there is none
    pub fn shortest(&mut self, agent: usize) -> u32 {
        self.distances[agent].get(&self.neighbours, self.starts[agent])
    }

    /// How much work has been done. On the server, the clock counts instructions.
    pub fn instructions(&self) -> f64 {
        self.started.elapsed().as_nanos() as f64
    }

    /// Time to give up, just before the server's limit of 30 billion
    pub fn out_of_time(&self) -> bool {
        self.instructions() > 29e9
    }
}

/// Steps from every cell to a goal, searched only as far as needed
pub struct Distances {
    steps: Vec<u16>,
    queue: VecDeque<u32>,
}

impl Distances {
    fn new(goal: u32, cells: usize) -> Self {
        let mut steps = vec![u16::MAX; cells];
        steps[goal as usize] = 0;
        Self {
            steps,
            queue: VecDeque::from([goal]),
        }
    }

    pub fn get(&mut self, neighbours: &[[u32; 4]], cell: u32) -> u32 {
        while self.steps[cell as usize] == u16::MAX {
            let Some(from) = self.queue.pop_front() else {
                return NO;
            };
            let next = self.steps[from as usize] + 1;
            for &n in &neighbours[from as usize] {
                if n != NO && self.steps[n as usize] == u16::MAX {
                    self.steps[n as usize] = next;
                    self.queue.push_back(n);
                }
            }
        }
        u32::from(self.steps[cell as usize])
    }
}

/// Small random number generator. The same numbers in every run.
pub struct Rng(u32);

impl Rng {
    pub fn new() -> Self {
        Self(7)
    }

    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }
}
