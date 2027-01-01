use std::net::SocketAddr;

use axum::{
    extract::{ConnectInfo, State},
    http::HeaderMap,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::{generate_api_key, hash_api_key, AuthenticatedUser},
    error::{AppError, Result},
    rate_limit,
};

use super::{account, account::SignInRequest, AppState};

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    pub email: String,
    pub key_name: String,
}

/// The only time that a key is sent to anyone.
#[derive(Debug, Serialize)]
pub struct NewKey {
    pub username: String,
    pub api_key: String,
}

const MAX_USERNAME_LEN: usize = 40;
/// Longer ones can't receive mail
const MAX_EMAIL_LEN: usize = 254;

/// No spaces or letters that look like others, so that nobody can pose as someone else.
fn check_username(username: &str) -> Result<&str> {
    let username = username.trim();
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if username.is_empty() || username.len() > MAX_USERNAME_LEN || !username.chars().all(allowed) {
        return Err(AppError::BadRequest(format!(
            "Usernames have up to {MAX_USERNAME_LEN} characters: a-z, 0-9, and - _ ."
        )));
    }
    Ok(username)
}

fn check_email(email: &str) -> Result<&str> {
    let email = email.trim();
    let is_address = email
        .rsplit_once('@')
        .is_some_and(|(name, domain)| !name.is_empty() && !domain.is_empty())
        && !email.contains(char::is_whitespace);
    if !is_address || email.len() > MAX_EMAIL_LEN {
        return Err(AppError::BadRequest("Invalid email address".to_string()));
    }
    Ok(email)
}

/// Anyone can use these endpoints, so each address only gets to a few times.
fn check_rate(state: &AppState, peer: SocketAddr, headers: &HeaderMap) -> Result<()> {
    if state
        .sign_ups
        .allow(rate_limit::client_address(peer, headers))
    {
        return Ok(());
    }
    Err(AppError::TooManyRequests(
        "Too many attempts from your network, try again in an hour".to_string(),
    ))
}

/// POST /api/auth/register
/// Create a new user and generate an API key
pub async fn register(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<RegisterRequest>,
) -> Result<Json<NewKey>> {
    let username = check_username(&req.username)?;
    let email = check_email(&req.email)?;
    if req.key_name.chars().count() > 255 {
        return Err(AppError::BadRequest("key_name is too long".to_string()));
    }
    check_rate(&state, peer, &headers)?;

    let api_key = generate_api_key();
    state
        .db
        .create_user(username, email, &hash_api_key(&api_key), &req.key_name)
        .await
        .map_err(|e| {
            // Names of the indexes
            let taken = match e.as_database_error().and_then(|e| e.constraint()) {
                Some("users_username_unique") => "This username is taken",
                Some("users_email_unique") => "There already is an account with this email address",
                _ => return e.into(),
            };
            AppError::BadRequest(taken.to_string())
        })?;
    tracing::info!("Created user {username}");
    Ok(Json(NewKey {
        username: username.to_string(),
        api_key,
    }))
}

/// POST /api/account/key
/// Replace the API key, for example because someone else may have seen it
pub async fn replace_key(
    State(state): State<AppState>,
    auth: AuthenticatedUser,
) -> Result<Json<NewKey>> {
    let api_key = generate_api_key();
    state
        .db
        .replace_api_keys(auth.user_id, &hash_api_key(&api_key))
        .await?;
    Ok(Json(NewKey {
        username: state.db.get_username(auth.user_id).await?,
        api_key,
    }))
}

/// POST /api/auth/recover
/// Replace a lost API key, by signing in to an account that was linked before
pub async fn recover(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<SignInRequest>,
) -> Result<Json<NewKey>> {
    check_rate(&state, peer, &headers)?;
    let (provider, identity) = account::identify(&state, &req).await?;
    let user_id = state
        .db
        .find_linked_user(provider.id(), &identity.id)
        .await?
        .ok_or_else(|| {
            AppError::NotFound(format!(
                "No account here is linked to {} on {}",
                identity.handle,
                provider.name()
            ))
        })?;
    replace_key(State(state), AuthenticatedUser { user_id }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_usernames() {
        assert_eq!(check_username(" ann-b_2.c ").unwrap(), "ann-b_2.c");
        // The last one starts with a Cyrillic letter
        for name in ["", "  ", "ann b", "ann\u{200b}", &"a".repeat(41), "аnn"] {
            assert!(check_username(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn checks_emails() {
        assert_eq!(check_email(" a@b.dk ").unwrap(), "a@b.dk");
        let long = format!("{}@b.dk", "a".repeat(250));
        for email in ["", "a", "@", "a@", "@b.dk", "a b@c.dk", &long] {
            assert!(check_email(email).is_err(), "{email:?}");
        }
    }
}
