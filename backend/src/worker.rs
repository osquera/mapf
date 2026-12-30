//! Runs queued solver jobs, one at a time. In production this is a process of its
//! own (`mapf-server worker`), so solvers can't slow down or crash the web server.
//! Start more workers to run more jobs in parallel.

use std::time::Duration;

use crate::{
    api::solver::{ExecutionStats, Level, VerifyRequest, VerifyResponse},
    benchmark::{self, Problem},
    config::Config,
    db::{Database, Job, LevelResult},
    executor::WasmExecutor,
    validation,
};

const IDLE_POLL: Duration = Duration::from_millis(500);
const HEARTBEAT: Duration = Duration::from_secs(5);

/// A job is retried once if its worker dies, then blamed for the crash.
const MAX_ATTEMPTS: i32 = 2;

/// Time allowed per run on top of the solver timeout, to compile and validate.
const RUN_OVERHEAD: Duration = Duration::from_secs(300);

/// Agents times timesteps that will be validated. The largest benchmark
/// scenario (7070 agents on orz900d) needs roughly 20 million.
const MAX_AGENT_STEPS: usize = 100_000_000;

/// Larger solutions are scored but not sent back to the client.
const MAX_RETURNED_STEPS: usize = 500_000;

const MAX_ERROR_CHARS: usize = 1000;

pub async fn run(config: Config, db: Database) -> anyhow::Result<()> {
    tracing::info!("Worker started");
    // Alternate, so neither kind of job can starve the other
    let mut prefer_submissions = true;
    loop {
        prefer_submissions = !prefer_submissions;
        match run_next(&config, &db, prefer_submissions).await {
            Ok(true) => {}
            Ok(false) => tokio::time::sleep(IDLE_POLL).await,
            Err(e) => {
                tracing::error!("Worker error: {:#}", e);
                tokio::time::sleep(HEARTBEAT).await;
            }
        }
    }
}

/// Run one job. Returns false if the queue is empty.
async fn run_next(
    config: &Config,
    db: &Database,
    prefer_submissions: bool,
) -> anyhow::Result<bool> {
    let Some(job) = db.claim_job(prefer_submissions).await? else {
        db.delete_old_jobs().await?;
        return Ok(false);
    };
    tracing::info!("Running job {} (attempt {})", job.id, job.attempts);

    if job.attempts > MAX_ATTEMPTS {
        finish(db, &job, failure("Solver crashed the worker")).await?;
        return Ok(true);
    }

    // Compiling and validating are CPU-bound, so the job gets its own thread and
    // this one stays free to send heartbeats.
    let handle = tokio::runtime::Handle::current();
    let (task_config, task_job) = (config.clone(), job.clone());
    let mut task = tokio::task::spawn_blocking(move || {
        handle.block_on(run_job(&task_config, &task_job))
    });

    let deadline = tokio::time::sleep(Duration::from_secs(config.solver_timeout_secs) + RUN_OVERHEAD);
    tokio::pin!(deadline);
    let mut heartbeat = tokio::time::interval(HEARTBEAT);

    let response = loop {
        tokio::select! {
            result = &mut task => break match result {
                Ok(response) => response.unwrap_or_else(|e| failure(&format!("{:#}", e))),
                Err(e) => {
                    tracing::error!("Job {} panicked: {}", job.id, e);
                    failure("Internal error while running the solver")
                }
            },
            _ = heartbeat.tick() => {
                if let Err(e) = db.heartbeat_job(&job).await {
                    tracing::warn!("Heartbeat for job {} failed: {}", job.id, e);
                }
            }
            _ = &mut deadline => {
                // The thread can't be cancelled, so restart to get rid of it
                finish(db, &job, failure("Job took too long")).await?;
                tracing::error!("Job {} is stuck, restarting worker", job.id);
                std::process::exit(1);
            }
        }
    };

    finish(db, &job, response).await?;
    Ok(true)
}

