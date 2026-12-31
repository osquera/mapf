//! Runs queued solver jobs, one at a time. In production this is a process of its
//! own (`mapf-server worker`), so solvers can't slow down or crash the web server.
//! Start more workers to run more jobs in parallel.

use std::{path::Path, time::Duration};

use crate::{
    api::solver::{ExecutionStats, VerifyRequest, VerifyResponse},
    benchmark::{self, Problem},
    bounds::{self, Bound},
    config::Config,
    db::{Database, Job, LevelResult},
    executor::WasmExecutor,
    scoring::{self, LevelScore},
    suites::Ladder,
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

/// What a job has to run.
#[derive(Clone)]
enum Work {
    Verify(String),
    Ladder(Ladder),
}

enum Output {
    Verify(VerifyResponse),
    Levels(Vec<LevelResult>),
}

impl Work {
    fn parse(job: &Job) -> anyhow::Result<Self> {
        Ok(match job.submission_id {
            None => Work::Verify(job.request.clone()),
            Some(_) => Work::Ladder(serde_json::from_str(&job.request)?),
        })
    }

    fn max_runs(&self) -> usize {
        match self {
            Work::Verify(_) => 1,
            Work::Ladder(ladder) => ladder.agent_counts.len(),
        }
    }

    async fn run(&self, config: &Config, wasm: &[u8]) -> Output {
        match self {
            Work::Verify(request) => {
                let response = verify(config, wasm, request).await;
                Output::Verify(response.unwrap_or_else(|e| failure(&format!("{:#}", e))))
            }
            Work::Ladder(ladder) => {
                Output::Levels(climb(config, wasm, &config.maps_dir, ladder).await)
            }
        }
    }

    /// Output for a job that couldn't be run to the end.
    fn failed(&self, error: &str) -> Output {
        match self {
            Work::Verify(_) => Output::Verify(failure(error)),
            Work::Ladder(ladder) => Output::Levels(all_failed(ladder, error)),
        }
    }
}

fn all_failed(ladder: &Ladder, error: &str) -> Vec<LevelResult> {
    ladder
        .agent_counts
        .iter()
        .map(|&n| level_result(ladder, n, &failure(error)))
        .collect()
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
    let work = Work::parse(&job)?;

    if job.attempts > MAX_ATTEMPTS {
        finish(db, &job, work.failed("Solver crashed the worker")).await?;
        return Ok(true);
    }

    // Compiling and validating are CPU-bound, so the job gets its own thread and
    // this one stays free to send heartbeats.
    let handle = tokio::runtime::Handle::current();
    let (task_config, task_work, wasm) = (config.clone(), work.clone(), job.wasm.clone());
    let mut task = tokio::task::spawn_blocking(move || {
        handle.block_on(task_work.run(&task_config, &wasm))
    });

    let run_limit = Duration::from_secs(config.solver_timeout_secs) + RUN_OVERHEAD;
    let deadline = tokio::time::sleep(run_limit * work.max_runs() as u32);
    tokio::pin!(deadline);
    let mut heartbeat = tokio::time::interval(HEARTBEAT);

    let output = loop {
        tokio::select! {
            result = &mut task => break result.unwrap_or_else(|e| {
                tracing::error!("Job {} panicked: {}", job.id, e);
                work.failed("Internal error while running the solver")
            }),
            _ = heartbeat.tick() => {
                if let Err(e) = db.heartbeat_job(&job).await {
                    tracing::warn!("Heartbeat for job {} failed: {}", job.id, e);
                }
            }
            _ = &mut deadline => {
                // The thread can't be cancelled, so restart to get rid of it
                finish(db, &job, work.failed("Job took too long")).await?;
                tracing::error!("Job {} is stuck, restarting worker", job.id);
                std::process::exit(1);
            }
        }
    };

    finish(db, &job, output).await?;
    Ok(true)
}

async fn finish(db: &Database, job: &Job, output: Output) -> anyhow::Result<()> {
    let recorded = match output {
        Output::Verify(response) => {
            let response = serde_json::to_string(&response)?;
            db.finish_job(job, Some(&response), &[]).await?
        }
        Output::Levels(levels) => db.finish_job(job, None, &levels).await?,
    };
    if recorded {
        tracing::info!("Job {} done", job.id);
    } else {
        tracing::warn!("Job {} was taken over by another worker", job.id);
    }
    Ok(())
}

/// Run a solver on a ladder's levels until it fails one.
pub async fn climb(
    config: &Config,
    wasm: &[u8],
    maps_dir: &Path,
    ladder: &Ladder,
) -> Vec<LevelResult> {
    let mut results = Vec::new();
    let mut failed_at = None;
    for &num_agents in &ladder.agent_counts {
        let (response, best) = match failed_at {
            Some(n) => {
                let error = format!("Skipped after failing with {} agents", n);
                (failure(&error), None)
            }
            None => run_level(config, wasm, maps_dir, ladder, num_agents)
                .await
                .unwrap_or_else(|e| (failure(&format!("{:#}", e)), None)),
        };
        if !response.valid {
            failed_at.get_or_insert(num_agents);
        }
        results.push(LevelResult {
            score: level_score(&response, best),
            ..level_result(ladder, num_agents, &response)
        });
    }
    results
}

async fn run_level(
    config: &Config,
    wasm: &[u8],
    maps_dir: &Path,
    ladder: &Ladder,
    num_agents: usize,
) -> anyhow::Result<(VerifyResponse, Option<Bound>)> {
    let (map, scenario) = (&ladder.map_name, &ladder.scenario_id);
    let problem = benchmark::load(maps_dir, map, scenario, num_agents).await?;
    let response = evaluate(config, wasm, &problem).await?;
    if !response.valid {
        return Ok((response, None));
    }
    let simple = || Some(Bound { cost: scoring::lower_bound(&problem)?, reachable: false });
    let best = bounds::find(scenario, num_agents).or_else(simple);
    if response.stats.cost < best.map(|best| best.cost) {
        tracing::error!("bounds.tsv is wrong for {scenario} with {num_agents} agents");
    }
    Ok((response, best))
}

async fn verify(config: &Config, wasm: &[u8], request: &str) -> anyhow::Result<VerifyResponse> {
    let problem = serde_json::from_str::<VerifyRequest>(request)?.into_problem()?;
    evaluate(config, wasm, &problem).await
}

fn level_score(response: &VerifyResponse, best: Option<Bound>) -> LevelScore {
    match (response.stats.cost, response.stats.instruction_count, best) {
        (Some(cost), Some(instructions), Some(best)) => LevelScore::new(cost, instructions, best),
        _ => LevelScore::default(),
    }
}

fn level_result(ladder: &Ladder, num_agents: usize, response: &VerifyResponse) -> LevelResult {
    LevelResult {
        map_name: ladder.map_name.clone(),
        scenario_id: ladder.scenario_id.clone(),
        num_agents: num_agents as i32,
        valid: response.valid,
        cost: response.stats.cost,
        makespan: response.stats.makespan,
        instruction_count: response.stats.instruction_count.map(|c| c as i64),
        execution_time_ms: response.stats.execution_time_ms as i64,
        error_message: response.error_summary(),
        score: LevelScore::default(),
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
