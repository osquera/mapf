use chrono::{DateTime, Utc};
use sqlx::{postgres::PgPoolOptions, PgPool};
use uuid::Uuid;

use crate::{
    scoring::LevelScore,
    suites::{self, Suite},
};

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
#[derive(sqlx::FromRow)]
pub struct Job {
    pub id: Uuid,
    pub submission_id: Option<Uuid>,
    pub wasm: Vec<u8>,
    /// A `VerifyRequest`, or a `Ladder` if this is part of a submission
    pub request: String,
    pub attempts: i32,
}

#[derive(Debug, sqlx::FromRow)]
pub struct Submission {
    pub solver_name: String,
    pub suite: String,
    pub completed_at: Option<DateTime<Utc>>,
}

/// What to rank by; the other metrics break ties.
#[derive(Debug, Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    /// Cost, optimality and speed combined, see `scoring.rs`
    #[default]
    Score,
    /// Fewest actions (sum of costs)
    Cost,
    /// Fewest instructions executed
    Speed,
}

#[derive(Debug, sqlx::FromRow)]
pub struct JobStatus {
    pub status: String,
    pub result: Option<String>,
    pub jobs_ahead: i64,
}

/// Outcome of one level of a submission.
#[derive(Debug, sqlx::FromRow, serde::Serialize)]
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
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub score: LevelScore,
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

    /// Record a submission and queue one job per ladder of its suite.
    pub async fn queue_submission(
        &self,
        user_id: Uuid,
        solver_name: &str,
        suite: &str,
        wasm_hash: &str,
        wasm: &[u8],
        jobs: &[String],
    ) -> Result<Uuid, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let submission_id: Uuid = sqlx::query_scalar(
            "INSERT INTO solver_submissions (user_id, solver_name, suite, wasm_hash, wasm)
             VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(user_id)
        .bind(solver_name)
        .bind(suite)
        .bind(wasm_hash)
        .bind(wasm)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO jobs (submission_id, request) SELECT $1, UNNEST($2::text[])")
            .bind(submission_id)
            .bind(jobs)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(submission_id)
    }

    pub async fn get_submission(&self, id: Uuid) -> Result<Option<Submission>, sqlx::Error> {
        sqlx::query_as::<_, Submission>(
            "SELECT solver_name, suite, completed_at FROM solver_submissions WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn get_submission_results(&self, id: Uuid) -> Result<Vec<LevelResult>, sqlx::Error> {
        sqlx::query_as::<_, LevelResult>(
            "SELECT * FROM verification_results WHERE submission_id = $1
             ORDER BY map_name, scenario_id, num_agents",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await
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

    /// Status of a verify job. `jobs_ahead` counts older verify jobs only, since
    /// workers alternate between those and submissions.
    pub async fn get_job_status(&self, id: Uuid) -> Result<Option<JobStatus>, sqlx::Error> {
        sqlx::query_as::<_, JobStatus>(
            "SELECT status, result,
                CASE WHEN status = 'queued' THEN (
                    SELECT COUNT(*) FROM jobs o
                    WHERE o.status <> 'done' AND o.submission_id IS NULL
                      AND o.created_at < j.created_at
                ) ELSE 0 END AS jobs_ahead
             FROM jobs j WHERE id = $1 AND submission_id IS NULL",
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

    /// Store a verify job's response, or the results of a submission's job.
    /// Returns false, storing nothing, if another worker has taken the job over.
    pub async fn finish_job(
        &self,
        job: &Job,
        response: Option<&str>,
        levels: &[LevelResult],
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;

        // Jobs of a submission finish one at a time, so the last one knows it is
        if let Some(submission_id) = job.submission_id {
            sqlx::query("SELECT 1 FROM solver_submissions WHERE id = $1 FOR UPDATE")
                .bind(submission_id)
                .execute(&mut *tx)
                .await?;
        }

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

        for level in levels {
            sqlx::query(
                "INSERT INTO verification_results
                 (submission_id, map_name, scenario_id, num_agents, valid, cost, makespan,
                  instruction_count, execution_time_ms, error_message, score, cost_score,
                  speed_score, optimal)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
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
            .bind(level.score.score)
            .bind(level.score.cost_score)
            .bind(level.score.speed_score)
            .bind(level.score.optimal)
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query(
            "UPDATE solver_submissions SET completed_at = NOW(), wasm = NULL
             WHERE id = $1 AND NOT EXISTS (
                SELECT 1 FROM jobs WHERE submission_id = $1 AND status <> 'done'
             )",
        )
        .bind(job.submission_id)
        .execute(&mut *tx)
        .await?;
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

    /// Rank solvers over all levels of a suite, each with its best submission.
    ///
    /// Every score is the average over all levels, where unsolved ones count as 0.
    pub async fn get_suite_leaderboard(
        &self,
        suite: &Suite,
        sort: SortBy,
        limit: i64,
    ) -> Result<Vec<SuiteEntry>, sqlx::Error> {
        let order = match sort {
            SortBy::Score => "score DESC, cost_score DESC, speed_score DESC",
            SortBy::Cost => "cost_score DESC, speed_score DESC",
            SortBy::Speed => "speed_score DESC, cost_score DESC",
        };
        sqlx::query_as::<_, SuiteEntry>(&format!(
            "WITH scores AS (
                SELECT submission_id, COUNT(*) AS solved,
                    COUNT(*) FILTER (WHERE optimal) AS optimal,
                    SUM(score) / $2 AS score,
                    SUM(cost_score) / $2 AS cost_score,
                    SUM(speed_score) / $2 AS speed_score
                FROM verification_results
                WHERE valid AND map_name = ANY($1)
                GROUP BY submission_id
            ), entries AS (
                SELECT s.id AS submission_id, s.user_id, u.username, s.solver_name,
                    s.submitted_at,
                    COALESCE(solved, 0) AS solved,
                    COALESCE(optimal, 0) AS optimal,
                    COALESCE(score, 0) AS score,
                    COALESCE(cost_score, 0) AS cost_score,
                    COALESCE(speed_score, 0) AS speed_score
                FROM solver_submissions s
                JOIN users u ON u.id = s.user_id
                LEFT JOIN scores ON scores.submission_id = s.id
                WHERE s.completed_at IS NOT NULL AND s.suite IN ($3, $4)
            ), best_entries AS (
                SELECT DISTINCT ON (user_id, solver_name) * FROM entries
                ORDER BY user_id, solver_name, {order}, submitted_at
            )
            SELECT * FROM best_entries ORDER BY {order}, submitted_at LIMIT $5"
        ))
        .bind(suite.map_names())
        .bind(suite.level_count() as f64)
        .bind(suite.name)
        .bind(suites::ALL)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
    }

    /// Rank solvers on one level, each with its best run.
    pub async fn get_level_leaderboard(
        &self,
        map_name: &str,
        scenario_id: &str,
        num_agents: i32,
        sort: SortBy,
        limit: i64,
    ) -> Result<Vec<LevelEntry>, sqlx::Error> {
        let order = match sort {
            SortBy::Score => "score DESC, cost, instruction_count",
            SortBy::Cost => "cost, instruction_count",
            SortBy::Speed => "instruction_count, cost",
        };
        sqlx::query_as::<_, LevelEntry>(&format!(
            "WITH entries AS (
                SELECT DISTINCT ON (s.user_id, s.solver_name)
                    r.submission_id, u.username, s.solver_name, s.submitted_at,
                    r.score, r.optimal, r.cost, r.makespan, r.instruction_count
                FROM verification_results r
                JOIN solver_submissions s ON s.id = r.submission_id
                JOIN users u ON u.id = s.user_id
                WHERE r.valid AND s.completed_at IS NOT NULL
                  AND r.map_name = $1 AND r.scenario_id = $2 AND r.num_agents = $3
                ORDER BY s.user_id, s.solver_name, {order}, s.submitted_at
            )
            SELECT * FROM entries ORDER BY {order}, submitted_at LIMIT $4"
        ))
        .bind(map_name)
        .bind(scenario_id)
        .bind(num_agents)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
    }
}

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct SuiteEntry {
    pub submission_id: Uuid,
    pub username: String,
    pub solver_name: String,
    pub solved: i64,
    /// Levels solved with a cost known to be the lowest possible
    pub optimal: i64,
    pub score: f64,
    pub cost_score: f64,
    pub speed_score: f64,
    pub submitted_at: DateTime<Utc>,
}

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct LevelEntry {
    pub submission_id: Uuid,
    pub username: String,
    pub solver_name: String,
    pub score: f64,
    pub optimal: Option<bool>,
    pub cost: i64,
    pub makespan: i64,
    pub instruction_count: i64,
    pub submitted_at: DateTime<Utc>,
}
