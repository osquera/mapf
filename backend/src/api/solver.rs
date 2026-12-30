use axum::{
    body::Bytes,
    extract::{
        multipart::{Multipart, MultipartError},
        State,
    },
    http::StatusCode,
    Json,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    auth::AuthenticatedUser,
    error::{AppError, Result},
    executor::WasmExecutor,
    validation::{self, Coordinate, GridMap},
};

use super::AppState;

#[derive(Debug, Deserialize)]
pub struct VerifyRequest {
    pub map: MapData,
    pub starts: Vec<Coordinate>,
    pub goals: Vec<Coordinate>,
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
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ExecutionStats {
    pub instruction_count: Option<u64>,
    pub execution_time_ms: u64,
    pub cost: Option<i64>,
    pub makespan: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct SubmitRequest {
    pub solver_name: String,
    pub map_name: String,
    pub scenario_id: String,
    pub map: MapData,
    pub starts: Vec<Coordinate>,
    pub goals: Vec<Coordinate>,
}

#[derive(Debug, Serialize)]
pub struct SubmitResponse {
    pub submission_id: String,
    pub verification_id: String,
    pub message: String,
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
/// Verify a WASM solver without storing results (open endpoint for testing)
pub async fn verify(
    State(state): State<AppState>,
    multipart: Multipart,
) -> Result<Json<VerifyResponse>> {
    let (wasm_bytes, req): (_, VerifyRequest) =
        read_upload(multipart, state.config.max_wasm_bytes()).await?;
    let grid_map = parse_problem(req.map, &req.starts, &req.goals)?;

    // Create executor
    let executor = WasmExecutor::new(
        state.config.solver_timeout_secs,
        state.config.solver_instruction_limit,
        state.config.solver_memory_mb,
    )
    .map_err(|e| AppError::WasmExecution(format!("Failed to create executor: {}", e)))?;

    // Execute solver
    let solver_result = executor
        .execute(&wasm_bytes, &grid_map, &req.starts, &req.goals)
        .await
        .map_err(|e| AppError::WasmExecution(format!("Execution failed: {}", e)))?;

    // If solver failed, return error
    if let Some(error) = &solver_result.error {
        return Ok(Json(VerifyResponse {
            valid: false,
            solution: None,
            validation_errors: vec![],
            stats: ExecutionStats {
                instruction_count: solver_result.stats.instruction_count,
                execution_time_ms: solver_result.stats.execution_time_ms,
                cost: None,
                makespan: None,
            },
            error: Some(error.clone()),
        }));
    }

    // Validate solution
    let solution = solver_result.solution.ok_or_else(|| {
        AppError::WasmExecution("Solver returned no solution and no error".to_string())
    })?;

    let validation_result =
        validation::validate_solution(&solution, &grid_map, &req.starts, &req.goals);

    // Calculate cost and makespan if valid
    let (cost, makespan) = if validation_result.valid {
        let cost: i64 = solution.paths.iter().map(|p| p.steps.len() as i64).sum();
        let makespan: i64 = solution
            .paths
            .iter()
            .map(|p| p.steps.len() as i64)
            .max()
            .unwrap_or(0);
        (Some(cost), Some(makespan))
    } else {
        (None, None)
    };

    Ok(Json(VerifyResponse {
        valid: validation_result.valid,
        solution: Some(solution),
        validation_errors: validation_result.errors,
        stats: ExecutionStats {
            instruction_count: solver_result.stats.instruction_count,
            execution_time_ms: solver_result.stats.execution_time_ms,
            cost,
            makespan,
        },
        error: None,
    }))
}

/// POST /api/submit
/// Submit a solver result to the leaderboard (requires authentication)
pub async fn submit(
    State(state): State<AppState>,
    auth: AuthenticatedUser,
    multipart: Multipart,
) -> Result<Json<SubmitResponse>> {
    let (wasm_bytes, req): (_, SubmitRequest) =
        read_upload(multipart, state.config.max_wasm_bytes()).await?;

    // Validate inputs
    if req.solver_name.is_empty() || req.map_name.is_empty() || req.scenario_id.is_empty() {
        return Err(AppError::BadRequest(
            "solver_name, map_name, and scenario_id are required".to_string(),
        ));
    }

    let grid_map = parse_problem(req.map, &req.starts, &req.goals)?;

    // Hash WASM for deduplication
    let mut hasher = Sha256::new();
    hasher.update(&wasm_bytes);
    let wasm_hash = format!("{:x}", hasher.finalize());

    // Create submission record
    let submission = state
        .db
        .create_submission(auth.user_id, &req.solver_name, &wasm_hash)
        .await?;

    // Execute and validate (reuse verify logic)
    let executor = WasmExecutor::new(
        state.config.solver_timeout_secs,
        state.config.solver_instruction_limit,
        state.config.solver_memory_mb,
    )
    .map_err(|e| AppError::WasmExecution(format!("Failed to create executor: {}", e)))?;

    let solver_result = executor
        .execute(&wasm_bytes, &grid_map, &req.starts, &req.goals)
        .await
        .map_err(|e| AppError::WasmExecution(format!("Execution failed: {}", e)))?;

    let valid = solver_result.error.is_none();
    let (cost, makespan, error_message) = if let Some(solution) = &solver_result.solution {
        let validation_result =
            validation::validate_solution(solution, &grid_map, &req.starts, &req.goals);

        if validation_result.valid {
            let cost: i64 = solution.paths.iter().map(|p| p.steps.len() as i64).sum();
            let makespan: i64 = solution
                .paths
                .iter()
                .map(|p| p.steps.len() as i64)
                .max()
                .unwrap_or(0);
            (Some(cost), Some(makespan), None)
        } else {
            let error_summary = validation_result
                .errors
                .iter()
                .map(|e| e.details.clone())
                .collect::<Vec<_>>()
                .join("; ");
            (None, None, Some(error_summary))
        }
    } else {
        (None, None, solver_result.error.clone())
    };

    // Store verification result
    let verification = state
        .db
        .create_verification_result(
            submission.id,
            &req.map_name,
            &req.scenario_id,
            req.starts.len() as i32,
            valid && cost.is_some(),
            cost,
            makespan,
            solver_result.stats.instruction_count.map(|c| c as i64),
            solver_result.stats.execution_time_ms as i64,
            error_message.as_deref(),
        )
        .await?;

    tracing::info!(
        "Submission {} verified: valid={}, cost={:?}",
        submission.id,
        valid && cost.is_some(),
        cost
    );

    Ok(Json(SubmitResponse {
        submission_id: submission.id.to_string(),
        verification_id: verification.id.to_string(),
        message: if valid && cost.is_some() {
            "Submission verified and added to leaderboard".to_string()
        } else {
            format!(
                "Submission recorded but not valid: {}",
                error_message.unwrap_or_else(|| "Unknown error".to_string())
            )
        },
    }))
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
        assert_eq!(req.map.width, 1);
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
