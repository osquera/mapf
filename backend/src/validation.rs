//! Path validation for MAPF solutions - Rust port of validation.ts
//! Ensures solvers follow the rules: cardinal moves only, no collisions

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coordinate {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Path {
    pub steps: Vec<Coordinate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Solution {
    pub paths: Vec<Path>,
}

impl Solution {
    pub fn step_count(&self) -> usize {
        self.paths.iter().map(|p| p.steps.len()).sum()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridMap {
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<u8>, // 0 = blocked, 1 = passable
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationErrorType {
    DiagonalMove,
    OutOfBounds,
    BlockedCell,
    InvalidStart,
    InvalidGoal,
    VertexCollision,
    EdgeCollision,
    EmptyPath,
    PathCountMismatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationError {
    #[serde(rename = "type")]
    pub error_type: ValidationErrorType,
    pub agent_index: usize,
    pub timestep: Option<usize>,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationResult {
    pub valid: bool,
    /// The first problem found, if any. One is enough to reject a solution.
    pub errors: Vec<ValidationError>,
}

/// Check if a move is cardinal (N/S/E/W only, no diagonals).
pub fn is_cardinal_move(from: &Coordinate, to: &Coordinate) -> bool {
    let dx = (to.x - from.x).abs();
    let dy = (to.y - from.y).abs();
    // Valid: (1,0), (0,1), or (0,0) for wait
    (dx == 1 && dy == 0) || (dx == 0 && dy == 1) || (dx == 0 && dy == 0)
}

/// Validate that a single path uses only cardinal moves.
pub fn validate_path_cardinal(path: &Path, agent_index: usize) -> Result<(), ValidationError> {
    if path.steps.is_empty() {
        return Err(ValidationError {
            error_type: ValidationErrorType::EmptyPath,
            agent_index,
            timestep: None,
            details: format!("Agent {} has empty path", agent_index),
        });
    }

    for t in 0..path.steps.len() - 1 {
        let from = &path.steps[t];
        let to = &path.steps[t + 1];

        if !is_cardinal_move(from, to) {
            return Err(ValidationError {
                error_type: ValidationErrorType::DiagonalMove,
                agent_index,
                timestep: Some(t),
                details: format!(
                    "Agent {} made diagonal move from ({},{}) to ({},{}) at timestep {}",
                    agent_index, from.x, from.y, to.x, to.y, t
                ),
            });
        }
    }

    Ok(())
}

/// Validate that a path stays within map bounds and on passable cells.
pub fn validate_path_on_map(
    path: &Path,
    agent_index: usize,
    map: &GridMap,
) -> Result<(), ValidationError> {
    for (t, pos) in path.steps.iter().enumerate() {
        // Bounds check
        if pos.x < 0 || pos.x >= map.width as i32 || pos.y < 0 || pos.y >= map.height as i32 {
            return Err(ValidationError {
                error_type: ValidationErrorType::OutOfBounds,
                agent_index,
                timestep: Some(t),
                details: format!(
                    "Agent {} at ({},{}) is out of bounds at timestep {}",
                    agent_index, pos.x, pos.y, t
                ),
            });
        }

        // Passable check
        let idx = (pos.y as u32 * map.width + pos.x as u32) as usize;
        if idx < map.tiles.len() && map.tiles[idx] == 0 {
            return Err(ValidationError {
                error_type: ValidationErrorType::BlockedCell,
                agent_index,
                timestep: Some(t),
                details: format!(
                    "Agent {} at ({},{}) is on blocked cell at timestep {}",
                    agent_index, pos.x, pos.y, t
                ),
            });
        }
    }

    Ok(())
}

/// Validate that paths don't have vertex collisions (two agents at same cell at same time).
pub fn validate_no_vertex_collisions(paths: &[Path]) -> Result<(), ValidationError> {
    // Find max timestep
    let max_t = paths.iter().map(|p| p.steps.len()).max().unwrap_or(0);

    for t in 0..max_t {
        // Map of position -> agent index at this timestep
        let mut occupied = std::collections::HashMap::new();

        for (agent, path) in paths.iter().enumerate() {
            // If path ended, agent stays at last position
            let pos = if t < path.steps.len() {
                &path.steps[t]
            } else if !path.steps.is_empty() {
                &path.steps[path.steps.len() - 1]
            } else {
                continue;
            };

            let key = (pos.x, pos.y);

            if let Some(&other_agent) = occupied.get(&key) {
                return Err(ValidationError {
                    error_type: ValidationErrorType::VertexCollision,
                    agent_index: agent,
                    timestep: Some(t),
                    details: format!(
                        "Agents {} and {} collide at ({},{}) at timestep {}",
                        other_agent, agent, pos.x, pos.y, t
                    ),
                });
            }
            occupied.insert(key, agent);
        }
    }

    Ok(())
}

/// Validate that paths don't have edge collisions (two agents swapping positions).
pub fn validate_no_edge_collisions(paths: &[Path]) -> Result<(), ValidationError> {
    let max_t = paths.iter().map(|p| p.steps.len()).max().unwrap_or(0);
    // Moves made in the current timestep: (from, to) -> agent
    let mut moves = std::collections::HashMap::new();

    for t in 0..max_t.saturating_sub(1) {
        moves.clear();

        for (agent, path) in paths.iter().enumerate() {
            // Agents that have finished stay put, so they can't swap
            let Some([from, to]) = path.steps.get(t..t + 2) else {
                continue;
            };
            if from == to {
                continue;
            }

            let (from, to) = ((from.x, from.y), (to.x, to.y));
            if let Some(&other) = moves.get(&(to, from)) {
                return Err(ValidationError {
                    error_type: ValidationErrorType::EdgeCollision,
                    agent_index: other,
                    timestep: Some(t),
                    details: format!(
                        "Agents {} and {} swap positions between timesteps {} and {}",
                        other,
                        agent,
                        t,
                        t + 1
                    ),
                });
            }
            moves.entry((from, to)).or_insert(agent);
        }
    }

    Ok(())
}

/// Validate that paths start and end at the correct positions.
pub fn validate_starts_and_goals(
    paths: &[Path],
    starts: &[Coordinate],
    goals: &[Coordinate],
) -> Result<(), ValidationError> {
    for (i, ((path, expected_start), expected_goal)) in
        paths.iter().zip(starts).zip(goals).enumerate()
    {
        if path.steps.is_empty() {
            continue;
        }

        let path_start = &path.steps[0];
        let path_end = &path.steps[path.steps.len() - 1];

        if path_start.x != expected_start.x || path_start.y != expected_start.y {
            return Err(ValidationError {
                error_type: ValidationErrorType::InvalidStart,
                agent_index: i,
                timestep: Some(0),
                details: format!(
                    "Agent {} path starts at ({},{}) but should start at ({},{})",
                    i, path_start.x, path_start.y, expected_start.x, expected_start.y
                ),
            });
        }

        if path_end.x != expected_goal.x || path_end.y != expected_goal.y {
            return Err(ValidationError {
                error_type: ValidationErrorType::InvalidGoal,
                agent_index: i,
                timestep: Some(path.steps.len() - 1),
                details: format!(
                    "Agent {} path ends at ({},{}) but should end at ({},{})",
                    i, path_end.x, path_end.y, expected_goal.x, expected_goal.y
                ),
            });
        }
    }

    Ok(())
}

/// Validate that there is exactly one path per agent.
pub fn validate_path_count(
    paths: &[Path],
    starts: &[Coordinate],
    goals: &[Coordinate],
) -> Result<(), ValidationError> {
    if paths.len() == starts.len() && paths.len() == goals.len() {
        return Ok(());
    }

    Err(ValidationError {
        error_type: ValidationErrorType::PathCountMismatch,
        // First index that lacks a path, start or goal
        agent_index: paths.len().min(starts.len()).min(goals.len()),
        timestep: None,
        details: format!(
            "Solution has {} paths for {} starts and {} goals",
            paths.len(),
            starts.len(),
            goals.len()
        ),
    })
}

/// Fully validate a MAPF solution. Stops at the first problem.
///
/// Checks:
/// 0. There is exactly one path per agent
/// 1. All moves are cardinal (N/S/E/W) or wait
/// 2. All positions are within bounds and on passable cells
/// 3. Paths start and end at correct positions
/// 4. No vertex collisions (two agents at same cell)
/// 5. No edge collisions (two agents swapping)
pub fn validate_solution(
    solution: &Solution,
    map: &GridMap,
    starts: &[Coordinate],
    goals: &[Coordinate],
) -> ValidationResult {
    let paths = &solution.paths;
    let check = || {
        validate_path_count(paths, starts, goals)?;
        for (i, path) in paths.iter().enumerate() {
            validate_path_cardinal(path, i)?;
            validate_path_on_map(path, i, map)?;
        }
        validate_starts_and_goals(paths, starts, goals)?;
        validate_no_vertex_collisions(paths)?;
        validate_no_edge_collisions(paths)
    };

    let error = check().err();
    ValidationResult {
        valid: error.is_none(),
        errors: error.into_iter().collect(),
    }
}

/// Timestep at which an agent reaches its final cell for good. Waiting along the
/// way counts; staying at the goal afterwards doesn't.
fn arrival_time(path: &Path) -> i64 {
    let goal = path.steps.last();
    path.steps
        .iter()
        .rposition(|step| Some(step) != goal)
        .map_or(0, |t| t as i64 + 1)
}

/// A line for each agent with its moves until it arrives: up, down, left, right or
/// wait. Read by `decodeMoves` in moves.ts.
pub fn moves(paths: &[Path]) -> String {
    let moves = |path: &Path| -> String {
        path.steps
            .windows(2)
            .take(arrival_time(path) as usize)
            .map(
                |step| match (step[1].x - step[0].x, step[1].y - step[0].y) {
                    (0, -1) => 'U',
                    (0, 1) => 'D',
                    (-1, 0) => 'L',
                    (1, 0) => 'R',
                    _ => 'W',
                },
            )
            .collect()
    };
    paths.iter().map(moves).collect::<Vec<_>>().join("\n")
}

/// Sum of all agents' arrival times. Must match `sumOfCosts` in cost.ts.
pub fn sum_of_costs(paths: &[Path]) -> i64 {
    paths.iter().map(arrival_time).sum()
}

/// Arrival time of the last agent. Must match `makespan` in cost.ts.
pub fn makespan(paths: &[Path]) -> i64 {
    paths.iter().map(arrival_time).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Same cases as frontend/src/lib/cost.test.ts
    #[test]
    fn scores_paths() {
        let cases: &[(&str, &[&[(i32, i32)]], i64, i64)] = &[
            ("no agents", &[], 0, 0),
            ("already at goal", &[&[(0, 0)]], 0, 0),
            (
                "staying at goal is free",
                &[&[(0, 0), (1, 0), (1, 0), (1, 0)]],
                1,
                1,
            ),
            (
                "waiting on the way counts",
                &[&[(0, 0), (0, 0), (1, 0)]],
                2,
                2,
            ),
            (
                "leaving the goal and returning counts",
                &[&[(0, 0), (1, 0), (0, 0)]],
                2,
                2,
            ),
            (
                "sums agents",
                &[&[(0, 0), (1, 0)], &[(0, 2), (1, 2), (2, 2)]],
                3,
                2,
            ),
        ];
        for (name, paths, cost, span) in cases {
            let paths: Vec<Path> = paths
                .iter()
                .map(|steps| Path {
                    steps: steps.iter().map(|&(x, y)| coord(x, y)).collect(),
                })
                .collect();
            assert_eq!(sum_of_costs(&paths), *cost, "{name}");
            assert_eq!(makespan(&paths), *span, "{name}");
        }
    }

    #[test]
    fn test_cardinal_moves() {
        assert!(is_cardinal_move(
            &Coordinate { x: 0, y: 0 },
            &Coordinate { x: 1, y: 0 }
        ));
        assert!(is_cardinal_move(
            &Coordinate { x: 0, y: 0 },
            &Coordinate { x: 0, y: 1 }
        ));
        assert!(is_cardinal_move(
            &Coordinate { x: 0, y: 0 },
            &Coordinate { x: 0, y: 0 }
        ));
        assert!(!is_cardinal_move(
            &Coordinate { x: 0, y: 0 },
            &Coordinate { x: 1, y: 1 }
        ));
    }

    #[test]
    fn test_empty_path() {
        let path = Path { steps: vec![] };
        let error = validate_path_cardinal(&path, 0).unwrap_err();
        assert!(matches!(error.error_type, ValidationErrorType::EmptyPath));
    }

    #[test]
    fn test_diagonal_move() {
        let path = Path {
            steps: vec![
                Coordinate { x: 0, y: 0 },
                Coordinate { x: 1, y: 1 }, // Diagonal!
            ],
        };
        let error = validate_path_cardinal(&path, 0).unwrap_err();
        assert!(matches!(
            error.error_type,
            ValidationErrorType::DiagonalMove
        ));
    }

    fn coord(x: i32, y: i32) -> Coordinate {
        Coordinate { x, y }
    }

    /// Validate on an open 4x4 map.
    fn validate(
        paths: &[&[(i32, i32)]],
        starts: &[Coordinate],
        goals: &[Coordinate],
    ) -> ValidationResult {
        let map = GridMap {
            width: 4,
            height: 4,
            tiles: vec![1; 16],
        };
        let paths = paths
            .iter()
            .map(|steps| Path {
                steps: steps.iter().map(|&(x, y)| coord(x, y)).collect(),
            })
            .collect();
        validate_solution(&Solution { paths }, &map, starts, goals)
    }

    fn assert_count_mismatch(result: ValidationResult, agent_index: usize) {
        assert!(!result.valid);
        assert_eq!(result.errors.len(), 1);
        assert!(matches!(
            result.errors[0].error_type,
            ValidationErrorType::PathCountMismatch
        ));
        assert_eq!(result.errors[0].agent_index, agent_index);
    }

    #[test]
    fn test_valid_solution() {
        let result = validate(
            &[&[(0, 0), (1, 0)], &[(0, 2), (0, 2), (1, 2)]],
            &[coord(0, 0), coord(0, 2)],
            &[coord(1, 0), coord(1, 2)],
        );
        assert!(result.valid, "{:?}", result.errors);
    }

    /// Rules promised in solvers/wit/mapf-solver.wit
    #[test]
    fn test_contract_rules() {
        let (a, b, c) = (coord(0, 0), coord(1, 0), coord(2, 0));

        // An agent that starts at its goal has one step
        assert!(validate(&[&[(0, 0)]], &[a.clone()], &[a.clone()]).valid);

        // Agents may follow each other
        let follow = [&[(0, 0), (1, 0)][..], &[(1, 0), (2, 0)]];
        assert!(validate(&follow, &[a.clone(), b.clone()], &[b.clone(), c.clone()]).valid);

        // A finished agent is still in the way
        let through = [&[(1, 0)][..], &[(0, 0), (1, 0), (2, 0)]];
        let result = validate(&through, &[b.clone(), a], &[b, c]);
        assert!(matches!(
            result.errors[0].error_type,
            ValidationErrorType::VertexCollision
        ));
    }

    #[test]
    fn test_edge_collision() {
        // Agents 0 and 2 swap; agent 1 follows agent 0, which is allowed
        let paths: Vec<Path> = [[(1, 0), (2, 0)], [(0, 0), (1, 0)], [(2, 0), (1, 0)]]
            .iter()
            .map(|steps| Path {
                steps: steps.iter().map(|&(x, y)| coord(x, y)).collect(),
            })
            .collect();
        let error = validate_no_edge_collisions(&paths).unwrap_err();
        assert_eq!(error.agent_index, 0);
        assert!(error.details.starts_with("Agents 0 and 2 swap"));
        assert!(validate_no_edge_collisions(&paths[..2]).is_ok());
    }

    #[test]
    fn test_stops_at_first_error() {
        // Two diagonal moves, and then the wrong goal
        let result = validate(&[&[(0, 0), (1, 1), (2, 2)]], &[coord(0, 0)], &[coord(3, 3)]);
        assert!(!result.valid);
        assert_eq!(result.errors.len(), 1);
        assert_eq!(result.errors[0].timestep, Some(0));
    }

    #[test]
    fn test_no_paths() {
        assert_count_mismatch(validate(&[], &[coord(0, 0)], &[coord(1, 0)]), 0);
    }

    #[test]
    fn test_missing_path() {
        let result = validate(
            &[&[(0, 0), (1, 0)]],
            &[coord(0, 0), coord(0, 2)],
            &[coord(1, 0), coord(1, 2)],
        );
        assert_count_mismatch(result, 1);
    }

    #[test]
    fn test_extra_path() {
        let result = validate(&[&[(0, 0)], &[(3, 3)]], &[coord(0, 0)], &[coord(0, 0)]);
        assert_count_mismatch(result, 1);
    }

    #[test]
    fn test_fewer_goals_than_starts() {
        let result = validate(
            &[&[(0, 0)], &[(3, 3)]],
            &[coord(0, 0), coord(3, 3)],
            &[coord(0, 0)],
        );
        assert_count_mismatch(result, 1);
    }

    #[test]
    fn test_empty_path_among_several() {
        let result = validate(
            &[&[(0, 0)], &[]],
            &[coord(0, 0), coord(3, 3)],
            &[coord(0, 0), coord(3, 3)],
        );
        assert!(!result.valid);
        assert_eq!(result.errors.len(), 1);
        assert!(matches!(
            result.errors[0].error_type,
            ValidationErrorType::EmptyPath
        ));
    }
}
