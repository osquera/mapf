use std::path::Path;

use axum::{
    body::Bytes,
    extract::{
        multipart::{Multipart, MultipartError},
        Query, State,
    },
    http::StatusCode,
    Json,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    auth::Submitter,
    benchmark::{self, Problem},
    bounds::{self, Bound},
    db::{NewSubmission, QueuedSubmission, SubmissionLimits},
    error::{AppError, Result},
    methods,
    papers::{self, Paper},
    scoring::LevelScore,
    suites,
    validation::{self, Coordinate, GridMap},
};

use super::AppState;

/// Queued uploads are kept in the database, so anonymous ones are limited.
const MAX_PENDING_VERIFY_JOBS: i64 = 20;
const MAX_PENDING_SUBMISSIONS_PER_USER: i64 = 3;

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VerifyRequest {
    /// One of the ranked levels
    Level {
        scenario_id: String,
        num_agents: usize,
    },
    Custom {
        map: MapData,
        starts: Vec<Coordinate>,
        goals: Vec<Coordinate>,
    },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MapData {
    pub width: u32,
    pub height: u32,
    pub tiles: Vec<u8>,
}

#[derive(Debug, Serialize)]
pub struct VerifyResponse {
    pub valid: bool,
    pub solution: Option<validation::Solution>,
    pub validation_errors: Vec<validation::ValidationError>,
    pub stats: ExecutionStats,
    /// What this run would get on the leaderboard, if it is valid
    pub score: Option<LevelScore>,
    pub error: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct ExecutionStats {
    pub instruction_count: Option<u64>,
    pub execution_time_ms: u64,
    pub cost: Option<i64>,
    pub makespan: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct SubmitRequest {
    pub solver_name: String,
    /// Suite to run, see `GET /api/suites`
    pub suite: String,
    /// What it is based on, see `GET /api/methods`
    pub method: Option<String>,
    /// Or the DOI or arXiv link of a paper
    pub paper: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct VerifyQueued {
    pub job_id: Uuid,
}

#[derive(Debug, Serialize)]
pub struct SubmitQueued {
    pub submission_id: Uuid,
    /// Number of levels the solver will be run on
    pub levels: usize,
}

impl VerifyRequest {
    /// The problem to solve, and the lowest cost possible if that is known.
    pub async fn load(self, maps_dir: &Path) -> Result<(Problem, Option<Bound>)> {
        match self {
            VerifyRequest::Level {
                scenario_id,
                num_agents,
            } => {
                let ladder = suites::find_level(&scenario_id, num_agents)
                    .ok_or_else(|| AppError::NotFound("Unknown level".to_string()))?;
                let problem =
                    benchmark::load(maps_dir, &ladder.map_name, &scenario_id, num_agents).await?;
                Ok((problem, bounds::find(&scenario_id, num_agents)))
            }
            VerifyRequest::Custom { map, starts, goals } => {
                let map = parse_problem(map, &starts, &goals)?;
                Ok((Problem { map, starts, goals }, None))
            }
        }
    }
}

impl VerifyResponse {
    /// Why the run doesn't count, or `None` if it is valid.
    pub fn error_summary(&self) -> Option<String> {
        if self.valid {
            return None;
        }
        Some(self.error.clone().unwrap_or_else(|| {
            let details: Vec<_> = self.validation_errors.iter().map(|e| &*e.details).collect();
            details.join("; ")
        }))
    }
}

/// Read a solver upload: a `wasm` file part and a `request` part holding JSON.
async fn read_upload<T: DeserializeOwned>(
    mut multipart: Multipart,
    max_wasm_bytes: usize,
) -> Result<(Bytes, T)> {
    let mut wasm = None;
    let mut request = None;

    while let Some(field) = multipart.next_field().await.map_err(multipart_error)? {
        match field.name() {
            Some("wasm") => wasm = Some(field.bytes().await.map_err(multipart_error)?),
            Some("request") => request = Some(field.bytes().await.map_err(multipart_error)?),
            _ => {}
        }
    }

    let missing = |name| AppError::BadRequest(format!("Missing '{}' part in upload", name));
    let wasm = wasm.ok_or_else(|| missing("wasm"))?;
    let request = request.ok_or_else(|| missing("request"))?;

    if wasm.len() > max_wasm_bytes {
        return Err(AppError::PayloadTooLarge(format!(
            "WASM file too large: {} bytes (max: {} bytes)",
            wasm.len(),
            max_wasm_bytes
        )));
    }

    let request = serde_json::from_slice(&request)
        .map_err(|e| AppError::BadRequest(format!("Invalid 'request' JSON: {}", e)))?;

    Ok((wasm, request))
}

fn multipart_error(e: MultipartError) -> AppError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        AppError::PayloadTooLarge("Upload too large".to_string())
    } else {
        AppError::BadRequest(format!("Invalid upload: {}", e.body_text()))
    }
}

/// Check that the map and agents are well-formed, so a malformed request is
/// rejected up front instead of being blamed on the solver.
fn parse_problem(map: MapData, starts: &[Coordinate], goals: &[Coordinate]) -> Result<GridMap> {
    if map.tiles.len() as u64 != u64::from(map.width) * u64::from(map.height) {
        return Err(AppError::BadRequest(format!(
            "Map has {} tiles, expected {}x{}",
            map.tiles.len(),
            map.width,
            map.height
        )));
    }
    if starts.is_empty() || starts.len() != goals.len() {
        return Err(AppError::BadRequest(format!(
            "Need at least one agent and one goal per start, got {} starts and {} goals",
            starts.len(),
            goals.len()
        )));
    }

    Ok(GridMap {
        width: map.width,
        height: map.height,
        tiles: map.tiles,
    })
}

/// POST /api/verify
/// Queue a run whose result isn't ranked (open endpoint for testing)
pub async fn verify(
    State(state): State<AppState>,
    multipart: Multipart,
) -> Result<(StatusCode, Json<VerifyQueued>)> {
    let (wasm_bytes, req): (_, VerifyRequest) =
        read_upload(multipart, state.config.max_wasm_bytes()).await?;
    let request = to_json(&req)?;
    // Reject malformed problems before queueing
    req.load(&state.config.maps_dir).await?;

    if state.db.count_pending_verify_jobs().await? >= MAX_PENDING_VERIFY_JOBS {
        return Err(AppError::TooManyRequests(
            "The verification queue is full, try again shortly".to_string(),
        ));
    }

    let job_id = state.db.queue_verify(&wasm_bytes, &request).await?;
    Ok((StatusCode::ACCEPTED, Json(VerifyQueued { job_id })))
}

/// POST /api/submit
/// Queue a solver to run on a whole suite of levels (requires authentication)
pub async fn submit(
    State(state): State<AppState>,
    auth: Submitter,
    multipart: Multipart,
) -> Result<(StatusCode, Json<SubmitQueued>)> {
    let (wasm_bytes, req): (_, SubmitRequest) =
        read_upload(multipart, state.config.max_wasm_bytes()).await?;

    if req.solver_name.is_empty() {
        return Err(AppError::BadRequest("solver_name is required".to_string()));
    }
    if let Some(method) = req.method.as_deref().filter(|id| !methods::exists(id)) {
        return Err(AppError::BadRequest(format!("Unknown method: {method}")));
    }
    if req.method.is_some() && req.paper.is_some() {
        return Err(AppError::BadRequest(
            "Choose either a method or a paper".to_string(),
        ));
    }
    let version = state.db.versions().await?.open;
    let suite = suites::find(version, &req.suite)
        .ok_or_else(|| AppError::NotFound(format!("Unknown suite: {}", req.suite)))?;

    let paper = match &req.paper {
        Some(reference) => Some(papers::find(reference).await?),
        None => None,
    };

    let wasm_hash = format!("{:x}", Sha256::digest(&wasm_bytes));
    let jobs = suite.jobs().map_err(anyhow::Error::from)?;
    let username = state.db.get_user(auth.user_id).await?.username;
    let unlimited = state.config.unlimited_users.contains(&username);
    let limits = SubmissionLimits {
        waiting: MAX_PENDING_SUBMISSIONS_PER_USER,
        per_day: if unlimited {
            i64::MAX
        } else {
            state.config.submissions_per_day
        },
    };
    let queued = state
        .db
        .queue_submission(
            NewSubmission {
                user_id: auth.user_id,
                solver_name: &req.solver_name,
                method: req.method.as_deref(),
                paper,
                version,
                suite: suite.name,
                wasm_hash: &wasm_hash,
                wasm: &wasm_bytes,
            },
            &jobs,
            limits,
        )
        .await?;
    let submission_id = match queued {
        QueuedSubmission::Queued(id) => id,
        QueuedSubmission::TooManyWaiting => {
            return Err(AppError::TooManyRequests(format!(
                "You already have {MAX_PENDING_SUBMISSIONS_PER_USER} submissions waiting"
            )))
        }
        QueuedSubmission::TooManyToday(minutes) => {
            return Err(AppError::TooManyRequests(format!(
                "You can submit {} solvers in 24 hours. Your next one is possible in {} h {} min",
                state.config.submissions_per_day,
                minutes / 60,
                minutes % 60
            )))
        }
    };

    Ok((
        StatusCode::ACCEPTED,
        Json(SubmitQueued {
            submission_id,
            levels: suite.level_count(),
        }),
    ))
}

#[derive(Debug, Deserialize)]
pub struct PaperQuery {
    /// DOI or arXiv link
    pub reference: String,
}

/// GET /api/papers
/// Look up a paper before linking it to a solver (requires authentication)
pub async fn find_paper(_: Submitter, Query(query): Query<PaperQuery>) -> Result<Json<Paper>> {
    Ok(Json(papers::find(&query.reference).await?))
}

fn to_json(request: &impl Serialize) -> Result<String> {
    Ok(serde_json::to_string(request).map_err(anyhow::Error::from)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, extract::FromRequest, http::Request};

    const PROBLEM: &str = r#"{"map":{"width":1,"height":1,"tiles":[1]},
        "starts":[{"x":0,"y":0}],"goals":[{"x":0,"y":0}]}"#;

    /// Build a multipart body from (name, content) parts and read it back.
    async fn upload(parts: &[(&str, &[u8])]) -> Result<(Bytes, VerifyRequest)> {
        let mut body = Vec::new();
        for (name, content) in parts {
            body.extend_from_slice(
                format!("--X\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n")
                    .as_bytes(),
            );
            body.extend_from_slice(content);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(b"--X--\r\n");

        let request = Request::builder()
            .method("POST")
            .header("content-type", "multipart/form-data; boundary=X")
            .body(Body::from(body))
            .unwrap();
        let multipart = Multipart::from_request(request, &()).await.unwrap();
        read_upload(multipart, 8).await
    }

    #[tokio::test]
    async fn reads_binary_upload() {
        let wasm = b"\0asm\r\n\xff\0"; // exactly the 8-byte limit
        let (bytes, req) = upload(&[("request", PROBLEM.as_bytes()), ("wasm", wasm)])
            .await
            .unwrap();
        assert_eq!(&bytes[..], wasm);
        assert!(matches!(req, VerifyRequest::Custom { map, .. } if map.width == 1));
    }

    #[tokio::test]
    async fn rejects_oversized_wasm() {
        let result = upload(&[("wasm", &[0; 9]), ("request", PROBLEM.as_bytes())]).await;
        assert!(matches!(result, Err(AppError::PayloadTooLarge(_))));
    }

    #[tokio::test]
    async fn rejects_incomplete_or_invalid_upload() {
        for parts in [
            &[("wasm", &b"x"[..])][..],
            &[("request", PROBLEM.as_bytes())],
            &[("wasm", b"x"), ("request", b"{}")],
        ] {
            assert!(matches!(upload(parts).await, Err(AppError::BadRequest(_))));
        }
    }

    fn parse(tiles: usize, starts: usize, goals: usize) -> Result<GridMap> {
        let map = MapData {
            width: 2,
            height: 2,
            tiles: vec![1; tiles],
        };
        let agent = Coordinate { x: 0, y: 0 };
        parse_problem(map, &vec![agent.clone(); starts], &vec![agent; goals])
    }

    #[test]
    fn accepts_well_formed_problem() {
        assert!(parse(4, 1, 1).is_ok());
    }

    #[test]
    fn rejects_malformed_problems() {
        assert!(parse(3, 1, 1).is_err(), "too few tiles");
        assert!(parse(4, 0, 0).is_err(), "no agents");
        assert!(parse(4, 2, 1).is_err(), "missing goal");
    }
}
