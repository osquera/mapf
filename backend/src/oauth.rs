//! Lets users prove that a GitHub or ORCID account is theirs (OAuth 2.0 authorization
//! code flow). The browser signs in there and comes back to `/account` on the website
//! with a code, which we exchange for the identity. We keep no access tokens.
//!
//! The website must check that the sign-in was started in the same browser, with
//! `state`. Otherwise a link sent to someone else could connect the wrong accounts.

use std::{env, time::Duration};

use anyhow::Context;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    GitHub,
    Orcid,
}

/// A service whose accounts can be linked. Only available with credentials.
#[derive(Clone)]
pub struct Provider {
    kind: Kind,
    client_id: String,
    client_secret: String,
    /// Differs from the real one in tests, and for ORCID's sandbox
    url: String,
    api_url: String,
    redirect_uri: String,
}

// Without the secret
impl std::fmt::Debug for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} at {}", self.kind, self.url)
    }
}

#[derive(Debug, Serialize)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Where to send the browser, after adding `state` and, if `pkce` is set,
    /// `code_challenge` and `code_challenge_method=S256`
    pub authorize_url: String,
    pub pkce: bool,
}

/// An account at a provider.
#[derive(Debug, PartialEq)]
pub struct Identity {
    /// Never changes
    pub id: String,
    /// What the profile's address ends with. GitHub users can change theirs
    pub handle: String,
}

/// The providers that have been set up.
pub fn from_env() -> Vec<Provider> {
    let var = |name: &str| env::var(name).ok().filter(|value| !value.is_empty());
    let site_url = var("SITE_URL").unwrap_or_else(|| "http://localhost:5173".to_string());
    let redirect_uri = format!("{}/account", site_url.trim_end_matches('/'));
    let provider = |kind, prefix: &str, url: &str, api_url: &str| {
        Some(Provider {
            kind,
            client_id: var(&format!("{prefix}_CLIENT_ID"))?,
            client_secret: var(&format!("{prefix}_CLIENT_SECRET"))?,
            url: var(&format!("{prefix}_URL")).unwrap_or_else(|| url.to_string()),
            api_url: var(&format!("{prefix}_API_URL")).unwrap_or_else(|| api_url.to_string()),
            redirect_uri: redirect_uri.clone(),
        })
    };
    [
        provider(
            Kind::GitHub,
            "GITHUB",
            "https://github.com",
            "https://api.github.com",
        ),
        provider(Kind::Orcid, "ORCID", "https://orcid.org", ""),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl Provider {
    pub fn id(&self) -> &'static str {
        match self.kind {
            Kind::GitHub => "github",
            Kind::Orcid => "orcid",
        }
    }

    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::GitHub => "GitHub",
            Kind::Orcid => "ORCID",
        }
    }

    pub fn info(&self) -> anyhow::Result<ProviderInfo> {
        let mut params = vec![
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("response_type", "code"),
        ];
        let path = match self.kind {
            // Without a scope, we can only read what is public anyway
            Kind::GitHub => "login/oauth/authorize",
            Kind::Orcid => {
                params.push(("scope", "openid"));
                "oauth/authorize"
            }
        };
        let url = reqwest::Url::parse_with_params(&format!("{}/{path}", self.url), params)?;
        Ok(ProviderInfo {
            id: self.id(),
            name: self.name(),
            authorize_url: url.into(),
            pkce: self.kind == Kind::GitHub,
        })
    }

    /// Find out who signed in.
    pub async fn identify(&self, code: &str, verifier: Option<&str>) -> anyhow::Result<Identity> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            // GitHub rejects requests without one
            .user_agent("mapf-arena")
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut form = vec![
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.client_secret.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("code", code),
        ];
        if let Some(verifier) = verifier {
            form.push(("code_verifier", verifier));
        }
        let path = match self.kind {
            Kind::GitHub => "login/oauth/access_token",
            Kind::Orcid => "oauth/token",
        };
        let request = client.post(format!("{}/{path}", self.url)).form(&form);
        match self.kind {
            Kind::Orcid => {
                #[derive(Deserialize)]
                struct Token {
                    orcid: String,
                }
                let Token { orcid } = send(request).await?;
                Ok(Identity {
                    id: orcid.clone(),
                    handle: orcid,
                })
            }
            Kind::GitHub => {
                // Errors may come with status 200, but then there is no token
                #[derive(Deserialize)]
                struct Token {
                    access_token: String,
                }
                #[derive(Deserialize)]
                struct User {
                    id: u64,
                    login: String,
                }
                let Token { access_token } = send(request).await?;
                let request = client
                    .get(format!("{}/user", self.api_url))
                    .bearer_auth(access_token);
                let User { id, login } = send(request).await?;
                Ok(Identity {
                    id: id.to_string(),
                    handle: login,
                })
            }
        }
    }
}

async fn send<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> anyhow::Result<T> {
    let response = request.header("Accept", "application/json").send().await?;
    response
        .error_for_status()?
        .json()
        .await
        .context("Unexpected answer")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(kind: Kind) -> Provider {
        Provider {
            kind,
            client_id: "id".to_string(),
            client_secret: "hidden".to_string(),
            url: "https://example.org".to_string(),
            api_url: String::new(),
            redirect_uri: "https://mapf.dev/account".to_string(),
        }
    }

    #[test]
    fn authorize_urls_are_complete() {
        assert_eq!(
            provider(Kind::GitHub).info().unwrap().authorize_url,
            "https://example.org/login/oauth/authorize?client_id=id\
             &redirect_uri=https%3A%2F%2Fmapf.dev%2Faccount&response_type=code"
        );
        assert_eq!(
            provider(Kind::Orcid).info().unwrap().authorize_url,
            "https://example.org/oauth/authorize?client_id=id\
             &redirect_uri=https%3A%2F%2Fmapf.dev%2Faccount&response_type=code&scope=openid"
        );
    }

    #[test]
    fn secrets_are_not_logged() {
        assert!(!format!("{:?}", provider(Kind::GitHub)).contains("hidden"));
    }
}
