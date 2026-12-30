use axum::{
    extract::{Path, State},
    http::header::CONTENT_TYPE,
    response::IntoResponse,
};
use uuid::Uuid;

use crate::error::{AppError, Result};

use super::AppState;

/// GET /api/jobs/:id
/// Status of a verify or submit job, with its result once done
pub async fn get(State(state): State<AppState>, Path(id): Path<Uuid>) -> Result<impl IntoResponse> {
    let job = state
        .db
        .get_job_status(id)
        .await?
        .ok_or_else(|| AppError::NotFound("Unknown or expired job".to_string()))?;

    // The result can be several MB of JSON already, so splice it in as is
    let body = format!(
        r#"{{"status":"{}","jobs_ahead":{},"result":{}}}"#,
        job.status,
        job.jobs_ahead,
        job.result.as_deref().unwrap_or("null")
    );
    Ok(([(CONTENT_TYPE, "application/json")], body))
}
