//! Works through queued solver jobs, one at a time. Solvers themselves execute in
//! a runner (`runner.rs`); this process (`mapf-server worker`) hands them out and
//! checks the answers. Start more workers to run more jobs in parallel.

use std::{path::Path, time::Duration};

use crate::{
    api::solver::{ExecutionStats, VerifyRequest, VerifyResponse},
    benchmark::{self, Problem},
    bounds::{self, Bound},
    config::Config,
    db::{Database, Job, LevelResult},
    runner,
    scoring::{self, LevelScore},
    secret::{self, Manifest, Sample, SecretMap},
    suites::{Ladder, SubmissionJob},
    validation,
};

const IDLE_POLL: Duration = Duration::from_millis(500);
const HEARTBEAT: Duration = Duration::from_secs(5);

/// A job is retried once if its worker dies, then blamed for the crash.
const MAX_ATTEMPTS: i32 = 2;

/// Time allowed per run on top of the solver timeout, to compile and validate.
/// More than `runner::execute` can take, so this is only a safety net.
const RUN_OVERHEAD: Duration = Duration::from_secs(300);

/// Agents times timesteps that will be validated. The largest benchmark
/// scenario (7070 agents on orz900d) needs roughly 20 million.
const MAX_AGENT_STEPS: usize = 100_000_000;

/// Larger solutions are scored but not sent back to the client.
const MAX_RETURNED_STEPS: usize = 500_000;

/// The same for ranked solvers, whose solutions are stored as one character per step.
const MAX_STORED_STEPS: usize = 2_000_000;

/// Solutions that cost more than this many times the best known bound are not stored
/// either, so that nobody fills the disk. Even simple solvers need about twice as much.
const MAX_STORED_COST: i64 = 3;

