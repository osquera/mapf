use axum::{
    async_trait,
    extract::FromRequestParts,
    http::request::Parts,
};
use rand::Rng;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    api::AppState,
    error::{AppError, Result},
};

/// Generate a new API key (random 32-character string)
pub fn generate_api_key() -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    const KEY_LEN: usize = 32;
    let mut rng = rand::thread_rng();

    (0..KEY_LEN)
        .map(|_| {
            let idx = rng.gen_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect()
}

/// Hash an API key for storage and lookup.
///
/// Unsalted SHA-256 is deliberate: keys are looked up by their hash, so it must
/// be deterministic, and they are long and random, so a slow password hash
/// would add nothing.
pub fn hash_api_key(key: &str) -> String {
    format!("{:x}", Sha256::digest(key.as_bytes()))
}

/// Authenticated user extracted from request
#[derive(Clone)]
pub struct AuthenticatedUser {
    pub user_id: Uuid,
    pub api_key_id: Uuid,
}

#[async_trait]
impl FromRequestParts<AppState> for AuthenticatedUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        // Extract API key from Authorization header
        let auth_header = parts
            .headers
            .get("Authorization")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| AppError::Auth("Missing Authorization header".to_string()))?;

        // Parse Bearer token
        let api_key = auth_header
            .strip_prefix("Bearer ")
            .ok_or_else(|| AppError::Auth("Invalid Authorization header format".to_string()))?;

        let api_key_record = state
            .db
            .get_api_key_by_hash(&hash_api_key(api_key))
            .await?
            .ok_or_else(|| AppError::Auth("Invalid API key".to_string()))?;

        // Update last used timestamp
        state
            .db
            .update_api_key_last_used(api_key_record.id)
            .await?;

        Ok(AuthenticatedUser {
            user_id: api_key_record.user_id,
            api_key_id: api_key_record.id,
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
            hash_api_key("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn generated_keys_are_long_and_unique() {
        let key = generate_api_key();
        assert_eq!(key.len(), 32);
        assert_ne!(key, generate_api_key());
    }
}
