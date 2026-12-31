use std::{env, path::PathBuf};

use crate::oauth::{self, Provider};

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub server_host: String,
    pub server_port: u16,
    pub cors_allowed_origins: Vec<String>,
    pub max_wasm_size_mb: usize,
    pub solver_timeout_secs: u64,
    pub solver_instruction_limit: u64,
    pub solver_memory_mb: usize,
    /// Directory with the MovingAI `.map` files and their `scen-even/` scenarios
    pub maps_dir: PathBuf,
    /// Services whose accounts users can link
    pub oauth_providers: Vec<Provider>,
    /// Secret maps for the memorisation check; only workers need them
    pub secret_maps_dir: Option<PathBuf>,
}

/// Room for the JSON part of a solver upload. The largest benchmark map
/// (orz900d, ~1M tiles) takes about 2 MB.
const MAX_REQUEST_JSON_BYTES: usize = 4 * 1024 * 1024;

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
            solver_timeout_secs: env::var("SOLVER_TIMEOUT_SECS")
                .unwrap_or_else(|_| "30".to_string())
                .parse()?,
            solver_instruction_limit: env::var("SOLVER_INSTRUCTION_LIMIT")
                .unwrap_or_else(|_| "10000000000".to_string())
                .parse()?,
            solver_memory_mb: env::var("SOLVER_MEMORY_MB")
                .unwrap_or_else(|_| "512".to_string())
                .parse()?,
            maps_dir: env::var("MAPS_DIR")
                .unwrap_or_else(|_| "../maps/mapf-map".to_string())
                .into(),
            oauth_providers: oauth::from_env(),
            secret_maps_dir: env::var_os("SECRET_MAPS_DIR").map(PathBuf::from),
        })
    }
}
