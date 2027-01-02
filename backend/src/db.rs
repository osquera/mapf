use chrono::{DateTime, Utc};
use sqlx::{
    postgres::{PgArguments, PgPoolOptions},
    query::QueryAs,
    types::Json,
    PgConnection, PgExecutor, PgPool, Postgres,
};
use uuid::Uuid;

use crate::auth::SESSION_DAYS;
use crate::{
    oauth::Identity,
    papers::Paper,
    scoring::LevelScore,
    secret::{self, Limits, Sample},
    suites::{self, Suite},
};

/// How many solvers per suite are stored to be run on future levels. With 8 suites
/// of up to 10 MB each, 20 take at most 1.6 GB.
const STORED_PER_SUITE: i64 = if cfg!(feature = "e2e") { 3 } else { 20 };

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
}

// Database models

/// What someone who signs in has proven: an email address, or an account at a provider.
#[derive(Debug, Default, sqlx::FromRow)]
pub struct Proof {
    pub email: Option<String>,
    pub provider: Option<String>,
    pub external_id: Option<String>,
    pub handle: Option<String>,
}

pub enum SignIn {
    /// The token is wrong, was used or is too old
    Expired,
    NewUser(Proof),
    Done,
}

#[derive(Debug, sqlx::FromRow)]
pub struct User {
    pub username: String,
    pub email: Option<String>,
    pub has_api_key: bool,
}

#[derive(Debug, sqlx::FromRow)]
pub struct ApiKey {
    pub id: Uuid,
    pub user_id: Uuid,
}

pub struct NewSubmission<'a> {
    pub user_id: Uuid,
    pub solver_name: &'a str,
    pub method: Option<&'a str>,
    pub paper: Option<Paper>,
    pub version: i32,
    pub suite: &'a str,
    pub wasm_hash: &'a str,
    pub wasm: &'a [u8],
}

/// How much each user may submit
pub struct SubmissionLimits {
    /// At most this many that haven't finished yet
    pub waiting: i64,
    pub per_day: i64,
}

pub enum QueuedSubmission {
    Queued(Uuid),
    TooManyWaiting,
    /// The daily limit was reached, and ends in this many minutes
    TooManyToday(i64),
}

/// A claimed job. `attempts` identifies the claim, so a worker that lost its job
/// can't overwrite the result of the one that took over.
#[derive(sqlx::FromRow)]
pub struct Job {
    pub id: Uuid,
    pub submission_id: Option<Uuid>,
    pub wasm: Vec<u8>,
    /// A `VerifyRequest`, or a `SubmissionJob` if this is part of a submission
    pub request: String,
    pub attempts: i32,
}

#[derive(Debug, sqlx::FromRow)]
pub struct Submission {
    pub solver_name: String,
    pub suite: String,
    pub version: i32,
    pub completed_at: Option<DateTime<Utc>>,
    pub review: Option<String>,
}

/// An account elsewhere that a user has proven to be theirs.
#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct LinkedAccount {
    pub provider: String,
    pub handle: String,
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
    /// Not sent to clients
    #[serde(skip)]
    pub lower_bound: Option<i64>,
    /// The solution, only used to store the best ones. See `validation::moves`
    #[serde(skip)]
    #[sqlx(skip)]
    pub moves: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct FlaggedSubmission {
    pub id: Uuid,
    pub username: String,
    pub solver_name: String,
    pub suite: String,
    pub review_note: Option<String>,
}

