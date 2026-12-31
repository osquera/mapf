use std::collections::HashSet;

use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    db::{LevelEntry, SortBy, SuiteEntry, Versions},
    error::{AppError, Result},
    methods::{Method, METHODS},
    suites::{self, Suite},
};

use super::AppState;

#[derive(Debug, Deserialize)]
pub struct SuitesQuery {
    /// Default: the version open for submissions
    pub version: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct SuiteQuery {
    /// Version of the levels. Default: the one currently ranked
    pub version: Option<i32>,
    #[serde(default = "default_suite")]
    pub suite: String,
    #[serde(default)]
    pub sort: SortBy,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

#[derive(Debug, Deserialize)]
pub struct LevelQuery {
    pub version: Option<i32>,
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
    pub version: i32,
    /// Number of levels in the suite
    pub levels: usize,
    pub entries: Vec<SuiteEntry>,
    /// Solvers that were last ranked in an earlier version. Their scores can't be
    /// compared with those of `entries`
    pub earlier: Vec<EarlierEntry>,
}

#[derive(Debug, Serialize)]
pub struct EarlierEntry {
    pub version: i32,
    /// Position in the ranking of that version, starting at 1
    pub rank: usize,
    /// Number of levels in the suite in that version
    pub levels: usize,
    #[serde(flatten)]
    pub entry: SuiteEntry,
}

#[derive(Debug, Serialize)]
pub struct LevelLeaderboard {
    pub version: i32,
    pub entries: Vec<LevelEntry>,
}

/// The requested version of the levels if it has been released, or the default.
fn choose(requested: Option<i32>, default: i32, versions: &Versions) -> Result<i32> {
    let version = requested.unwrap_or(default);
    if !versions.versions.contains(&version) {
        return Err(AppError::NotFound(format!("Unknown version: {version}")));
    }
    Ok(version)
}

/// GET /api/versions
/// Versions of the levels
pub async fn versions(State(state): State<AppState>) -> Result<Json<Versions>> {
    Ok(Json(state.db.versions().await?))
}

/// GET /api/suites
/// Suites a solver can be submitted to, with their levels
pub async fn suites(
    State(state): State<AppState>,
    Query(query): Query<SuitesQuery>,
) -> Result<Json<Vec<Suite>>> {
    let versions = state.db.versions().await?;
    let version = choose(query.version, versions.open, &versions)?;
    Ok(Json(suites::list(version)))
}

/// GET /api/methods
/// Kinds of solvers, with their papers
pub async fn methods() -> Json<&'static [Method]> {
    Json(METHODS)
}

/// GET /api/leaderboard
/// Rank solvers over all levels of a suite
pub async fn suite(
    State(state): State<AppState>,
    Query(query): Query<SuiteQuery>,
) -> Result<Json<SuiteLeaderboard>> {
    let versions = state.db.versions().await?;
    let version = choose(query.version, versions.ranked, &versions)?;
    let suite = suites::find(version, &query.suite)
        .ok_or_else(|| AppError::NotFound(format!("Unknown suite: {}", query.suite)))?;
    let limit = query.limit.clamp(1, 1000) as usize;
    let mut entries = state
        .db
        .get_suite_leaderboard(version, &suite, query.sort)
        .await?;

    let key = |entry: &SuiteEntry| (entry.username.clone(), entry.solver_name.clone());
    let mut seen: HashSet<_> = entries.iter().map(key).collect();
    let mut earlier = Vec::new();
    for &version in versions.versions.iter().rev().filter(|&&v| v < version) {
        let Some(suite) = suites::find(version, &query.suite) else {
            continue;
        };
        let ranking = state
            .db
            .get_suite_leaderboard(version, &suite, query.sort)
            .await?;
        for (i, entry) in ranking.into_iter().enumerate() {
            if entry.solved > 0 && seen.insert(key(&entry)) {
                earlier.push(EarlierEntry {
                    version,
                    rank: i + 1,
                    levels: suite.level_count(),
                    entry,
                });
            }
        }
    }
    entries.truncate(limit);
    earlier.truncate(limit);

    Ok(Json(SuiteLeaderboard {
        version,
        levels: suite.level_count(),
        entries,
        earlier,
    }))
}

/// GET /api/leaderboard/level
/// Rank solvers on a single level
pub async fn level(
    State(state): State<AppState>,
    Query(query): Query<LevelQuery>,
) -> Result<Json<LevelLeaderboard>> {
    let versions = state.db.versions().await?;
    let version = choose(query.version, versions.ranked, &versions)?;
    let entries = state
        .db
        .get_level_leaderboard(
            version,
            &query.map_name,
            &query.scenario_id,
            query.num_agents,
            query.sort,
            query.limit.clamp(1, 1000),
        )
        .await?;
    Ok(Json(LevelLeaderboard { version, entries }))
}
