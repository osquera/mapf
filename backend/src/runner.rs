//! Runs solvers away from everything worth stealing.
//!
//! The dispatcher (`worker.rs`) knows the database password and the secret maps,
//! but never runs a solver. It sends one solver and one level at a time to a
//! runner, which starts a new process (`run-one`) for it. That process locks
//! itself down (`sandbox.rs`) before it looks at the solver, and exits afterwards.
//!
//! Should a solver take over its process anyway, all it can do is send a wrong
//! answer. So the dispatcher limits the size of answers and checks every path
//! itself. Only the instruction count has to be taken on trust.

use std::{
    io::{Read, Write},
    path::Path,
    process::Stdio,
    time::Duration,
};

use anyhow::{ensure, Context};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    process::Command,
};

use crate::{
    benchmark::Problem,
    config::Config,
    executor::{SolverResult, SolverStats, WasmExecutor},
    sandbox,
    validation::{Coordinate, GridMap, Path as AgentPath, Solution},
};

/// Time allowed on top of the solver timeout, to compile and send the answer.
const OVERHEAD: Duration = Duration::from_secs(60);

/// How long to wait for a runner that is restarting.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);

/// Longest answer that is read, in steps of all agents together. The largest
/// benchmark scenario (7070 agents on orz900d) needs roughly 7 million.
const MAX_STEPS: usize = 25_000_000;
const MAX_PATHS: usize = 50_000;
const MAX_HEADER_BYTES: usize = 1024 * 1024;
const MAX_ERROR_CHARS: usize = 1000;

/// Sent as JSON, followed by the solver. Both are preceded by their length.
#[derive(Serialize, Deserialize)]
struct Request {
    map: GridMap,
    starts: Vec<Coordinate>,
    goals: Vec<Coordinate>,
    timeout_secs: u64,
    instruction_limit: u64,
    memory_mb: usize,
}

/// Sent as JSON, preceded by its length and followed by the coordinates of all
/// paths, 8 bytes each.
#[derive(Serialize, Deserialize)]
struct ResponseHeader {
    path_lengths: Option<Vec<usize>>,
    error: Option<String>,
    stats: SolverStats,
}

// ---------------------------------------------------------------- Dispatcher

