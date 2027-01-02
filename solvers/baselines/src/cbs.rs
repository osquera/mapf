//! Conflict-based search (Sharon et al., 2012), by the solver that finds the lowest
//! possible costs for the leaderboard. Only returns solutions that are optimal.

use std::time::Duration;

use mapf_optimal::Grid;

use crate::{Path, World};

pub fn solve(world: &mut World) -> Option<Vec<Path>> {
    let grid = Grid::from_neighbours(&world.neighbours);
    // The clock counts instructions, 1 billion per second
    let limit = Duration::from_secs(29);
    mapf_optimal::solve_all(&grid, &world.starts, &world.goals, limit)
}
