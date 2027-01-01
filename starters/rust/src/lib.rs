// The contract. If you move this folder out of the repository, copy the file along.
wit_bindgen::generate!({ path: "../../solvers/wit", world: "mapf-solver" });

use std::collections::VecDeque;

use exports::mapf::solver::solver::Guest;
use mapf::solver::types::{Coordinate, Path};

struct MySolver;

impl Guest for MySolver {
    fn solve(
        map: Vec<u8>,
        width: u32,
        _height: u32,
        starts: Vec<Coordinate>,
        goals: Vec<Coordinate>,
    ) -> Result<Vec<Path>, String> {
        let mut paths = Vec::new();
        for (start, goal) in starts.iter().zip(&goals) {
            // TODO: avoid the other agents
            paths.push(shortest_path(&map, width, start, goal).ok_or("no path")?);
        }
        Ok(paths)
    }
}

/// Breadth-first search from the goal, then walk downhill from the start.
fn shortest_path(map: &[u8], width: u32, start: &Coordinate, goal: &Coordinate) -> Option<Path> {
    let w = width as usize;
    let index = |c: &Coordinate| c.y as usize * w + c.x as usize;
    let neighbours = |cell: usize| {
        let x = cell % w;
        [
            (x > 0).then(|| cell - 1),
            (x + 1 < w).then(|| cell + 1),
            cell.checked_sub(w),
            Some(cell + w),
        ]
        .into_iter()
        .flatten()
        .filter(|&n| map.get(n) == Some(&1))
    };

    let mut distance = vec![u32::MAX; map.len()];
    distance[index(goal)] = 0;
    let mut queue = VecDeque::from([index(goal)]);
    while let Some(cell) = queue.pop_front() {
        for n in neighbours(cell) {
            if distance[n] == u32::MAX {
                distance[n] = distance[cell] + 1;
                queue.push_back(n);
            }
        }
    }

    let mut cell = index(start);
    if distance[cell] == u32::MAX {
        return None;
    }
    let mut cells = vec![cell];
    while distance[cell] > 0 {
        cell = neighbours(cell).find(|&n| distance[n] < distance[cell])?;
        cells.push(cell);
    }
    let coordinate = |c: usize| Coordinate { x: (c % w) as u32, y: (c / w) as u32 };
    Some(Path { steps: cells.into_iter().map(coordinate).collect() })
}

export!(MySolver);