pub async fn run(config: Config, db: Database) -> anyhow::Result<()> {
    runner::wait_until_ready(&config).await;
    tracing::info!("Worker started");
    // Compose mounts an empty folder if no secret maps have been generated
    let secret = match &config.secret_maps_dir {
        Some(dir) if dir.join(secret::MANIFEST).exists() => Some(Manifest::load(dir)?),
        _ => None,
    };
    if secret.is_none() {
        tracing::warn!("No secret maps: submissions are not checked for memorised answers");
    }
    // Alternate, so neither kind of job can starve the other
    let mut prefer_submissions = true;
    loop {
        prefer_submissions = !prefer_submissions;
        match run_next(&config, &db, secret.as_ref(), prefer_submissions).await {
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
    SecretCheck(Vec<SecretMap>),
}

enum Output {
    Verify(VerifyResponse),
    Levels(Vec<LevelResult>),
    Secret(Vec<Sample>),
}

impl Work {
    fn parse(secret: Option<&Manifest>, job: &Job) -> anyhow::Result<Self> {
        if job.submission_id.is_none() {
            return Ok(Work::Verify(job.request.clone()));
        }
        Ok(match serde_json::from_str(&job.request)? {
            SubmissionJob::Ladder(ladder) => Work::Ladder(ladder),
            SubmissionJob::SecretCheck { public_maps } => {
                Work::SecretCheck(secret.map_or(Vec::new(), |m| m.twins_of(&public_maps)))
            }
        })
    }

    fn max_runs(&self) -> usize {
        match self {
            Work::Verify(_) => 1,
            Work::Ladder(ladder) => ladder.agent_counts.len(),
            Work::SecretCheck(maps) => maps.iter().map(|m| m.agent_counts.len()).sum(),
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
            Work::SecretCheck(maps) => {
                let mut samples = Vec::new();
                for map in maps {
                    let dir = config
                        .secret_maps_dir
                        .as_deref()
                        .unwrap_or(&config.maps_dir);
                    let results = climb(config, wasm, dir, &secret_ladder(map)).await;
                    samples.extend(results.into_iter().map(|r| secret_sample(map, r)));
                }
                Output::Secret(samples)
            }
        }
    }

    /// Output for a job that couldn't be run to the end.
    fn failed(&self, error: &str) -> Output {
        match self {
            Work::Verify(_) => Output::Verify(failure(error)),
            Work::Ladder(ladder) => Output::Levels(all_failed(ladder, error)),
            Work::SecretCheck(maps) => Output::Secret(
                maps.iter()
                    .flat_map(|map| {
                        let results = all_failed(&secret_ladder(map), error);
                        results.into_iter().map(|r| secret_sample(map, r))
                    })
                    .collect(),
            ),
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

fn secret_ladder(map: &SecretMap) -> Ladder {
    Ladder {
        map_name: map.map_name.clone(),
        scenario_id: map.scenario_id.clone(),
        agent_counts: map.agent_counts.clone(),
    }
}

/// Keep only the numbers. In particular the error message is dropped, because a
/// solver could use it to tell its author what the secret map looks like.
fn secret_sample(map: &SecretMap, result: LevelResult) -> Sample {
    Sample {
        twin_map: map.twin_map.clone(),
        num_agents: result.num_agents,
        valid: result.valid,
        cost: result.cost,
        lower_bound: result.lower_bound,
        instruction_count: result.instruction_count,
    }
}

/// Run one job. Returns false if the queue is empty.
async fn run_next(
    config: &Config,
    db: &Database,
    secret: Option<&Manifest>,
    prefer_submissions: bool,
) -> anyhow::Result<bool> {
    let Some(job) = db.claim_job(prefer_submissions).await? else {
        db.delete_old_jobs().await?;
        return Ok(false);
    };
    tracing::info!("Running job {} (attempt {})", job.id, job.attempts);
    let work = Work::parse(secret, &job)?;

    if job.attempts > MAX_ATTEMPTS {
        finish(db, secret, &job, work.failed("Solver crashed the worker")).await?;
        return Ok(true);
    }

    // Validating is CPU-bound, so it gets its own thread and this one stays free
    // to send heartbeats.
    let handle = tokio::runtime::Handle::current();
    let (task_config, task_work, wasm) = (config.clone(), work.clone(), job.wasm.clone());
    let mut task =
        tokio::task::spawn_blocking(move || handle.block_on(task_work.run(&task_config, &wasm)));

    let run_limit = Duration::from_secs(config.solver_timeout_secs) + RUN_OVERHEAD;
    // There is nothing to run for the check if there are no secret maps
    let deadline = tokio::time::sleep(run_limit * work.max_runs().max(1) as u32);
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
                finish(db, secret, &job, work.failed("Job took too long")).await?;
                tracing::error!("Job {} is stuck, restarting worker", job.id);
                std::process::exit(1);
            }
        }
    };

    finish(db, secret, &job, output).await?;
    Ok(true)
}

async fn finish(
    db: &Database,
    secret: Option<&Manifest>,
    job: &Job,
    output: Output,
) -> anyhow::Result<()> {
    let limits = secret.map(|m| &m.limits);
    let recorded = match output {
        Output::Verify(response) => {
            let response = serde_json::to_string(&response)?;
            db.finish_job(job, Some(&response), &[], &[], limits)
                .await?
        }
        Output::Levels(levels) => db.finish_job(job, None, &levels, &[], limits).await?,
        Output::Secret(levels) => db.finish_job(job, None, &[], &levels, limits).await?,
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
        let (response, lower_bound) = match failed_at {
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
        let simple = lower_bound.map(|cost| Bound {
            cost,
            reachable: false,
        });
        let best = bounds::find(&ladder.scenario_id, num_agents).or(simple);
        let too_long = best.is_some_and(|best| {
            (response.stats.cost).is_some_and(|cost| cost > MAX_STORED_COST * best.cost)
        });
        let moves = (response.solution.as_ref())
            .filter(|_| response.valid && !too_long)
            .filter(|solution| solution.step_count() <= MAX_STORED_STEPS)
            .map(|solution| validation::moves(&solution.paths));
        if response.valid && response.stats.cost < best.map(|best| best.cost) {
            tracing::error!(
                "bounds.tsv is wrong for {} with {num_agents} agents",
                ladder.scenario_id
            );
        }
        results.push(LevelResult {
            score: level_score(&response, best),
            lower_bound,
            moves,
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
) -> anyhow::Result<(VerifyResponse, Option<i64>)> {
    let (map, scenario) = (&ladder.map_name, &ladder.scenario_id);
    let problem = benchmark::load(maps_dir, map, scenario, num_agents).await?;
    let response = evaluate(config, wasm, &problem).await?;
    let lower_bound = response
        .valid
        .then(|| scoring::lower_bound(&problem))
        .flatten();
    Ok((response, lower_bound))
}

async fn verify(config: &Config, wasm: &[u8], request: &str) -> anyhow::Result<VerifyResponse> {
    let request = serde_json::from_str::<VerifyRequest>(request)?;
    let (problem, best) = request.load(&config.maps_dir).await?;
    let mut response = evaluate(config, wasm, &problem).await?;
    if response.valid {
        let simple = || {
            scoring::lower_bound(&problem).map(|cost| Bound {
                cost,
                reachable: false,
            })
        };
        response.score = Some(level_score(&response, best.or_else(simple)));
    }
    response.solution = (response.solution).filter(|s| s.step_count() <= MAX_RETURNED_STEPS);
    Ok(response)
}

fn level_score(response: &VerifyResponse, best: Option<Bound>) -> LevelScore {
    match (response.stats.cost, response.stats.instruction_count, best) {
        (Some(cost), Some(instructions), Some(best)) if response.valid => {
            LevelScore::new(cost, instructions, best)
        }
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
        lower_bound: None,
        moves: None,
    }
}

fn failure(error: &str) -> VerifyResponse {
    VerifyResponse {
        valid: false,
        solution: None,
        validation_errors: vec![],
        stats: ExecutionStats::default(),
        score: None,
        error: Some(error.to_string()),
    }
}

/// Run a solver on its problem, then validate and score the result.
async fn evaluate(
    config: &Config,
    wasm: &[u8],
    problem: &Problem,
) -> anyhow::Result<VerifyResponse> {
    let Problem { map, starts, goals } = problem;

    let result = runner::execute(config, wasm, problem).await?;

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

    Ok(VerifyResponse {
        valid: validation.valid,
        solution: Some(solution),
        validation_errors: validation.errors,
        stats,
        score: None,
        error: None,
    })
}
