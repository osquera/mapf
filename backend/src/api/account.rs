use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::AuthenticatedUser,
    db::LinkedAccount,
    error::{AppError, Result},
    oauth::{Identity, Provider, ProviderInfo},
};

use super::AppState;

#[derive(Debug, Serialize)]
pub struct Account {
    pub username: String,
    /// Shown on the leaderboard
    pub linked: Vec<LinkedAccount>,
}

#[derive(Debug, Deserialize)]
pub struct SignInRequest {
    /// From `GET /api/auth/providers`
    pub provider: String,
    /// What the provider sent the browser back with
    pub code: String,
    /// The secret behind `code_challenge`, for providers with `pkce`
    pub code_verifier: Option<String>,
}

/// GET /api/auth/providers
/// Services whose accounts can be linked
pub async fn providers(State(state): State<AppState>) -> Result<Json<Vec<ProviderInfo>>> {
    let providers = state
        .config
        .oauth_providers
        .iter()
        .map(|provider| provider.info());
    Ok(Json(providers.collect::<anyhow::Result<_>>()?))
}

/// GET /api/account
/// The user that an API key belongs to
pub async fn get(State(state): State<AppState>, auth: AuthenticatedUser) -> Result<Json<Account>> {
    Ok(Json(Account {
        username: state.db.get_username(auth.user_id).await?,
        linked: state.db.linked_accounts(auth.user_id).await?,
    }))
}

/// Find out which account at a provider the user has just signed in to.
pub async fn identify<'a>(
    state: &'a AppState,
    req: &SignInRequest,
) -> Result<(&'a Provider, Identity)> {
    let provider = state
        .config
        .oauth_providers
        .iter()
        .find(|provider| provider.id() == req.provider)
        .ok_or_else(|| AppError::NotFound(format!("Unknown provider: {}", req.provider)))?;
    let identity = provider
        .identify(&req.code, req.code_verifier.as_deref())
        .await
        .map_err(|e| {
            tracing::warn!("{} sign-in failed: {e:#}", provider.name());
            AppError::BadRequest(format!(
                "{} didn't confirm the sign-in. Please try again",
                provider.name()
            ))
        })?;
    Ok((provider, identity))
}

/// POST /api/account/links
/// Link the account that the user has just signed in to. It can then be used to replace
/// a lost API key
pub async fn link(
    State(state): State<AppState>,
    auth: AuthenticatedUser,
    Json(req): Json<SignInRequest>,
) -> Result<Json<Account>> {
    let (provider, identity) = identify(&state, &req).await?;
    state
        .db
        .link_account(auth.user_id, provider.id(), &identity)
        .await?;
    get(State(state), auth).await
}

/// DELETE /api/account/links/:provider
pub async fn unlink(
    State(state): State<AppState>,
    auth: AuthenticatedUser,
    Path(provider): Path<String>,
) -> Result<StatusCode> {
    state.db.unlink_account(auth.user_id, &provider).await?;
    Ok(StatusCode::NO_CONTENT)
}
