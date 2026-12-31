use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("WASM execution error: {0}")]
    WasmExecution(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Authentication error: {0}")]
    Auth(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("Too many requests: {0}")]
    TooManyRequests(String),

    #[error("Payload too large: {0}")]
    PayloadTooLarge(String),

    #[error("Internal server error: {0}")]
    Internal(#[from] anyhow::Error),
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, error_message) = match self {
            AppError::Database(e) => {
                tracing::error!("Database error: {}", e);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Database error".to_string(),
                )
            }
            AppError::WasmExecution(e) => (StatusCode::BAD_REQUEST, e),
            AppError::Validation(e) => (StatusCode::BAD_REQUEST, e),
            AppError::Auth(e) => (StatusCode::UNAUTHORIZED, e),
            AppError::NotFound(e) => (StatusCode::NOT_FOUND, e),
            AppError::BadRequest(e) => (StatusCode::BAD_REQUEST, e),
            AppError::TooManyRequests(e) => (StatusCode::TOO_MANY_REQUESTS, e),
            AppError::PayloadTooLarge(e) => (StatusCode::PAYLOAD_TOO_LARGE, e),
            AppError::Internal(e) => {
                tracing::error!("Internal error: {}", e);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_string(),
                )
            }
        };

        let body = Json(json!({
            "error": error_message,
        }));

        (status, body).into_response()
    }
}
