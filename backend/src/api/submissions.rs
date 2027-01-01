use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    db::LevelResult,
    error::{AppError, Result},
    suites,
};

use super::AppState;

#[derive(Debug, Serialize)]
pub struct SubmissionStatus {
    pub solver_name: String,
    pub suite: String,
    /// Version of the levels
    pub version: i32,
    /// Whether all levels and checks are done
    pub completed: bool,
    /// Whether it is kept off the leaderboard until an admin has looked at it
    pub under_review: bool,
    pub levels: usize,
    pub levels_done: usize,
    pub levels_solved: usize,
    pub results: Vec<LevelResult>,
}

/// GET /api/submissions/:id
/// Progress and per-level results of a submission
pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<SubmissionStatus>> {
    let submission = state
        .db
        .get_submission(id)
        .await?
        .ok_or_else(|| AppError::NotFound("Unknown submission".to_string()))?;
    let results = state.db.get_submission_results(id).await?;

    Ok(Json(SubmissionStatus {
        completed: submission.completed_at.is_some(),
        under_review: submission.review.as_deref() == Some("flagged"),
        levels: suites::find(submission.version, &submission.suite).map_or(0, |s| s.level_count()),
        levels_done: results.len(),
        levels_solved: results.iter().filter(|r| r.valid).count(),
        solver_name: submission.solver_name,
        suite: submission.suite,
        version: submission.version,
        results,
    }))
}

#[derive(Debug, Deserialize)]
pub struct SolutionQuery {
    pub scenario_id: String,
    pub num_agents: i32,
}

#[derive(Debug, Serialize)]
pub struct Solution {
    pub solver_name: String,
    pub username: String,
    pub cost: i64,
    pub makespan: i64,
    pub instruction_count: i64,
    pub score: f64,
    /// For each agent a letter per timestep: up, down, left, right or wait
    pub moves: Vec<String>,
}

/// GET /api/submissions/:id/solution
/// How a submission solved a level. Only the best solution of each level is stored
pub async fn solution(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(level): Query<SolutionQuery>,
) -> Result<Json<Solution>> {
    let stored = state
        .db
        .get_solution(id, &level.scenario_id, level.num_agents)
        .await?
        .ok_or_else(|| AppError::NotFound("This solution is not stored".to_string()))?;
    Ok(Json(Solution {
        solver_name: stored.solver_name,
        username: stored.username,
        cost: stored.cost,
        makespan: stored.makespan,
        instruction_count: stored.instruction_count,
        score: stored.score,
        moves: stored.moves.split('\n').map(String::from).collect(),
    }))
}
