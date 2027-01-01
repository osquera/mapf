//! Compares the solver with one that is too simple to be wrong, on random problems.

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    time::Duration,
};

use mapf_optimal::{solve, Cell, Grid, Path};

/// Search over the positions of all agents at once. A bit is set for every agent that
/// has stopped at its goal for good. `None` if that takes too long.
fn brute_force(grid: &Grid, starts: &[Cell], goals: &[Cell]) -> Option<u32> {
    let n = starts.len();
    let to_goal: Vec<Vec<u16>> = goals
        .iter()
        .map(|&goal| grid.distances(goal, &[]))
        .collect();
    let left = |(cells, stopped): &(Vec<Cell>, u32)| -> u32 {
        let moving = (0..n).filter(|i| stopped >> i & 1 == 0);
        moving
            .map(|i| u32::from(to_goal[i][cells[i] as usize]))
            .sum()
    };
    let start = (starts.to_vec(), 0u32);
    let mut best = HashMap::from([(start.clone(), 0)]);
    let mut open = BinaryHeap::from([(Reverse(left(&start)), Reverse(0), start)]);
    while let Some((_, Reverse(cost), state)) = open.pop() {
        if best[&state] < cost {
            continue;
        }
        let (cells, stopped) = &state;
        if *stopped == (1 << n) - 1 {
            return Some(cost);
        }
        if best.len() > 30_000 {
            return None;
        }
        let mut next: Vec<(u32, Vec<Cell>, u32)> = (0..n)
            .filter(|i| stopped >> i & 1 == 0 && cells[*i] == goals[*i])
            .map(|i| (cost, cells.clone(), stopped | 1 << i))
            .collect();

        let mut partial: Vec<Vec<Cell>> = vec![Vec::new()];
        for i in 0..n {
            let from = cells[i];
            let moves: Vec<Cell> = if stopped >> i & 1 == 1 {
                vec![from]
            } else {
                grid.moves(from).collect()
            };
            partial = partial
                .iter()
                .flat_map(|p| moves.iter().map(move |&to| (p, to)))
                .filter(|(p, to)| (0..i).all(|j| p[j] != *to && !(p[j] == from && cells[j] == *to)))
                .map(|(p, to)| [p.as_slice(), &[to]].concat())
                .collect();
        }
        let moving = n as u32 - stopped.count_ones();
        next.extend(
            partial
                .into_iter()
                .map(|cells| (cost + moving, cells, *stopped)),
        );

        for (cost, cells, stopped) in next {
            let state = (cells, stopped);
            if best.get(&state).is_none_or(|&known| cost < known) {
                best.insert(state.clone(), cost);
                open.push((Reverse(cost + left(&state)), Reverse(cost), state));
            }
        }
    }
    None
}

/// Xorshift, so that every run has the same problems
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}

/// Scattered walls
fn random_map(random: &mut Random) -> (usize, Vec<bool>) {
    let (width, height) = (2 + random.below(4), 2 + random.below(4));
    let walls = random.below(45);
    (
        width,
        (0..width * height)
            .map(|_| random.below(100) >= walls)
            .collect(),
    )
}

/// Corridors with few places to pass
fn random_maze(random: &mut Random) -> (usize, Vec<bool>) {
    let (width, height) = (7, 7);
    let mut free = vec![false; width * height];
    let mut stack = vec![0];
    free[0] = true;
    while let Some(&cell) = stack.last() {
        let (x, y) = (cell % width, cell / width);
        let around = [
            (x > 1).then(|| (cell - 2, cell - 1)),
            (x + 2 < width).then(|| (cell + 2, cell + 1)),
            (y > 1).then(|| (cell - 2 * width, cell - width)),
            (y + 2 < height).then(|| (cell + 2 * width, cell + width)),
        ];
        let new: Vec<_> = around
            .into_iter()
            .flatten()
            .filter(|next| !free[next.0])
            .collect();
        if new.is_empty() {
            stack.pop();
            continue;
        }
        let (next, between) = new[random.below(new.len())];
        free[next] = true;
        free[between] = true;
        stack.push(next);
    }
    for _ in 0..random.below(8) {
        free[random.below(width * height)] = true;
    }
    (width, free)
}

fn check(grid: &Grid, starts: &[Cell], goals: &[Cell], paths: &[Path], cost: u32) {
    let at = |i: usize, t: usize| paths[i][t.min(paths[i].len() - 1)];
    let arrival = |i: usize| {
        paths[i]
            .iter()
            .rposition(|&cell| cell != goals[i])
            .map_or(0, |t| t + 1)
    };
    assert_eq!((0..paths.len()).map(arrival).sum::<usize>(), cost as usize);
    for i in 0..paths.len() {
        assert_eq!((at(i, 0), at(i, usize::MAX)), (starts[i], goals[i]));
        assert!(paths[i]
            .windows(2)
            .all(|w| grid.moves(w[0]).any(|to| to == w[1])));
        for j in 0..i {
            for t in 0..paths[i].len().max(paths[j].len()) {
                assert_ne!(at(i, t), at(j, t));
                assert!(
                    (at(i, t), at(i, t + 1)) != (at(j, t + 1), at(j, t))
                        || at(i, t) == at(i, t + 1)
                );
            }
        }
    }
}

fn compare(problems: usize, agents: usize, seed: u64, map: fn(&mut Random) -> (usize, Vec<bool>)) {
    let mut random = Random(seed);
    let (mut compared, mut harder) = (0, 0);
    while compared < problems {
        let (width, free) = map(&mut random);
        let grid = Grid::new(width, &free);
        let cells: Vec<Cell> = (0..free.len())
            .filter(|&c| free[c])
            .map(|c| c as Cell)
            .collect();
        let n = 2 + random.below(agents - 1);
        if cells.len() <= n {
            continue;
        }
        let mut pick = || {
            let mut left = cells.clone();
            (0..n)
                .map(|_| left.swap_remove(random.below(left.len())))
                .collect::<Vec<_>>()
        };
        let (starts, goals) = (pick(), pick());
        let distances = |i: usize| grid.distances(goals[i], &[])[starts[i] as usize];
        if (0..n).any(|i| distances(i) == u16::MAX) {
            assert!(solve(&grid, &starts, &goals, Duration::ZERO).is_none());
            continue;
        }
        let Some(cost) = brute_force(&grid, &starts, &goals) else {
            continue; // no solution, or too hard
        };
        let problem = format!("width {width}, {free:?}, {starts:?} to {goals:?}");
        let bound = solve(&grid, &starts, &goals, Duration::from_millis(200)).unwrap();
        match &bound.paths {
            Some(paths) => {
                assert_eq!(bound.cost, cost, "{problem}");
                check(&grid, &starts, &goals, paths, cost);
                compared += 1;
                harder += usize::from(cost > (0..n).map(|i| u32::from(distances(i))).sum());
            }
            None => assert!(bound.cost <= cost, "{problem}"),
        }
    }
    assert!(
        harder > problems / 5,
        "only {harder} of {problems} problems had real conflicts"
    );
}

/// Problems per test, more with e.g. `PROBLEMS=5000`
fn problems() -> usize {
    std::env::var("PROBLEMS").map_or(150, |n| n.parse().unwrap())
}

fn seed() -> u64 {
    std::env::var("SEED").map_or(1, |n| n.parse().unwrap())
}

#[test]
fn matches_brute_force_on_random_maps() {
    compare(problems(), 4, seed(), random_map);
}

#[test]
fn matches_brute_force_in_mazes() {
    compare(problems(), 3, seed(), random_maze);
}
