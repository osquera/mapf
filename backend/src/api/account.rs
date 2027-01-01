use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::{generate_token, hash_token, SignedInUser},
    db::LinkedAccount,
    error::{AppError, Result},
    oauth::{Identity, Provider},
};

use super::AppState;

#[derive(Debug, Serialize)]
pub struct Account {
    pub username: String,
    /// Not shown to anyone else
    pub email: Option<String>,
    pub has_api_key: bool,
    /// Shown on the leaderboard
    pub linked: Vec<LinkedAccount>,
}

#[derive(Debug, Deserialize)]
pub struct ProviderRequest {
    /// From `GET /api/auth/providers`
    pub provider: String,
    /// What the provider sent the browser back with
    pub code: String,
    /// The secret behind `code_challenge`, for providers with `pkce`
    pub code_verifier: Option<String>,
}

/// GET /api/account
/// The user who is signed in
pub async fn get(State(state): State<AppState>, auth: SignedInUser) -> Result<Json<Account>> {
    let user = state.db.get_user(auth.user_id).await?;
    Ok(Json(Account {
        username: user.username,
        email: user.email,
        has_api_key: user.has_api_key,
        linked: state.db.linked_accounts(auth.user_id).await?,
    }))
}

/// Find out which account at a provider the user has just signed in to.
pub async fn identify<'a>(
    state: &'a AppState,
    req: &ProviderRequest,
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
/// Link the account that the user has just signed in to. It can then be used to sign
/// in here too
pub async fn link(
    State(state): State<AppState>,
    auth: SignedInUser,
    Json(req): Json<ProviderRequest>,
) -> Result<Json<Account>> {
    let (provider, identity) = identify(&state, &req).await?;
    state
        .db
        .link_account(auth.user_id, provider.id(), &identity)
        .await
        .map_err(|e| {
            if !e
                .as_database_error()
                .is_some_and(|e| e.is_unique_violation())
            {
                return e.into();
            }
            AppError::BadRequest(format!(
                "Another account here already uses {} on {}",
                identity.handle,
                provider.name()
            ))
        })?;
    get(State(state), auth).await
}

/// DELETE /api/account/links/:provider
pub async fn unlink(
    State(state): State<AppState>,
    auth: SignedInUser,
    Path(provider): Path<String>,
) -> Result<StatusCode> {
    if !state.db.unlink_account(auth.user_id, &provider).await? {
        return Err(AppError::BadRequest(
            "This is your only way to sign in, so it can't be unlinked".to_string(),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The only time that a key is sent to anyone.
#[derive(Debug, Serialize)]
pub struct NewKey {
    pub api_key: String,
}

/// POST /api/account/key
/// Create an API key. An earlier one stops working
pub async fn create_key(State(state): State<AppState>, auth: SignedInUser) -> Result<Json<NewKey>> {
    let api_key = generate_token();
    state
        .db
        .replace_api_keys(auth.user_id, &hash_token(&api_key))
        .await?;
    Ok(Json(NewKey { api_key }))
}
