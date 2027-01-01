//! People sign in on the website and get a session cookie. Scripts can submit solvers
//! with an API key instead, which can't do anything else: whoever finds one must not be
//! able to take over the account.

use axum::{
    async_trait,
    extract::FromRequestParts,
    http::{header, request::Parts, HeaderMap, Method},
};
use rand::Rng;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    api::AppState,
    error::{AppError, Result},
};

const COOKIE: &str = "session";
pub const SESSION_DAYS: i32 = 30;

/// Generate an API key, or the secret of a session or sign-in (32 random characters)
pub fn generate_token() -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    const LEN: usize = 32;
    let mut rng = rand::thread_rng();

    (0..LEN)
        .map(|_| {
            let idx = rng.gen_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect()
}

/// Hash a token for storage and lookup.
///
/// Unsalted SHA-256 is deliberate: tokens are looked up by their hash, so it must
/// be deterministic, and they are long and random, so a slow password hash
/// would add nothing.
pub fn hash_token(token: &str) -> String {
    format!("{:x}", Sha256::digest(token.as_bytes()))
}

/// The cookie for a new session, or one that removes it.
pub fn session_cookie(token: Option<&str>, site_url: &str) -> String {
    let max_age = token.map_or(0, |_| SESSION_DAYS * 24 * 60 * 60);
    let token = token.unwrap_or_default();
    let secure = if site_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    format!("{COOKIE}={token}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}")
}

pub fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(name, token)| *name == COOKIE && !token.is_empty())
        .map(|(_, token)| token)
}

/// Browsers add cookies by themselves, so check that our website made the request.
/// `SameSite` already stops other sites, but not other subdomains.
fn is_from_website(parts: &Parts, allowed: &[String]) -> bool {
    parts.method == Method::GET
        || parts.headers.get(header::ORIGIN).is_none_or(|origin| {
            allowed
                .iter()
                .any(|allowed| allowed.as_bytes() == origin.as_bytes())
        })
}

/// A user who is signed in on the website
pub struct SignedInUser {
    pub user_id: Uuid,
}

#[async_trait]
impl FromRequestParts<AppState> for SignedInUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let signed_out = || AppError::Auth("You are not signed in".to_string());
        if !is_from_website(parts, &state.config.cors_allowed_origins) {
            return Err(signed_out());
        }
        let token = session_token(&parts.headers).ok_or_else(signed_out)?;
        let user_id = state.db.session_user(&hash_token(token)).await?;
        Ok(Self {
            user_id: user_id.ok_or_else(signed_out)?,
        })
    }
}

/// Someone who may submit solvers: a signed-in user, or a script with an API key
pub struct Submitter {
    pub user_id: Uuid,
}

#[async_trait]
impl FromRequestParts<AppState> for Submitter {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let Some(header) = parts.headers.get(header::AUTHORIZATION) else {
            let SignedInUser { user_id } = SignedInUser::from_request_parts(parts, state).await?;
            return Ok(Self { user_id });
        };
        let api_key = header
            .to_str()
            .ok()
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(|| AppError::Auth("Invalid Authorization header format".to_string()))?;
        let api_key_record = state
            .db
            .get_api_key_by_hash(&hash_token(api_key))
            .await?
            .ok_or_else(|| AppError::Auth("Invalid API key".to_string()))?;
        state.db.update_api_key_last_used(api_key_record.id).await?;
        Ok(Self {
            user_id: api_key_record.user_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_deterministic_sha256() {
        // Stored hashes depend on this exact value; changing it revokes all keys
        assert_eq!(
            hash_token("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn generated_tokens_are_long_and_unique() {
        let token = generate_token();
        assert_eq!(token.len(), 32);
        assert_ne!(token, generate_token());
    }

    #[test]
    fn scripts_cannot_read_the_cookie() {
        let cookie = session_cookie(Some("abc"), "https://mapf.dev");
        assert!(cookie.starts_with("session=abc; Path=/; Max-Age=2592000; HttpOnly"));
        assert!(cookie.ends_with("; SameSite=Lax; Secure"));
        // Safari ignores secure cookies on http://localhost
        assert!(!session_cookie(Some("abc"), "http://localhost:5173").contains("Secure"));
        assert!(session_cookie(None, "https://mapf.dev").contains("session=; Path=/; Max-Age=0;"));
    }

    #[test]
    fn finds_the_session_among_other_cookies() {
        let token = |cookies: &str| {
            let headers = HeaderMap::from_iter([(header::COOKIE, cookies.parse().unwrap())]);
            session_token(&headers).map(str::to_string)
        };
        assert_eq!(token("a=b; session=abc; c=d").as_deref(), Some("abc"));
        assert_eq!(token("my-session=abc; session="), None);
    }

    #[test]
    fn only_the_website_can_use_the_cookie() {
        let allowed = ["https://mapf.dev".to_string()];
        let check = |method: &str, origin: Option<&str>| {
            let mut request = axum::http::Request::builder().method(method);
            if let Some(origin) = origin {
                request = request.header("origin", origin);
            }
            is_from_website(&request.body(()).unwrap().into_parts().0, &allowed)
        };
        assert!(check("POST", Some("https://mapf.dev")));
        assert!(check("POST", None));
        assert!(!check("POST", Some("https://evil.mapf.dev")));
        assert!(!check("DELETE", Some("null")));
    }
}
