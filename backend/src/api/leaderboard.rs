use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    db::{LevelEntry, SortBy, SuiteEntry},
    error::{AppError, Result},
    suites::{self, Suite},
};

use super::AppState;

#[derive(Debug, Deserialize)]
pub struct SuiteQuery {
    #[serde(default = "default_suite")]
    pub suite: String,
    #[serde(default)]
    pub sort: SortBy,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

#[derive(Debug, Deserialize)]
pub struct LevelQuery {
    pub map_name: String,
    pub scenario_id: String,
    pub num_agents: i32,
    #[serde(default)]
    pub sort: SortBy,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

fn default_suite() -> String {
    suites::ALL.to_string()
}

fn default_limit() -> i64 {
    100
}

#[derive(Debug, Serialize)]
pub struct SuiteLeaderboard {
    /// Number of levels in the suite
    pub levels: usize,
    pub entries: Vec<SuiteEntry>,
}

#[derive(Debug, Serialize)]
pub struct LevelLeaderboard {
    pub entries: Vec<LevelEntry>,
}

/// GET /api/suites
/// Suites a solver can be submitted to, with their levels
pub async fn suites() -> Json<Vec<Suite>> {
    Json(suites::list())
}

/// GET /api/leaderboard
/// Rank solvers over all levels of a suite
pub async fn suite(
    State(state): State<AppState>,
    Query(query): Query<SuiteQuery>,
) -> Result<Json<SuiteLeaderboard>> {
    let suite = suites::find(&query.suite)
        .ok_or_else(|| AppError::NotFound(format!("Unknown suite: {}", query.suite)))?;
    let entries = state
        .db
        .get_suite_leaderboard(&suite, query.sort, query.limit.clamp(1, 1000))
        .await?;

    Ok(Json(SuiteLeaderboard {
        levels: suite.level_count(),
        entries,
    }))
}

/// GET /api/leaderboard/level
/// Rank solvers on a single level
pub async fn level(
    State(state): State<AppState>,
    Query(query): Query<LevelQuery>,
) -> Result<Json<LevelLeaderboard>> {
    let entries = state
        .db
        .get_level_leaderboard(
            &query.map_name,
            &query.scenario_id,
            query.num_agents,
            query.sort,
            query.limit.clamp(1, 1000),
        )
        .await?;
    Ok(Json(LevelLeaderboard { entries }))
}
