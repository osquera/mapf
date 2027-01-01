//! Solver for `tests/e2e.rs`, prebuilt as `tests/solver.wasm`. After changing it,
//! run `task build:e2e-solver`.

wit_bindgen::generate!({ path: "../../../solvers/wit", world: "mapf-solver" });

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet, VecDeque},
    time::{Duration, Instant, SystemTime},
};

use exports::mapf::solver::solver::Guest;
use mapf::solver::types::{Coordinate, Path};

/// What to do. The tests change this in the compiled file.
static MODE: [u8; 16] = *b"MODE=plan       ";

fn mode() -> String {
    // Volatile, or the compiler would remove the other modes
    let mode = unsafe { std::ptr::read_volatile(&MODE) };
    String::from_utf8_lossy(&mode[5..]).trim().to_string()
}

struct Solver;

impl Guest for Solver {
    fn solve(
        map: Vec<u8>,
        width: u32,
        _height: u32,
        starts: Vec<Coordinate>,
        goals: Vec<Coordinate>,
    ) -> Result<Vec<Path>, String> {
        let grid = Grid {
            map,
            width: width as usize,
        };
        let agents = starts
            .iter()
            .zip(&goals)
            .map(|(s, g)| (grid.index(s), grid.index(g)));
        let paths = match &*mode() {
            // Avoids collisions
            "plan" => plan(&grid, agents)?,
            // Shortest paths without looking at other agents
            "naive" => agents
                .map(|(start, goal)| plan(&grid, [(start, goal)].into_iter()).map(|mut p| p.remove(0)))
                .collect::<Result<_, _>>()?,
            // Never gets to the goal
            "wait" => agents.map(|(start, _)| vec![start]).collect(),
            "spin" => loop {
                std::hint::black_box(0);
            },
            "hog" => {
                let mut memory = Vec::new();
                loop {
                    memory.push(vec![1u8; 1 << 24]);
                    std::hint::black_box(&memory);
                }
            }
            "panic" => panic!("on purpose"),
            "sleep" => {
                std::thread::sleep(Duration::from_secs(3600));
                return Err("woke up".into());
            }
            // Tries to give a different answer every time
            "vary" => {
                let mut random = [0u8; 8];
                getrandom::fill(&mut random).map_err(|e| e.to_string())?;
                let numbers: HashSet<u32> = (0..10).collect();
                return Err(format!("{random:?} {numbers:?} {:?}", SystemTime::now()));
            }
            // Works for 0.1 seconds by each clock
            "timed" => {
                let (start, date) = (Instant::now(), SystemTime::now());
                let limit = Duration::from_millis(100);
                let mut rounds = 0;
                while start.elapsed() < limit || date.elapsed().unwrap() < limit {
                    rounds += 1;
                }
                return Err(format!("{rounds} rounds"));
            }
            other => return Err(format!("unknown mode {other}")),
        };
        Ok(paths.into_iter().map(|p| grid.path(p)).collect())
    }
}

struct Grid {
    map: Vec<u8>,
    width: usize,
}

impl Grid {
    fn index(&self, c: &Coordinate) -> usize {
        c.y as usize * self.width + c.x as usize
    }

    fn path(&self, cells: Vec<usize>) -> Path {
        let coordinate = |cell| Coordinate {
            x: (cell % self.width) as u32,
            y: (cell / self.width) as u32,
        };
        Path {
            steps: cells.into_iter().map(coordinate).collect(),
        }
    }

    fn neighbours(&self, cell: usize) -> impl Iterator<Item = usize> + '_ {
        let x = cell % self.width;
        [
            (x > 0).then(|| cell - 1),
            (x + 1 < self.width).then(|| cell + 1),
            cell.checked_sub(self.width),
            Some(cell + self.width),
        ]
        .into_iter()
        .flatten()
        .filter(|&n| self.map.get(n) == Some(&1))
    }

    fn distances(&self, from: usize) -> Vec<usize> {
        let mut distance = vec![usize::MAX; self.map.len()];
        distance[from] = 0;
        let mut queue = VecDeque::from([from]);
        while let Some(cell) = queue.pop_front() {
            for n in self.neighbours(cell) {
                if distance[n] == usize::MAX {
                    distance[n] = distance[cell] + 1;
                    queue.push_back(n);
                }
            }
        }
        distance
    }
}

/// Prioritised planning: one agent after the other, around the earlier ones.
fn plan(
    grid: &Grid,
    agents: impl Iterator<Item = (usize, usize)>,
) -> Result<Vec<Vec<usize>>, String> {
    let mut occupied = HashSet::new(); // (cell, time)
    let mut moves = HashSet::new(); // (from, to, arrival time)
    let mut last_visit = HashMap::new(); // cell -> time
    let mut parked = HashMap::new(); // cell -> from when
    let mut paths = Vec::new();

    for (start, goal) in agents {
        let distance = grid.distances(goal);
        if distance[start] == usize::MAX {
            return Err("unreachable goal".into());
        }
        let mut queue = BinaryHeap::from([(Reverse(distance[start]), 0, start)]);
        let mut came_from = HashMap::from([((start, 0), start)]);
        let end = loop {
            let (_, time, cell) = queue.pop().ok_or("no path")?;
            if came_from.len() > 1_000_000 {
                return Err("gave up".into());
            }
            if cell == goal && last_visit.get(&goal).is_none_or(|&t| time > t) {
                break time;
            }
            let next = time + 1;
            for to in grid.neighbours(cell).chain([cell]) {
                let blocked = occupied.contains(&(to, next))
                    || moves.contains(&(to, cell, next))
                    || parked.get(&to).is_some_and(|&t| next >= t);
                if !blocked && !came_from.contains_key(&(to, next)) {
                    came_from.insert((to, next), cell);
                    queue.push((Reverse(next + distance[to]), next, to));
                }
            }
        };

        let mut path = vec![goal];
        for time in (1..=end).rev() {
            let to = path[path.len() - 1];
            let from = came_from[&(to, time)];
            moves.insert((from, to, time));
            path.push(from);
        }
        path.reverse();
        for (time, &cell) in path.iter().enumerate() {
            occupied.insert((cell, time));
            let last = last_visit.entry(cell).or_insert(0);
            *last = time.max(*last);
        }
        parked.insert(goal, end);
        paths.push(path);
    }
    Ok(paths)
}

export!(Solver);
