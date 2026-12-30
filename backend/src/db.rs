use chrono::{DateTime, Utc};
use sqlx::{postgres::PgPoolOptions, PgPool};
use uuid::Uuid;

#[derive(Clone)]
pub struct Database {
    pool: PgPool,
}

impl Database {
    pub async fn connect(database_url: &str) -> anyhow::Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;

        Ok(Self { pool })
    }

    pub async fn migrate(&self) -> anyhow::Result<()> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;
        Ok(())
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

// Database models

#[derive(Debug, sqlx::FromRow)]
pub struct User {
    pub id: Uuid,
    pub username: String,
    pub email: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct ApiKey {
    pub id: Uuid,
    pub user_id: Uuid,
    pub key_hash: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked: bool,
}

/// A claimed job. `attempts` identifies the claim, so a worker that lost its job
/// can't overwrite the result of the one that took over.
#[derive(Clone, sqlx::FromRow)]
pub struct Job {
    pub id: Uuid,
    pub submission_id: Option<Uuid>,
    pub wasm: Vec<u8>,
    /// A `VerifyRequest`, or a `Level` if this belongs to a submission
    pub request: String,
    pub attempts: i32,
}

#[derive(Debug, sqlx::FromRow)]
pub struct JobStatus {
    pub status: String,
    pub result: Option<String>,
    pub jobs_ahead: i64,
}

/// Outcome of a submission's level.
pub struct LevelResult {
    pub map_name: String,
    pub scenario_id: String,
    pub num_agents: i32,
    pub valid: bool,
    pub cost: Option<i64>,
    pub makespan: Option<i64>,
    pub instruction_count: Option<i64>,
    pub execution_time_ms: i64,
    pub error_message: Option<String>,
}

// Repository functions

impl Database {
    // User operations
    pub async fn create_user(
        &self,
        username: &str,
        email: &str,
    ) -> Result<User, sqlx::Error> {
        sqlx::query_as::<_, User>(
            "INSERT INTO users (username, email) VALUES ($1, $2) RETURNING *",
        )
        .bind(username)
        .bind(email)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn get_user_by_username(&self, username: &str) -> Result<Option<User>, sqlx::Error> {
        sqlx::query_as::<_, User>("SELECT * FROM users WHERE username = $1")
            .bind(username)
            .fetch_optional(&self.pool)
            .await
    }

    // API key operations
    pub async fn create_api_key(
        &self,
        user_id: Uuid,
        key_hash: &str,
        name: &str,
    ) -> Result<ApiKey, sqlx::Error> {
        sqlx::query_as::<_, ApiKey>(
            "INSERT INTO api_keys (user_id, key_hash, name) VALUES ($1, $2, $3) RETURNING *",
        )
        .bind(user_id)
        .bind(key_hash)
        .bind(name)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn get_api_key_by_hash(&self, key_hash: &str) -> Result<Option<ApiKey>, sqlx::Error> {
        sqlx::query_as::<_, ApiKey>(
            "SELECT * FROM api_keys WHERE key_hash = $1 AND revoked = false",
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn update_api_key_last_used(&self, key_id: Uuid) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE api_keys SET last_used_at = NOW() WHERE id = $1")
            .bind(key_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // Job queue operations

    pub async fn queue_verify(&self, wasm: &[u8], request: &str) -> Result<Uuid, sqlx::Error> {
        sqlx::query_scalar("INSERT INTO jobs (wasm, request) VALUES ($1, $2) RETURNING id")
            .bind(wasm)
            .bind(request)
            .fetch_one(&self.pool)
            .await
    }

    /// Record a submission and queue its job. Returns both ids.
    pub async fn queue_submission(
        &self,
        user_id: Uuid,
        solver_name: &str,
        wasm_hash: &str,
        wasm: &[u8],
        request: &str,
    ) -> Result<(Uuid, Uuid), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let submission_id: Uuid = sqlx::query_scalar(
            "INSERT INTO solver_submissions (user_id, solver_name, wasm_hash, wasm)
             VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(user_id)
        .bind(solver_name)
        .bind(wasm_hash)
        .bind(wasm)
        .fetch_one(&mut *tx)
        .await?;
        let job_id = sqlx::query_scalar(
            "INSERT INTO jobs (submission_id, request) VALUES ($1, $2) RETURNING id",
        )
        .bind(submission_id)
        .bind(request)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((submission_id, job_id))
    }

    pub async fn count_pending_verify_jobs(&self) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM jobs WHERE status <> 'done' AND submission_id IS NULL",
        )
        .fetch_one(&self.pool)
        .await
    }

    pub async fn count_pending_submissions(&self, user_id: Uuid) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            // The solver is stored until all its jobs are done
            "SELECT COUNT(*) FROM solver_submissions
             WHERE user_id = $1 AND wasm IS NOT NULL",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
    }

    /// Status of a job. `jobs_ahead` counts older jobs of the same kind only, since
    /// workers alternate between verify requests and submissions.
    pub async fn get_job_status(&self, id: Uuid) -> Result<Option<JobStatus>, sqlx::Error> {
        sqlx::query_as::<_, JobStatus>(
            "SELECT status, result,
                CASE WHEN status = 'queued' THEN (
                    SELECT COUNT(*) FROM jobs o
                    WHERE o.status <> 'done' AND o.created_at < j.created_at
                      AND (o.submission_id IS NULL) = (j.submission_id IS NULL)
                ) ELSE 0 END AS jobs_ahead
             FROM jobs j WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }

    /// Take the oldest job of the preferred kind, or else of the other kind. Also
    /// picks up jobs whose worker stopped sending heartbeats.
    pub async fn claim_job(&self, prefer_submissions: bool) -> Result<Option<Job>, sqlx::Error> {
        sqlx::query_as::<_, Job>(
            "UPDATE jobs SET status = 'running', attempts = attempts + 1, heartbeat_at = NOW()
             WHERE id = (
                SELECT id FROM jobs
                WHERE status = 'queued'
                   OR (status = 'running' AND heartbeat_at < NOW() - INTERVAL '30 seconds')
                ORDER BY (submission_id IS NULL) = $1, created_at
                LIMIT 1
                FOR UPDATE SKIP LOCKED
             )
             RETURNING id, submission_id, request, attempts,
                COALESCE(wasm, (
                    SELECT s.wasm FROM solver_submissions s WHERE s.id = jobs.submission_id
                )) AS wasm",
        )
        .bind(prefer_submissions)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn heartbeat_job(&self, job: &Job) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE jobs SET heartbeat_at = NOW()
             WHERE id = $1 AND attempts = $2 AND status = 'running'",
        )
        .bind(job.id)
        .bind(job.attempts)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Store a job's response, and its level result if it belongs to a submission.
    /// Returns false, storing nothing, if another worker has taken the job over.
    pub async fn finish_job(
        &self,
        job: &Job,
        response: &str,
        level: Option<&LevelResult>,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        let updated = sqlx::query(
            "UPDATE jobs SET status = 'done', result = $3, finished_at = NOW(),
                wasm = NULL, request = ''
             WHERE id = $1 AND attempts = $2 AND status = 'running'",
        )
        .bind(job.id)
        .bind(job.attempts)
        .bind(response)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(false);
        }

        if let Some(level) = level {
            sqlx::query(
                "INSERT INTO verification_results
                 (submission_id, map_name, scenario_id, num_agents, valid, cost, makespan,
                  instruction_count, execution_time_ms, error_message)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(job.submission_id)
            .bind(&level.map_name)
            .bind(&level.scenario_id)
            .bind(level.num_agents)
            .bind(level.valid)
            .bind(level.cost)
            .bind(level.makespan)
            .bind(level.instruction_count)
            .bind(level.execution_time_ms)
            .bind(&level.error_message)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE solver_submissions SET completed_at = NOW(), wasm = NULL WHERE id = $1",
            )
            .bind(job.submission_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Finished jobs are only kept long enough for clients to fetch the result.
    pub async fn delete_old_jobs(&self) -> Result<(), sqlx::Error> {
        sqlx::query(
            "DELETE FROM jobs WHERE status = 'done' AND finished_at < NOW() - INTERVAL '1 hour'",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_leaderboard(
        &self,
        map_name: Option<&str>,
        limit: i64,
    ) -> Result<Vec<LeaderboardEntry>, sqlx::Error> {
        let query = if let Some(map) = map_name {
            sqlx::query_as::<_, LeaderboardEntry>(
                "SELECT 
                    u.username,
                    ss.solver_name,
                    vr.map_name,
                    vr.scenario_id,
                    vr.num_agents,
                    vr.cost,
                    vr.makespan,
                    vr.instruction_count,
                    vr.execution_time_ms,
                    vr.verified_at
                FROM verification_results vr
                JOIN solver_submissions ss ON vr.submission_id = ss.id
                JOIN users u ON ss.user_id = u.id
                WHERE vr.valid = true AND vr.map_name = $1
                ORDER BY vr.cost ASC, vr.instruction_count ASC
                LIMIT $2",
            )
            .bind(map)
            .bind(limit)
        } else {
            sqlx::query_as::<_, LeaderboardEntry>(
                "SELECT 
                    u.username,
                    ss.solver_name,
                    vr.map_name,
                    vr.scenario_id,
                    vr.num_agents,
                    vr.cost,
                    vr.makespan,
                    vr.instruction_count,
                    vr.execution_time_ms,
                    vr.verified_at
                FROM verification_results vr
                JOIN solver_submissions ss ON vr.submission_id = ss.id
                JOIN users u ON ss.user_id = u.id
                WHERE vr.valid = true
                ORDER BY vr.cost ASC, vr.instruction_count ASC
                LIMIT $1",
            )
            .bind(limit)
        };

        query.fetch_all(&self.pool).await
    }
}

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct LeaderboardEntry {
    pub username: String,
    pub solver_name: String,
    pub map_name: String,
    pub scenario_id: String,
    pub num_agents: i32,
    pub cost: Option<i64>,
    pub makespan: Option<i64>,
    pub instruction_count: Option<i64>,
    pub execution_time_ms: i64,
    pub verified_at: DateTime<Utc>,
}