/// The start of a query on the submissions ranked in a suite, see `bind_suite`.
/// Every score is the average over all levels, where unsolved ones count as 0. It is
/// rounded because the sum depends on the order of the rows, which would make equal
/// solvers swap places from one query to the next.
const ENTRIES: &str = "scores AS (
        SELECT submission_id, COUNT(*) AS solved,
            COUNT(*) FILTER (WHERE optimal) AS optimal,
            ROUND((SUM(score) / $2)::numeric, 6)::float8 AS score,
            ROUND((SUM(cost_score) / $2)::numeric, 6)::float8 AS cost_score,
            ROUND((SUM(speed_score) / $2)::numeric, 6)::float8 AS speed_score
        FROM verification_results
        WHERE valid AND map_name = ANY($1)
          AND submission_id IN (SELECT id FROM solver_submissions WHERE version = $5)
        GROUP BY submission_id
    ), entries AS (
        SELECT s.id AS submission_id, s.user_id, u.username, u.github, u.orcid, s.solver_name,
            s.method, s.paper, s.submitted_at,
            COALESCE(solved, 0) AS solved,
            COALESCE(optimal, 0) AS optimal,
            COALESCE(score, 0) AS score,
            COALESCE(cost_score, 0) AS cost_score,
            COALESCE(speed_score, 0) AS speed_score
        FROM solver_submissions s
        JOIN profiles u ON u.id = s.user_id
        LEFT JOIN scores ON scores.submission_id = s.id
        WHERE s.completed_at IS NOT NULL AND s.suite IN ($3, $4) AND s.version = $5
          AND COALESCE(s.review = 'flagged', false) = $6
    )";

const SCORE_ORDER: &str = "score DESC, cost_score DESC, speed_score DESC";

/// Fill in the parameters of `ENTRIES`.
fn bind_suite<'q, T>(
    query: QueryAs<'q, Postgres, T, PgArguments>,
    version: i32,
    suite: &Suite,
    flagged: bool,
) -> QueryAs<'q, Postgres, T, PgArguments> {
    query
        .bind(suite.map_names())
        .bind(suite.level_count() as f64)
        .bind(suite.name)
        .bind(suites::ALL)
        .bind(version)
        .bind(flagged)
}

/// Delete the files of finished solvers, except those worth running on future
/// levels: the best of each suite, counting only the best one of each person.
async fn delete_unneeded_solvers(tx: &mut PgConnection) -> Result<(), sqlx::Error> {
    // One at a time, so that nobody decides on outdated rankings
    lock_stored_solvers(tx).await?;
    let version = open_version(&mut *tx).await?;
    let sql = format!(
        "WITH {ENTRIES}, best_entries AS (
            SELECT DISTINCT ON (user_id) * FROM entries WHERE solved > 0
            ORDER BY user_id, {SCORE_ORDER}, submitted_at
        )
        SELECT submission_id FROM best_entries
        ORDER BY {SCORE_ORDER}, submitted_at LIMIT {STORED_PER_SUITE}"
    );
    let mut keep: Vec<Uuid> = Vec::new();
    for suite in suites::list(version) {
        // Flagged ones may still be approved, but don't push out others
        for flagged in [false, true] {
            let best = bind_suite(sqlx::query_as(&sql), version, &suite, flagged);
            keep.extend(
                best.fetch_all(&mut *tx)
                    .await?
                    .into_iter()
                    .map(|(id,): (Uuid,)| id),
            );
        }
    }
    sqlx::query(
        "UPDATE solver_submissions SET wasm = NULL
         WHERE wasm IS NOT NULL AND completed_at IS NOT NULL AND id <> ALL($1)",
    )
    .bind(keep)
    .execute(tx)
    .await?;
    Ok(())
}

/// Delete all solutions but the best one of each level.
async fn delete_unneeded_solutions(tx: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query(
        // Flagged ones may still be approved, but don't replace others
        "WITH ranked AS (
            SELECT submission_id, scenario_id, num_agents, ROW_NUMBER() OVER (
                PARTITION BY s.version, scenario_id, num_agents,
                    COALESCE(s.review = 'flagged', false)
                ORDER BY r.score DESC, r.cost, r.instruction_count, s.submitted_at
            ) AS rank
            FROM level_solutions
            JOIN verification_results r USING (submission_id, scenario_id, num_agents)
            JOIN solver_submissions s ON s.id = submission_id
            WHERE s.completed_at IS NOT NULL
         )
         DELETE FROM level_solutions l USING ranked r
         WHERE r.rank > 1 AND l.submission_id = r.submission_id
           AND l.scenario_id = r.scenario_id AND l.num_agents = r.num_agents",
    )
    .execute(tx)
    .await?;
    Ok(())
}

async fn lock_stored_solvers(tx: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext('stored solvers'))")
        .execute(tx)
        .await?;
    Ok(())
}

/// The level version that solvers are submitted to.
async fn open_version(db: impl PgExecutor<'_>) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("SELECT MAX(version) FROM level_versions")
        .fetch_one(db)
        .await
}