/// Wait until the runner is up.
pub async fn wait_until_ready(config: &Config) {
    let Some(socket) = &config.runner_socket else {
        tracing::warn!("RUNNER_SOCKET is not set: don't accept solvers from others");
        return;
    };
    while let Err(e) = socket::connect(socket).await {
        tracing::warn!("Waiting for the runner at {}: {}", socket.display(), e);
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Run a solver on one level. The result must be treated as hostile.
pub async fn execute(
    config: &Config,
    wasm: &[u8],
    problem: &Problem,
) -> anyhow::Result<SolverResult> {
    let request = serde_json::to_vec(&Request {
        map: problem.map.clone(),
        starts: problem.starts.clone(),
        goals: problem.goals.clone(),
        timeout_secs: config.solver_timeout_secs,
        instruction_limit: config.solver_instruction_limit,
        memory_mb: config.solver_memory_mb,
    })?;
    let limit = Duration::from_secs(config.solver_timeout_secs) + OVERHEAD;

    // Once more if there was no answer, in case the runner was restarted
    for _ in 0..2 {
        let run = async {
            match &config.runner_socket {
                Some(socket) => {
                    let (reader, writer) = connect(socket).await;
                    tokio::time::timeout(limit, exchange(reader, writer, &request, wasm)).await
                }
                None => {
                    let mut child = run_one()?
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .spawn()?;
                    let writer = child.stdin.take().context("No stdin")?;
                    let reader = child.stdout.take().context("No stdout")?;
                    tokio::time::timeout(limit, exchange(reader, writer, &request, wasm)).await
                }
            }
            .context("The runner took too long")
        };
        match run.await? {
            Ok(mut result) => {
                let count = &mut result.stats.instruction_count;
                *count = count.map(|c| c.min(config.solver_instruction_limit));
                let time = &mut result.stats.execution_time_ms;
                *time = (*time).min(limit.as_millis() as u64);
                return Ok(result);
            }
            Err(e) => tracing::warn!("No valid answer from the runner: {:#}", e),
        }
    }
    anyhow::bail!("Solver crashed")
}

async fn connect(socket: &Path) -> (impl AsyncRead + Unpin, impl AsyncWrite + Unpin) {
    let start = tokio::time::Instant::now();
    loop {
        match socket::connect(socket).await {
            Ok(connection) => return connection,
            Err(e) if start.elapsed() > CONNECT_TIMEOUT => {
                // Not the solver's fault, so leave the job to be retried
                tracing::error!("Runner is unavailable, restarting worker: {}", e);
                std::process::exit(1);
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(500)).await,
        }
    }
}

async fn exchange(
    mut reader: impl AsyncRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
    request: &[u8],
    wasm: &[u8],
) -> anyhow::Result<SolverResult> {
    for part in [request, wasm] {
        writer.write_u64_le(part.len() as u64).await?;
        writer.write_all(part).await?;
    }
    writer.flush().await?;

    let length = reader.read_u64_le().await? as usize;
    ensure!(length <= MAX_HEADER_BYTES, "Header is too long");
    let mut header = vec![0; length];
    reader.read_exact(&mut header).await?;
    let header: ResponseHeader = serde_json::from_slice(&header)?;

    let solution = match &header.path_lengths {
        None => None,
        Some(lengths) => {
            let steps = lengths.iter().fold(0usize, |sum, &n| sum.saturating_add(n));
            ensure!(steps <= MAX_STEPS, "Solution is too long");
            let mut bytes = vec![0; steps * 8];
            reader.read_exact(&mut bytes).await?;
            Some(decode_paths(lengths, &bytes))
        }
    };
    Ok(SolverResult {
        solution,
        error: header.error.map(|e| shorten(&e)),
        stats: header.stats,
    })
}

// -------------------------------------------------------------------- Runner

pub use socket::serve;

#[cfg(unix)]
mod socket {
    use std::os::unix::fs::PermissionsExt;

    use tokio::net::{
        unix::{OwnedReadHalf, OwnedWriteHalf},
        UnixListener, UnixStream,
    };

    use super::*;

    pub async fn connect(socket: &Path) -> std::io::Result<(OwnedReadHalf, OwnedWriteHalf)> {
        Ok(UnixStream::connect(socket).await?.into_split())
    }

    /// Accept levels on a socket, each in a process of its own. Needs no secrets and
    /// no network, and must not be given any.
    pub async fn serve(socket: &Path, timeout_secs: u64) -> anyhow::Result<()> {
        let check = Command::new(std::env::current_exe()?)
            .arg("check-sandbox")
            .status()
            .await?;
        ensure!(
            check.success(),
            "Refusing to run solvers without a working sandbox"
        );

        // Left over from an earlier run
        if socket.exists() {
            std::fs::remove_file(socket)?;
        }
        let listener = UnixListener::bind(socket)
            .with_context(|| format!("Listening on {}", socket.display()))?;
        // The dispatcher is another user. Access is controlled by the directory.
        let permissions = PermissionsExt::from_mode(0o666);
        std::fs::set_permissions(socket, permissions)?;
        tracing::info!("Runner ready at {}", socket.display());

        let limit = Duration::from_secs(timeout_secs) + OVERHEAD;
        loop {
            let (stream, _) = listener.accept().await?;
            tokio::spawn(async move {
                if let Err(e) = handle(stream, limit).await {
                    tracing::warn!("Run failed: {:#}", e);
                }
            });
        }
    }

    async fn handle(stream: UnixStream, limit: Duration) -> anyhow::Result<()> {
        let stream = stream.into_std()?;
        stream.set_nonblocking(false)?;
        let input = std::os::fd::OwnedFd::from(stream.try_clone()?);
        let output = std::os::fd::OwnedFd::from(stream);
        let mut child = run_one()?
            .stdin(Stdio::from(input))
            .stdout(Stdio::from(output))
            .spawn()?;
        let status = tokio::time::timeout(limit, child.wait())
            .await
            .context("Took too long")??;
        ensure!(status.success(), "Ended with {status}");
        Ok(())
    }
}

/// Other systems can still test solvers locally, which needs no socket.
#[cfg(not(unix))]
mod socket {
    use super::*;

    pub async fn connect(_: &Path) -> std::io::Result<(tokio::io::Empty, tokio::io::Sink)> {
        Err(std::io::ErrorKind::Unsupported.into())
    }

    pub async fn serve(_: &Path, _: u64) -> anyhow::Result<()> {
        anyhow::bail!("The runner only works on Unix")
    }
}

/// A process for one level, killed when dropped. It inherits no settings.
fn run_one() -> anyhow::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("run-one")
        .env_clear()
        .current_dir("/")
        .kill_on_drop(true);
    Ok(command)
}

/// Run the level given on stdin and write the answer to stdout.
pub fn run_one_main() -> anyhow::Result<()> {
    let mut stdin = std::io::stdin().lock();
    let mut length = [0; 8];
    if stdin.read_exact(&mut length).is_err() {
        return Ok(()); // The dispatcher only checked whether we are up
    }
    let mut request = vec![0; u64::from_le_bytes(length) as usize];
    stdin.read_exact(&mut request)?;
    let request: Request = serde_json::from_slice(&request)?;
    stdin.read_exact(&mut length)?;
    let mut wasm = vec![0; u64::from_le_bytes(length) as usize];
    stdin.read_exact(&mut wasm)?;

    let executor = WasmExecutor::new(
        request.timeout_secs,
        request.instruction_limit,
        request.memory_mb,
    )
    .map_err(|e| anyhow::anyhow!("{e:#}"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;

    // From here on, this process can only calculate and answer
    if cfg!(target_os = "linux") {
        sandbox::lock_down()?;
    }

    let result = runtime
        .block_on(executor.execute(&wasm, &request.map, &request.starts, &request.goals))
        .unwrap_or_else(|e| failure(format!("Execution failed: {e:#}")));
    write_response(std::io::stdout().lock(), result)?;
    Ok(())
}

fn write_response(mut out: impl Write, mut result: SolverResult) -> anyhow::Result<()> {
    if let Some(solution) = &result.solution {
        let steps: usize = solution.paths.iter().map(|p| p.steps.len()).sum();
        if steps > MAX_STEPS || solution.paths.len() > MAX_PATHS {
            result = SolverResult {
                stats: result.stats,
                ..failure("Solution is too long to validate".to_string())
            };
        }
    }
    let paths = result.solution.as_ref().map(|s| &s.paths);
    let header = serde_json::to_vec(&ResponseHeader {
        path_lengths: paths.map(|paths| paths.iter().map(|p| p.steps.len()).collect()),
        error: result.error.map(|e| shorten(&e)),
        stats: result.stats,
    })?;
    out.write_all(&(header.len() as u64).to_le_bytes())?;
    out.write_all(&header)?;
    for path in paths.into_iter().flatten() {
        let bytes: Vec<u8> = path
            .steps
            .iter()
            .flat_map(|c| [c.x.to_le_bytes(), c.y.to_le_bytes()].concat())
            .collect();
        out.write_all(&bytes)?;
    }
    Ok(out.flush()?)
}

fn decode_paths(lengths: &[usize], bytes: &[u8]) -> Solution {
    let mut coordinates = bytes.as_chunks::<8>().0.iter().map(|b| Coordinate {
        x: i32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        y: i32::from_le_bytes([b[4], b[5], b[6], b[7]]),
    });
    Solution {
        paths: lengths
            .iter()
            .map(|&n| AgentPath {
                steps: coordinates.by_ref().take(n).collect(),
            })
            .collect(),
    }
}

fn failure(error: String) -> SolverResult {
    SolverResult {
        solution: None,
        error: Some(error),
        stats: SolverStats {
            instruction_count: None,
            execution_time_ms: 0,
        },
    }
}

/// Also removes null characters, which Postgres can't store.
fn shorten(error: &str) -> String {
    let chars = error.chars().filter(|&c| c != '\0');
    chars.take(MAX_ERROR_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read(response: &[u8]) -> anyhow::Result<SolverResult> {
        exchange(response, tokio::io::sink(), b"", b"").await
    }

    fn response(header: &str, steps: &[u8]) -> Vec<u8> {
        let length = (header.len() as u64).to_le_bytes();
        [&length, header.as_bytes(), steps].concat()
    }

    #[tokio::test]
    async fn answers_survive_the_trip() {
        let path = |steps: &[(i32, i32)]| AgentPath {
            steps: steps.iter().map(|&(x, y)| Coordinate { x, y }).collect(),
        };
        let paths = vec![path(&[(1, 2), (1, i32::MAX)]), path(&[]), path(&[(0, 7)])];
        let mut bytes = Vec::new();
        let result = SolverResult {
            solution: Some(Solution {
                paths: paths.clone(),
            }),
            error: None,
            stats: SolverStats {
                instruction_count: Some(5),
                execution_time_ms: 6,
            },
        };
        write_response(&mut bytes, result).unwrap();

        let received = read(&bytes).await.unwrap();
        let steps = |paths: Vec<AgentPath>| paths.into_iter().map(|p| p.steps).collect::<Vec<_>>();
        assert_eq!(steps(received.solution.unwrap().paths), steps(paths));
        assert_eq!(received.stats.instruction_count, Some(5));
    }

    #[tokio::test]
    async fn rejects_hostile_answers() {
        let stats = r#""stats":{"instruction_count":1,"execution_time_ms":1}"#;
        let max = usize::MAX;

        assert!(read(b"").await.is_err(), "nothing");
        assert!(
            read(&u64::MAX.to_le_bytes()).await.is_err(),
            "endless header"
        );
        assert!(read(&response("{}", b"")).await.is_err(), "wrong header");
        let huge = format!(r#"{{"path_lengths":[{max},{max}],"error":null,{stats}}}"#);
        assert!(read(&response(&huge, b"")).await.is_err(), "endless paths");
        let short = format!(r#"{{"path_lengths":[2],"error":null,{stats}}}"#);
        assert!(
            read(&response(&short, &[0; 8])).await.is_err(),
            "missing steps"
        );

        let long = format!(
            r#"{{"path_lengths":null,"error":"{}",{stats}}}"#,
            "é".repeat(5000)
        );
        let error = read(&response(&long, b"")).await.unwrap().error.unwrap();
        assert_eq!(error.chars().count(), MAX_ERROR_CHARS);
    }
}
