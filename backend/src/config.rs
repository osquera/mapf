use std::{env, path::PathBuf};

use crate::{
    mail::Mailer,
    oauth::{self, Provider},
};

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub server_host: String,
    pub server_port: u16,
    pub cors_allowed_origins: Vec<String>,
    pub max_wasm_size_mb: usize,
    /// How many solvers each user can submit in 24 hours
    pub submissions_per_day: i64,
    /// Names of users without that limit, such as those who run the site
    pub unlimited_users: Vec<String>,
    pub solver_timeout_secs: u64,
    pub solver_instruction_limit: u64,
    pub solver_memory_mb: usize,
    /// Directory with the MovingAI `.map` files and their `scen-even/` scenarios
    pub maps_dir: PathBuf,
    /// Address of the website, without a slash at the end
    pub site_url: String,
    /// Sends links to sign in with, if it has been set up
    pub mailer: Option<Mailer>,
    /// Services whose accounts users can sign in with
    pub oauth_providers: Vec<Provider>,
    /// Secret maps for the memorisation check; only workers need them
    pub secret_maps_dir: Option<PathBuf>,
    /// Where the runner listens. Without it, workers start solver processes
    /// themselves, which is meant for development.
    pub runner_socket: Option<PathBuf>,
}

/// Room for the JSON part of a solver upload. The largest benchmark map
/// (orz900d, ~1M tiles) takes about 2 MB.
const MAX_REQUEST_JSON_BYTES: usize = 4 * 1024 * 1024;

pub fn solver_timeout_secs() -> anyhow::Result<u64> {
    let secs = env::var("SOLVER_TIMEOUT_SECS");
    Ok(secs.unwrap_or_else(|_| "30".to_string()).parse()?)
}

impl Config {
    pub fn max_wasm_bytes(&self) -> usize {
        self.max_wasm_size_mb * 1024 * 1024
    }

    /// Body limit for the upload endpoints: the WASM file plus its JSON part.
    pub fn max_upload_bytes(&self) -> usize {
        self.max_wasm_bytes() + MAX_REQUEST_JSON_BYTES
    }

    pub fn from_env() -> anyhow::Result<Self> {
        Self::load(env::var("DATABASE_URL")?)
    }

    /// For testing solvers locally, from any directory of the repository.
    pub fn without_database() -> anyhow::Result<Self> {
        let mut config = Self::load(String::new())?;
        if env::var_os("MAPS_DIR").is_none() {
            config.maps_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map").into();
        }
        Ok(config)
    }

    fn load(database_url: String) -> anyhow::Result<Self> {
        let site_url = env::var("SITE_URL").ok().filter(|url| !url.is_empty());
        let site_url = site_url.unwrap_or_else(|| "http://localhost:5173".to_string());
        let site_url = site_url.trim_end_matches('/').to_string();
        Ok(Self {
            database_url,
            server_host: env::var("SERVER_HOST").unwrap_or_else(|_| "0.0.0.0".to_string()),
            server_port: env::var("SERVER_PORT")
                .unwrap_or_else(|_| "3000".to_string())
                .parse()?,
            cors_allowed_origins: env::var("CORS_ALLOWED_ORIGINS")
                .unwrap_or_else(|_| "http://localhost:5173".to_string())
                .split(',')
                .map(|origin| origin.trim().to_string())
                .collect(),
            max_wasm_size_mb: env::var("MAX_WASM_SIZE_MB")
                .unwrap_or_else(|_| "10".to_string())
                .parse()?,
            submissions_per_day: env::var("SUBMISSIONS_PER_DAY")
                .unwrap_or_else(|_| "5".to_string())
                .parse()?,
            unlimited_users: env::var("UNLIMITED_USERS")
                .unwrap_or_default()
                .split(',')
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
                .collect(),
            solver_timeout_secs: solver_timeout_secs()?,
            solver_instruction_limit: env::var("SOLVER_INSTRUCTION_LIMIT")
                .unwrap_or_else(|_| "30000000000".to_string())
                .parse()?,
            solver_memory_mb: env::var("SOLVER_MEMORY_MB")
                .unwrap_or_else(|_| "512".to_string())
                .parse()?,
            maps_dir: env::var("MAPS_DIR")
                .unwrap_or_else(|_| "../maps/mapf-map".to_string())
                .into(),
            oauth_providers: oauth::from_env(&site_url),
            mailer: Mailer::from_env(&site_url)?,
            site_url,
            secret_maps_dir: env::var_os("SECRET_MAPS_DIR").map(PathBuf::from),
            runner_socket: env::var_os("RUNNER_SOCKET").map(PathBuf::from),
        })
    }
}
