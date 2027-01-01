//! Scores a solved level from 0 to 100. Scores never depend on other solvers, so
//! they only change if these rules do.

use std::collections::VecDeque;

use crate::{
    benchmark::Problem,
    bounds::Bound,
    validation::{Coordinate, GridMap},
};

const COST_POINTS: f64 = 50.0;
const OPTIMAL_POINTS: f64 = 20.0;
const SPEED_POINTS: f64 = 30.0;

/// Speed is on a logarithmic scale, which starts to fall off around the first of
/// these and reaches zero at the second. Fixed here rather than taken from the
/// server's settings, because changing them changes everyone's score.
const FAST_INSTRUCTIONS: f64 = 1e6;
const SLOW_INSTRUCTIONS: f64 = 1e10;

#[derive(Debug, Clone, Copy, Default, PartialEq, sqlx::FromRow, serde::Serialize)]
pub struct LevelScore {
    /// Everything combined, 0-100
    pub score: f64,
    /// Lowest possible cost / achieved cost, 0-100
    pub cost_score: f64,
    /// 0-100
    pub speed_score: f64,
    /// `None` if the best possible cost isn't known
    pub optimal: Option<bool>,
}

impl LevelScore {
    /// Score a valid solution
    pub fn new(cost: i64, instructions: u64, best: Bound) -> Self {
        // A cost of 0 is possible, if every agent starts at its goal
        let quality = (best.cost.max(1) as f64 / cost.max(1) as f64).min(1.0);
        let fall_off = |n: f64| (1.0 + n / FAST_INSTRUCTIONS).ln();
        let speed = (1.0 - fall_off(instructions as f64) / fall_off(SLOW_INSTRUCTIONS)).max(0.0);

        let points = COST_POINTS * quality + SPEED_POINTS * speed;
        let is_best = cost <= best.cost;
        let optimal = (is_best || best.reachable).then_some(is_best);
        let score = match optimal {
            Some(true) => points + OPTIMAL_POINTS,
            Some(false) => points,
            // Don't punish solvers for our missing answer: leave out the bonus
            None => points * 100.0 / (COST_POINTS + SPEED_POINTS),
        };
        Self {
            score,
            cost_score: 100.0 * quality,
            speed_score: 100.0 * speed,
            optimal,
        }
    }
}

/// Steps from `start` to every cell, `None` where it can't be reached.
pub fn distances(map: &GridMap, start: usize) -> Vec<Option<u32>> {
    let w = map.width as usize;
    let mut distance = vec![None; map.tiles.len()];
    distance[start] = Some(0);
    let mut queue = VecDeque::from([start]);
    while let Some(cell) = queue.pop_front() {
        let next = distance[cell].map(|d| d + 1);
        let x = cell % w;
        let neighbours = [
            (x > 0).then(|| cell - 1),
            (x + 1 < w).then(|| cell + 1),
            cell.checked_sub(w),
            Some(cell + w).filter(|&c| c < map.tiles.len()),
        ];
        for n in neighbours.into_iter().flatten() {
            if map.tiles[n] == 1 && distance[n].is_none() {
                distance[n] = next;
                queue.push_back(n);
            }
        }
    }
    distance
}

/// Sum of the agents' shortest path lengths, ignoring each other. No solution
/// can cost less. `None` if a goal can't be reached.
pub fn lower_bound(problem: &Problem) -> Option<i64> {
    let map = &problem.map;
    let index = |c: &Coordinate| c.y as usize * map.width as usize + c.x as usize;
    problem
        .starts
        .iter()
        .zip(&problem.goals)
        .map(|(s, g)| distances(map, index(s))[index(g)].map(i64::from))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_least(cost: i64) -> Bound {
        Bound {
            cost,
            reachable: false,
        }
    }

    fn total(cost: i64, instructions: u64) -> f64 {
        LevelScore::new(cost, instructions, at_least(100)).score
    }

    #[test]
    fn only_optimal_and_instant_is_perfect() {
        assert_eq!(total(100, 0), 100.0);
        assert!(total(100, 1000) < 100.0);
        assert!(total(101, 0) < 100.0);
        // Agents that start at their goals
        assert_eq!(LevelScore::new(0, 0, at_least(0)).score, 100.0);
    }

    #[test]
    fn better_solutions_score_higher() {
        assert!(total(100, 1_000_000) > total(101, 1_000_000));
        assert!(total(101, 1_000_000) > total(150, 1_000_000));
        assert!(total(150, 1_000_000) > total(150, 2_000_000));
        // Solvers may use more instructions than this, but get no points for speed
        assert_eq!(total(100, 10_000_000_000).round(), 70.0);
        assert_eq!(total(100, 30_000_000_000), 70.0);
        assert!(total(100, u64::MAX) >= 70.0);
    }

    #[test]
    fn missing_the_known_optimum_costs_the_bonus() {
        let score = |cost, reachable| {
            LevelScore::new(
                cost,
                0,
                Bound {
                    cost: 100,
                    reachable,
                },
            )
        };
        let (missed, unknown) = (score(125, true), score(125, false));
        assert_eq!((missed.optimal, missed.score.round()), (Some(false), 70.0));
        assert_eq!((unknown.optimal, unknown.score), (None, 87.5));
        for reachable in [true, false] {
            assert_eq!(score(100, reachable).optimal, Some(true));
            assert_eq!(score(100, reachable).score, 100.0);
        }
    }

    #[test]
    fn speed_is_logarithmic() {
        let speed = |n| LevelScore::new(100, n, at_least(100)).speed_score.round();
        assert_eq!(
            [1_000_000, 10_000_000, 100_000_000, 1_000_000_000].map(speed),
            [92.0, 74.0, 50.0, 25.0]
        );
    }

    #[test]
    fn lower_bound_adds_up_shortest_paths() {
        // A wall in the middle column, open at the bottom
        let map = GridMap {
            width: 3,
            height: 2,
            tiles: vec![1, 0, 1, 1, 1, 1],
        };
        let at = |x, y| Coordinate { x, y };
        let problem = |goal| Problem {
            map: map.clone(),
            starts: vec![at(0, 0), at(0, 1)],
            goals: vec![goal, at(0, 1)],
        };
        assert_eq!(lower_bound(&problem(at(2, 0))), Some(4));
        assert_eq!(
            lower_bound(&problem(at(1, 0))),
            None,
            "goal inside the wall"
        );
    }
}