async fn run_job(config: &Config, job: &Job) -> anyhow::Result<VerifyResponse> {
    let problem = if job.submission_id.is_some() {
        let level: Level = serde_json::from_str(&job.request)?;
        benchmark::load(
            &config.maps_dir,
            &level.map_name,
            &level.scenario_id,
            level.num_agents,
        )
        .await?
    } else {
        serde_json::from_str::<VerifyRequest>(&job.request)?.into_problem()?
    };
    evaluate(config, &job.wasm, &problem).await
}

async fn finish(db: &Database, job: &Job, response: VerifyResponse) -> anyhow::Result<()> {
    let level = match job.submission_id {
        Some(_) => Some(level_result(serde_json::from_str(&job.request)?, &response)),
        None => None,
    };
    let response = serde_json::to_string(&response)?;
    if db.finish_job(job, &response, level.as_ref()).await? {
        tracing::info!("Job {} done", job.id);
    } else {
        tracing::warn!("Job {} was taken over by another worker", job.id);
    }
    Ok(())
}

fn level_result(level: Level, response: &VerifyResponse) -> LevelResult {
    LevelResult {
        map_name: level.map_name,
        scenario_id: level.scenario_id,
        num_agents: level.num_agents as i32,
        valid: response.valid,
        cost: response.stats.cost,
        makespan: response.stats.makespan,
        instruction_count: response.stats.instruction_count.map(|c| c as i64),
        execution_time_ms: response.stats.execution_time_ms as i64,
        error_message: response.error_summary(),
    }
}

/// The error can come from the solver, so it is shortened, and null characters
/// are removed because Postgres can't store them.
fn failure(error: &str) -> VerifyResponse {
    let error = error.chars().filter(|&c| c != '\0');
    VerifyResponse {
        valid: false,
        solution: None,
        validation_errors: vec![],
        stats: ExecutionStats::default(),
        error: Some(error.take(MAX_ERROR_CHARS).collect()),
    }
}

/// Run a solver on its problem, then validate and score the result.
async fn evaluate(
    config: &Config,
    wasm: &[u8],
    problem: &Problem,
) -> anyhow::Result<VerifyResponse> {
    let Problem { map, starts, goals } = problem;

    let executor = WasmExecutor::new(
        config.solver_timeout_secs,
        config.solver_instruction_limit,
        config.solver_memory_mb,
    )
    .map_err(|e| anyhow::anyhow!("Failed to create executor: {:#}", e))?;
    let result = executor
        .execute(wasm, map, starts, goals)
        .await
        .map_err(|e| anyhow::anyhow!("Execution failed: {:#}", e))?;

    let mut stats = ExecutionStats {
        instruction_count: result.stats.instruction_count,
        execution_time_ms: result.stats.execution_time_ms,
        cost: None,
        makespan: None,
    };
    let Some(solution) = result.solution else {
        let error = result.error.unwrap_or_else(|| "Solver failed".to_string());
        return Ok(VerifyResponse {
            stats,
            ..failure(&error)
        });
    };

    let longest = solution.paths.iter().map(|p| p.steps.len()).max();
    if longest.unwrap_or(0).saturating_mul(solution.paths.len()) > MAX_AGENT_STEPS {
        return Ok(VerifyResponse {
            stats,
            ..failure("Solution is too long to validate")
        });
    }

    let validation = validation::validate_solution(&solution, map, starts, goals);
    if validation.valid {
        stats.cost = Some(validation::sum_of_costs(&solution.paths));
        stats.makespan = Some(validation::makespan(&solution.paths));
    }

    let steps: usize = solution.paths.iter().map(|p| p.steps.len()).sum();
    Ok(VerifyResponse {
        valid: validation.valid,
        solution: (steps <= MAX_RETURNED_STEPS).then_some(solution),
        validation_errors: validation.errors,
        stats,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_up_solver_errors() {
        let error = failure(&format!("a\0b{}", "é".repeat(5000))).error.unwrap();
        assert!(error.starts_with("abé"));
        assert_eq!(error.chars().count(), MAX_ERROR_CHARS);
    }
}
