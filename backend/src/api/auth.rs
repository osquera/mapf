//! Signing in, and up. First someone proves who they are, by signing in to GitHub or ORCID
//! or by opening a link we have emailed. If we don't know them yet, they pick a username.

use std::net::SocketAddr;

use axum::{
    extract::{ConnectInfo, State},
    http::{header::SET_COOKIE, HeaderMap, StatusCode},
    response::{AppendHeaders, IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};

use crate::{
    auth::{generate_token, hash_token, session_cookie, session_token},
    db::{Proof, SignIn},
    error::{AppError, Result},
    oauth::ProviderInfo,
    rate_limit,
};

use super::{account, account::ProviderRequest, AppState};

#[derive(Debug, Serialize)]
pub struct Options {
    /// Services whose accounts can be used to sign in, and linked
    pub providers: Vec<ProviderInfo>,
    /// Whether we can send links by email
    pub email: bool,
}

#[derive(Debug, Deserialize)]
pub struct EmailRequest {
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct FinishRequest {
    /// From the link, or from an earlier answer
    pub token: String,
    /// For new users
    pub username: Option<String>,
}

/// Comes with a session cookie if `signed_in`. Otherwise this is a new user, who should
/// send the token again with a username.
#[derive(Debug, Serialize)]
pub struct SignInResult {
    pub signed_in: bool,
    pub token: Option<String>,
    pub suggested_username: Option<String>,
}

const MAX_USERNAME_LEN: usize = 40;
/// Longer ones can't receive mail
const MAX_EMAIL_LEN: usize = 254;
/// So that nobody can flood someone else's inbox
const MAX_LINKS_PER_HOUR: i64 = 5;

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

fn check_email(email: &str) -> Result<lettre::Address> {
    let email = email.trim();
    let address = email.parse().ok().filter(|_| email.len() <= MAX_EMAIL_LEN);
    address.ok_or_else(|| AppError::BadRequest("Invalid email address".to_string()))
}

/// Anyone can use these endpoints, so each network only gets to a few times.
fn check_rate(state: &AppState, peer: SocketAddr, headers: &HeaderMap) -> Result<()> {
    if state
        .sign_ins
        .allow(rate_limit::client_address(peer, headers))
    {
        return Ok(());
    }
    Err(AppError::TooManyRequests(
        "Too many attempts from your network, try again in an hour".to_string(),
    ))
}

/// GET /api/auth/providers
/// The ways to sign in
pub async fn options(State(state): State<AppState>) -> Result<Json<Options>> {
    let providers = state
        .config
        .oauth_providers
        .iter()
        .map(|provider| provider.info());
    Ok(Json(Options {
        providers: providers.collect::<anyhow::Result<_>>()?,
        email: state.config.mailer.is_some(),
    }))
}

/// POST /api/auth/email
/// Send a link to sign in with. The answer doesn't tell whether there is an account
pub async fn email(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<EmailRequest>,
) -> Result<StatusCode> {
    let address = check_email(&req.email)?;
    let Some(mailer) = &state.config.mailer else {
        return Err(AppError::NotFound("Email is not available".to_string()));
    };
    check_rate(&state, peer, &headers)?;
    if state.db.count_recent_links(address.as_ref()).await? >= MAX_LINKS_PER_HOUR {
        return Err(AppError::TooManyRequests(
            "We have already sent several links to this address, try again in an hour".to_string(),
        ));
    }

    let token = generate_token();
    let proof = Proof {
        email: Some(address.to_string()),
        ..Proof::default()
    };
    state.db.start_sign_in(&hash_token(&token), &proof).await?;
    // Behind a #, so that it doesn't end up in the logs of web servers
    let link = format!("{}/account#token={token}", state.config.site_url);
    mailer.send_link(address, &link).await.map_err(|e| {
        tracing::error!("Failed to send an email: {e:#}");
        AppError::BadRequest("The email could not be sent. Please try again later".to_string())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// POST /api/auth/oauth
/// Sign in with the GitHub or ORCID account that the user has just signed in to
pub async fn oauth(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<ProviderRequest>,
) -> Result<Response> {
    check_rate(&state, peer, &headers)?;
    let (provider, identity) = account::identify(&state, &req).await?;
    let token = generate_token();
    let proof = Proof {
        email: None,
        provider: Some(provider.id().to_string()),
        external_id: Some(identity.id),
        handle: Some(identity.handle),
    };
    state.db.start_sign_in(&hash_token(&token), &proof).await?;
    finish_sign_in(&state, token, None).await
}

/// POST /api/auth/finish
/// Sign in with the token from an email, or sign up by adding a username
pub async fn finish(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<FinishRequest>,
) -> Result<Response> {
    let username = req.username.as_deref().map(check_username).transpose()?;
    if username.is_some() {
        check_rate(&state, peer, &headers)?;
    }
    finish_sign_in(&state, req.token, username).await
}

async fn finish_sign_in(
    state: &AppState,
    token: String,
    username: Option<&str>,
) -> Result<Response> {
    let session = generate_token();
    let result = state
        .db
        .finish_sign_in(&hash_token(&token), username, &hash_token(&session))
        .await
        .map_err(
            |e| match e.as_database_error().and_then(|e| e.constraint()) {
                // Name of the index
                Some("users_username_unique") => {
                    AppError::BadRequest("This username is taken".to_string())
                }
                _ => e.into(),
            },
        )?;
    match result {
        SignIn::Expired => Err(AppError::BadRequest(
            "This sign-in has expired or was already used. Please sign in again".to_string(),
        )),
        SignIn::NewUser(proof) => Ok(Json(SignInResult {
            signed_in: false,
            token: Some(token),
            // ORCID iDs are just numbers
            suggested_username: proof
                .handle
                .filter(|_| proof.provider.as_deref() == Some("github")),
        })
        .into_response()),
        SignIn::Done => {
            let cookie = session_cookie(Some(&session), &state.config.site_url);
            let result = SignInResult {
                signed_in: true,
                token: None,
                suggested_username: None,
            };
            Ok((AppendHeaders([(SET_COOKIE, cookie)]), Json(result)).into_response())
        }
    }
}

/// DELETE /api/auth/session
/// Sign out
pub async fn sign_out(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse> {
    if let Some(token) = session_token(&headers) {
        state.db.delete_session(&hash_token(token)).await?;
    }
    let cookie = session_cookie(None, &state.config.site_url);
    Ok((
        StatusCode::NO_CONTENT,
        AppendHeaders([(SET_COOKIE, cookie)]),
    ))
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
        assert_eq!(check_email(" a@b.dk ").unwrap().to_string(), "a@b.dk");
        let long = format!("{}@b.dk", "a".repeat(250));
        let two = "a@b.dk, c@d.dk";
        let header = "a@b.dk\r\nBcc: c@d.dk";
        for email in ["", "a", "@", "a@", "@b.dk", "a b@c.dk", &long, two, header] {
            assert!(check_email(email).is_err(), "{email:?}");
        }
    }
}
