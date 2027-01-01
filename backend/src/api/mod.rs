pub mod account;
pub mod auth;
pub mod jobs;
pub mod leaderboard;
pub mod solver;
pub mod submissions;

use std::{sync::Arc, time::Duration};

use crate::{config::Config, db::Database, rate_limit::RateLimit};

/// Per address and hour. Enough for a class that signs up together
const MAX_SIGN_UPS: u32 = 30;

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub db: Database,
    pub sign_ups: Arc<RateLimit>,
}

impl AppState {
    pub fn new(config: Config, db: Database) -> Self {
        let sign_ups = RateLimit::new(MAX_SIGN_UPS, Duration::from_secs(3600));
        Self {
            config,
            db,
            sign_ups: Arc::new(sign_ups),
        }
    }
}