/// Released level versions.
#[derive(Debug, serde::Serialize)]
pub struct Versions {
    /// All of them, oldest first
    pub versions: Vec<i32>,
    /// The one shown on the leaderboard
    pub ranked: i32,
    /// The one solvers are submitted to. Differs from `ranked` while the stored
    /// solvers are still being run on new levels.
    pub open: i32,
}

// Repository functions

impl Database {
    // User operations
    /// Remember what someone has proven, until the sign-in is finished.
    pub async fn start_sign_in(&self, token_hash: &str, proof: &Proof) -> Result<(), sqlx::Error> {
        // Kept for longer than they work, for `count_recent_links`
        sqlx::query("DELETE FROM sign_ins WHERE created_at < NOW() - INTERVAL '1 hour'")
            .execute(&self.pool)
            .await?;
        sqlx::query(
            "INSERT INTO sign_ins (token_hash, email, provider, external_id, handle)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(token_hash)
        .bind(&proof.email)
        .bind(&proof.provider)
        .bind(&proof.external_id)
        .bind(&proof.handle)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// How many unused links were sent to an address in the last hour.
    pub async fn count_recent_links(&self, email: &str) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM sign_ins
             WHERE LOWER(email) = LOWER($1) AND created_at > NOW() - INTERVAL '1 hour'",
        )
        .bind(email)
        .fetch_one(&self.pool)
        .await
    }

    /// Start a session for whoever has proven to be a user. New users are created if they
    /// have a username, and can otherwise use the token again. Fails if the username is
    /// taken, see the unique indexes.
    pub async fn finish_sign_in(
        &self,
        token_hash: &str,
        username: Option<&str>,
        session_hash: &str,
    ) -> Result<SignIn, sqlx::Error> {
        // Dropping it puts the token back
        let mut tx = self.pool.begin().await?;
        let proof: Option<Proof> = sqlx::query_as(
            "DELETE FROM sign_ins
             WHERE token_hash = $1 AND created_at > NOW() - INTERVAL '15 minutes'
             RETURNING email, provider, external_id, handle",
        )
        .bind(token_hash)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(proof) = proof else {
            return Ok(SignIn::Expired);
        };

        let known: Option<Uuid> = if proof.email.is_some() {
            sqlx::query_scalar("SELECT id FROM users WHERE LOWER(email) = LOWER($1)")
                .bind(&proof.email)
                .fetch_optional(&mut *tx)
                .await?
        } else {
            // GitHub users can change their name
            sqlx::query_scalar(
                "UPDATE linked_accounts SET handle = $3
                 WHERE provider = $1 AND external_id = $2 RETURNING user_id",
            )
            .bind(&proof.provider)
            .bind(&proof.external_id)
            .bind(&proof.handle)
            .fetch_optional(&mut *tx)
            .await?
        };
        let user_id = match (known, username) {
            (Some(id), _) => id,
            (None, None) => return Ok(SignIn::NewUser(proof)),
            (None, Some(username)) => {
                let id: Uuid = sqlx::query_scalar(
                    "INSERT INTO users (username, email) VALUES ($1, $2) RETURNING id",
                )
                .bind(username)
                .bind(&proof.email)
                .fetch_one(&mut *tx)
                .await?;
                if proof.provider.is_some() {
                    sqlx::query(
                        "INSERT INTO linked_accounts (user_id, provider, external_id, handle)
                         VALUES ($1, $2, $3, $4)",
                    )
                    .bind(id)
                    .bind(&proof.provider)
                    .bind(&proof.external_id)
                    .bind(&proof.handle)
                    .execute(&mut *tx)
                    .await?;
                }
                id
            }
        };

        sqlx::query("DELETE FROM sessions WHERE expires_at < NOW()")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO sessions (token_hash, user_id, expires_at)
             VALUES ($1, $2, NOW() + make_interval(days => $3))",
        )
        .bind(session_hash)
        .bind(user_id)
        .bind(SESSION_DAYS)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(SignIn::Done)
    }

    pub async fn session_user(&self, token_hash: &str) -> Result<Option<Uuid>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT user_id FROM sessions WHERE token_hash = $1 AND expires_at > NOW()",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn delete_session(&self, token_hash: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Revoke all API keys of a user and store a new one.
    pub async fn replace_api_keys(&self, user_id: Uuid, key_hash: &str) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE api_keys SET revoked = true WHERE user_id = $1")
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO api_keys (user_id, key_hash, name) VALUES ($1, $2, 'web')")
            .bind(user_id)
            .bind(key_hash)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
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

    // Linked accounts

    pub async fn get_user(&self, user_id: Uuid) -> Result<User, sqlx::Error> {
        sqlx::query_as(
            "SELECT username, email, EXISTS (
                SELECT 1 FROM api_keys WHERE user_id = users.id AND NOT revoked
             ) AS has_api_key
             FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
    }

    pub async fn linked_accounts(&self, user_id: Uuid) -> Result<Vec<LinkedAccount>, sqlx::Error> {
        sqlx::query_as(
            "SELECT provider, handle FROM linked_accounts WHERE user_id = $1 ORDER BY provider",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
    }

    /// Link an account. Fails if another user has linked it, who may have no other way to
    /// sign in.
    pub async fn link_account(
        &self,
        user_id: Uuid,
        provider: &str,
        identity: &Identity,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO linked_accounts (user_id, provider, external_id, handle)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id, provider) DO UPDATE
             SET external_id = $3, handle = $4, linked_at = NOW()",
        )
        .bind(user_id)
        .bind(provider)
        .bind(&identity.id)
        .bind(&identity.handle)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Unlink an account, unless the user couldn't sign in any more.
    pub async fn unlink_account(&self, user_id: Uuid, provider: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(
            "DELETE FROM linked_accounts WHERE user_id = $1 AND provider = $2 AND (
                EXISTS (SELECT 1 FROM users WHERE id = $1 AND email IS NOT NULL)
                OR EXISTS (SELECT 1 FROM linked_accounts WHERE user_id = $1 AND provider <> $2)
             )",
        )
        .bind(user_id)
        .bind(provider)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    // Job queue operations

    pub async fn queue_verify(&self, wasm: &[u8], request: &str) -> Result<Uuid, sqlx::Error> {
        sqlx::query_scalar("INSERT INTO jobs (wasm, request) VALUES ($1, $2) RETURNING id")
            .bind(wasm)
            .bind(request)
            .fetch_one(&self.pool)
            .await
    }

    /// Record a submission and queue one job per ladder of its suite, unless the user
    /// has reached a limit.
    pub async fn queue_submission(
        &self,
        submission: NewSubmission<'_>,
        jobs: &[String],
        limits: SubmissionLimits,
    ) -> Result<QueuedSubmission, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        // One at a time for each user, or simultaneous uploads could pass the limits
        sqlx::query("SELECT 1 FROM users WHERE id = $1 FOR UPDATE")
            .bind(submission.user_id)
            .execute(&mut *tx)
            .await?;
        let waiting: i64 = sqlx::query_scalar(
            // Those from before the job queue have no solver and never complete
            "SELECT COUNT(*) FROM solver_submissions
             WHERE user_id = $1 AND completed_at IS NULL AND wasm IS NOT NULL
               AND rerun_of IS NULL",
        )
        .bind(submission.user_id)
        .fetch_one(&mut *tx)
        .await?;
        if waiting >= limits.waiting {
            return Ok(QueuedSubmission::TooManyWaiting);
        }
        // The next one is possible when the oldest of the last `per_day` is a day old.
        // NOW() would be when we started to wait for the others, before they submitted.
        let minutes: Option<i64> = sqlx::query_scalar(
            "SELECT CEIL(EXTRACT(
                EPOCH FROM submitted_at + INTERVAL '24 hours' - CLOCK_TIMESTAMP()
             ) / 60)::bigint
             FROM solver_submissions
             WHERE user_id = $1 AND rerun_of IS NULL
               AND submitted_at > CLOCK_TIMESTAMP() - INTERVAL '24 hours'
             ORDER BY submitted_at DESC OFFSET $2 - 1 LIMIT 1",
        )
        .bind(submission.user_id)
        .bind(limits.per_day)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(minutes) = minutes {
            return Ok(QueuedSubmission::TooManyToday(minutes));
        }

        let submission_id: Uuid = sqlx::query_scalar(
            "INSERT INTO solver_submissions (user_id, solver_name, suite, wasm_hash, wasm, version, method, paper)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
        )
        .bind(submission.user_id)
        .bind(submission.solver_name)
        .bind(submission.suite)
        .bind(submission.wasm_hash)
        .bind(submission.wasm)
        .bind(submission.version)
        .bind(submission.method)
        .bind(submission.paper.map(Json))
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO jobs (submission_id, request) SELECT $1, UNNEST($2::text[])")
            .bind(submission_id)
            .bind(jobs)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(QueuedSubmission::Queued(submission_id))
    }

    pub async fn get_submission(&self, id: Uuid) -> Result<Option<Submission>, sqlx::Error> {
        sqlx::query_as::<_, Submission>(
            "SELECT solver_name, suite, version, completed_at, review FROM solver_submissions WHERE id = $1",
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

    /// The stored solution of a level, unless its submission is not on the leaderboard.
    pub async fn get_solution(
        &self,
        submission_id: Uuid,
        scenario_id: &str,
        num_agents: i32,
    ) -> Result<Option<StoredSolution>, sqlx::Error> {
        sqlx::query_as(
            "SELECT s.solver_name, u.username, r.cost, r.makespan, r.instruction_count, r.score,
                l.moves
             FROM level_solutions l
             JOIN verification_results r USING (submission_id, scenario_id, num_agents)
             JOIN solver_submissions s ON s.id = submission_id
             JOIN users u ON u.id = s.user_id
             WHERE submission_id = $1 AND scenario_id = $2 AND num_agents = $3
               AND s.completed_at IS NOT NULL AND s.review IS DISTINCT FROM 'flagged'",
        )
        .bind(submission_id)
        .bind(scenario_id)
        .bind(num_agents)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn count_pending_verify_jobs(&self) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM jobs WHERE status <> 'done' AND submission_id IS NULL",
        )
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

    /// Take the oldest job of the preferred kind, or else of the other kind. Reruns
    /// on new levels go after new submissions. Also picks up jobs whose worker
    /// stopped sending heartbeats.
    pub async fn claim_job(&self, prefer_submissions: bool) -> Result<Option<Job>, sqlx::Error> {
        sqlx::query_as::<_, Job>(
            "UPDATE jobs SET status = 'running', attempts = attempts + 1, heartbeat_at = NOW()
             WHERE id = (
                SELECT id FROM jobs
                WHERE status = 'queued'
                   OR (status = 'running' AND heartbeat_at < NOW() - INTERVAL '30 seconds')
                ORDER BY (submission_id IS NULL) = $1,
                    EXISTS (
                        SELECT 1 FROM solver_submissions s
                        WHERE s.id = submission_id AND s.rerun_of IS NOT NULL
                    ),
                    created_at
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
        secret_levels: &[Sample],
        limits: Option<&Limits>,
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
                  speed_score, optimal, lower_bound)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)",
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
            .bind(level.lower_bound)
            .execute(&mut *tx)
            .await?;

            let Some(moves) = &level.moves else {
                continue;
            };
            sqlx::query(
                // Unless there is a better one. The rest is deleted on completion
                "INSERT INTO level_solutions (submission_id, scenario_id, num_agents, moves)
                 SELECT id, $2, $3, $4 FROM solver_submissions new
                 WHERE id = $1 AND NOT EXISTS (
                    SELECT 1 FROM level_solutions
                    JOIN verification_results r USING (submission_id, scenario_id, num_agents)
                    JOIN solver_submissions s ON s.id = submission_id
                    WHERE scenario_id = $2 AND num_agents = $3 AND s.version = new.version
                      AND s.completed_at IS NOT NULL AND s.review IS DISTINCT FROM 'flagged'
                      AND r.score > $5
                 )",
            )
            .bind(job.submission_id)
            .bind(&level.scenario_id)
            .bind(level.num_agents)
            .bind(moves)
            .bind(level.score.score)
            .execute(&mut *tx)
            .await?;
        }
        for level in secret_levels {
            sqlx::query(
                "INSERT INTO secret_results
                 (submission_id, twin_map, num_agents, valid, cost, lower_bound,
                  instruction_count)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(job.submission_id)
            .bind(&level.twin_map)
            .bind(level.num_agents)
            .bind(level.valid)
            .bind(level.cost)
            .bind(level.lower_bound)
            .bind(level.instruction_count)
            .execute(&mut *tx)
            .await?;
        }

        let completed = sqlx::query(
            "UPDATE solver_submissions SET completed_at = NOW()
             WHERE id = $1 AND NOT EXISTS (
                SELECT 1 FROM jobs WHERE submission_id = $1 AND status <> 'done'
             )",
        )
        .bind(job.submission_id)
        .execute(&mut *tx)
        .await?;
        if completed.rows_affected() > 0 {
            let secret: Vec<Sample> =
                sqlx::query_as("SELECT * FROM secret_results WHERE submission_id = $1")
                    .bind(job.submission_id)
                    .fetch_all(&mut *tx)
                    .await?;
            let public: Vec<Sample> = sqlx::query_as(
                "SELECT map_name AS twin_map, num_agents, valid, cost, lower_bound,
                    instruction_count
                 FROM verification_results
                 WHERE submission_id = $1 AND map_name IN (
                    SELECT twin_map FROM secret_results WHERE submission_id = $1
                 )",
            )
            .bind(job.submission_id)
            .fetch_all(&mut *tx)
            .await?;
            if let Some(verdict) = limits.and_then(|l| secret::judge(l, &public, &secret)) {
                sqlx::query(
                    "UPDATE solver_submissions SET review = $2, review_note = $3 WHERE id = $1",
                )
                .bind(job.submission_id)
                .bind(if verdict.flagged { "flagged" } else { "passed" })
                .bind(verdict.note)
                .execute(&mut *tx)
                .await?;
            }
            delete_unneeded_solvers(&mut tx).await?;
            delete_unneeded_solutions(&mut tx).await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn list_flagged(&self) -> Result<Vec<FlaggedSubmission>, sqlx::Error> {
        sqlx::query_as(
            "SELECT s.id, u.username, s.solver_name, s.suite, s.review_note
             FROM solver_submissions s JOIN users u ON u.id = s.user_id
             WHERE s.review = 'flagged' ORDER BY s.submitted_at",
        )
        .fetch_all(&self.pool)
        .await
    }

    /// Put a flagged submission on the leaderboard. Returns false if there is no
    /// such submission.
    pub async fn approve(&self, id: Uuid) -> Result<bool, sqlx::Error> {
        let updated = sqlx::query(
            "UPDATE solver_submissions SET review = 'approved'
             WHERE id = $1 AND review = 'flagged'",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(updated.rows_affected() > 0)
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

    pub async fn versions(&self) -> Result<Versions, sqlx::Error> {
        let versions: Vec<(i32, bool)> = sqlx::query_as(
            "SELECT version, NOT EXISTS (
                SELECT 1 FROM solver_submissions s
                WHERE s.version = v.version AND s.rerun_of IS NOT NULL
                  AND s.completed_at IS NULL
             ) AS ready
             FROM level_versions v ORDER BY version",
        )
        .fetch_all(&self.pool)
        .await?;
        let newest = |only_ready: bool| {
            let mut found = versions.iter().filter(|(_, ready)| *ready || !only_ready);
            found.next_back().map_or(1, |(version, _)| *version)
        };
        Ok(Versions {
            ranked: newest(true),
            open: newest(false),
            versions: versions.iter().map(|(version, _)| *version).collect(),
        })
    }

    /// Open the newest levels for submissions and queue all stored solvers to run
    /// on them. Returns the version and the number of solvers, or `None` if it was
    /// already released.
    pub async fn release_levels(&self) -> anyhow::Result<Option<(i32, usize)>> {
        let mut tx = self.pool.begin().await?;
        lock_stored_solvers(&mut tx).await?;
        if open_version(&mut *tx).await? >= suites::LATEST {
            return Ok(None);
        }
        sqlx::query("INSERT INTO level_versions (version) VALUES ($1)")
            .bind(suites::LATEST)
            .execute(&mut *tx)
            .await?;

        // Including those that are still waiting to run on the old levels
        let stored: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, suite FROM solver_submissions WHERE wasm IS NOT NULL")
                .fetch_all(&mut *tx)
                .await?;
        let mut count = 0;
        for (id, suite) in stored {
            let Some(suite) = suites::find(suites::LATEST, &suite) else {
                continue;
            };
            sqlx::query(
                "WITH rerun AS (
                    INSERT INTO solver_submissions
                        (user_id, solver_name, suite, wasm_hash, wasm, submitted_at,
                         method, paper, version, rerun_of)
                    SELECT user_id, solver_name, suite, wasm_hash, wasm, submitted_at,
                        method, paper, $2, id
                    FROM solver_submissions WHERE id = $1
                    RETURNING id
                 )
                 INSERT INTO jobs (submission_id, request)
                 SELECT id, UNNEST($3::text[]) FROM rerun",
            )
            .bind(id)
            .bind(suites::LATEST)
            .bind(suite.jobs()?)
            .execute(&mut *tx)
            .await?;
            count += 1;
        }
        delete_unneeded_solvers(&mut tx).await?;
        tx.commit().await?;
        Ok(Some((suites::LATEST, count)))
    }

    /// Rank solvers over all levels of a suite, each with its best submission.
    pub async fn get_suite_leaderboard(
        &self,
        version: i32,
        suite: &Suite,
        sort: SortBy,
    ) -> Result<Vec<SuiteEntry>, sqlx::Error> {
        let order = match sort {
            SortBy::Score => SCORE_ORDER,
            SortBy::Cost => "cost_score DESC, speed_score DESC",
            SortBy::Speed => "speed_score DESC, cost_score DESC",
        };
        let sql = format!(
            "WITH {ENTRIES}, best_entries AS (
                SELECT DISTINCT ON (user_id, solver_name) * FROM entries
                ORDER BY user_id, solver_name, {order}, submitted_at
            )
            SELECT * FROM best_entries ORDER BY {order}, submitted_at"
        );
        bind_suite(sqlx::query_as(&sql), version, suite, false)
            .fetch_all(&self.pool)
            .await
    }

    /// Rank solvers on one level, each with its best run.
    pub async fn get_level_leaderboard(
        &self,
        version: i32,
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
                    r.submission_id, u.username, u.github, u.orcid, s.solver_name, s.method, s.paper,
                    s.submitted_at,
                    r.score, r.optimal, r.cost, r.makespan, r.instruction_count,
                    EXISTS (
                        SELECT 1 FROM level_solutions l
                        WHERE l.submission_id = r.submission_id
                          AND l.scenario_id = r.scenario_id AND l.num_agents = r.num_agents
                    ) AS has_solution
                FROM verification_results r
                JOIN solver_submissions s ON s.id = r.submission_id
                JOIN profiles u ON u.id = s.user_id
                WHERE r.valid AND s.completed_at IS NOT NULL
                  AND s.review IS DISTINCT FROM 'flagged'
                  AND r.map_name = $1 AND r.scenario_id = $2 AND r.num_agents = $3
                  AND s.version = $4
                ORDER BY s.user_id, s.solver_name, {order}, s.submitted_at
            )
            SELECT * FROM entries ORDER BY {order}, submitted_at LIMIT $5"
        ))
        .bind(map_name)
        .bind(scenario_id)
        .bind(num_agents)
        .bind(version)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
    }
}

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct SuiteEntry {
    pub submission_id: Uuid,
    pub username: String,
    /// Names of linked accounts
    pub github: Option<String>,
    pub orcid: Option<String>,
    pub solver_name: String,
    pub method: Option<String>,
    /// Linked by the author instead of choosing a method
    pub paper: Option<Json<Paper>>,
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
    pub github: Option<String>,
    pub orcid: Option<String>,
    pub solver_name: String,
    pub method: Option<String>,
    /// Linked by the author instead of choosing a method
    pub paper: Option<Json<Paper>>,
    pub score: f64,
    pub optimal: Option<bool>,
    pub cost: i64,
    pub makespan: i64,
    pub instruction_count: i64,
    /// Whether it can be replayed, see `GET /api/submissions/:id/solution`
    pub has_solution: bool,
    pub submitted_at: DateTime<Utc>,
}

#[derive(Debug, sqlx::FromRow)]
pub struct StoredSolution {
    pub solver_name: String,
    pub username: String,
    pub cost: i64,
    pub makespan: i64,
    pub instruction_count: i64,
    pub score: f64,
    /// See `validation::moves`
    pub moves: String,
}
