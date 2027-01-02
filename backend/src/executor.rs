//! WASM Component Model executor using wasmtime
//! Loads and executes MAPF solvers with instruction counting and timeout

use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{error::Context, *};
use wasmtime_wasi::{
    p2::bindings::clocks::wall_clock::Datetime, Deterministic, WasiCtx, WasiCtxBuilder,
    WasiCtxView, WasiView,
};

use crate::validation::{Coordinate, GridMap, Path, Solution};

/// Host bindings generated from the published solver contract, so the export
/// path and types always match what solvers are asked to implement.
mod bindings {
    wasmtime::component::bindgen!({
        path: "../solvers/wit",
        world: "mapf-solver",
        imports: { default: async },
        exports: { default: async },
    });
}

use bindings::mapf::solver::types as wit;

/// How much fuel a solver may burn before yielding to the async runtime, so a
/// long solve doesn't block other requests on the same worker thread.
const FUEL_YIELD_INTERVAL: u64 = 10_000_000;

/// Stats from solver execution
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SolverStats {
    pub instruction_count: Option<u64>,
    pub execution_time_ms: u64,
}

/// Result from solver execution
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SolverResult {
    pub solution: Option<Solution>,
    pub error: Option<String>,
    pub stats: SolverStats,
}

/// WASM executor with sandboxing and resource limits
pub struct WasmExecutor {
    engine: Engine,
    timeout: Duration,
    fuel_limit: u64,
    memory_limit: usize,
}

impl WasmExecutor {
    pub fn new(timeout_secs: u64, instruction_limit: u64, memory_mb: usize) -> Result<Self> {
        // Configure engine with fuel metering for instruction counting
        let mut config = Config::new();
        config.wasm_component_model(true);
        // Would need files, which solver processes can't open
        config.memory_init_cow(false);
        config.consume_fuel(true);
        config.epoch_interruption(true);
        // Would otherwise differ between processors
        config.cranelift_nan_canonicalization(true);
        config.relaxed_simd_deterministic(true);

        let engine = Engine::new(&config)?;

        Ok(Self {
            engine,
            timeout: Duration::from_secs(timeout_secs),
            fuel_limit: instruction_limit,
            memory_limit: memory_mb * 1024 * 1024,
        })
    }

    /// Execute a WASM solver component
    pub async fn execute(
        &self,
        wasm_bytes: &[u8],
        map: &GridMap,
        starts: &[Coordinate],
        goals: &[Coordinate],
    ) -> Result<SolverResult> {
        let start_time = Instant::now();

        // Convert inputs
        let starts = to_wit_coordinates(starts).context("Invalid start position")?;
        let goals = to_wit_coordinates(goals).context("Invalid goal position")?;

        // Create store with fuel
        let mut store = Store::new(
            &self.engine,
            ServerWasiState::new(self.memory_limit, self.fuel_limit),
        );
        store.limiter(|state| &mut state.limits);
        store.set_fuel(self.fuel_limit)?;
        store.fuel_async_yield_interval(Some(FUEL_YIELD_INTERVAL))?;
        store.set_epoch_deadline(1);

        // Start epoch thread for timeout
        let engine = self.engine.clone();
        let timeout = self.timeout;
        std::thread::spawn(move || {
            std::thread::sleep(timeout);
            engine.increment_epoch();
        });

        // Load component
        let component = Component::from_binary(&self.engine, wasm_bytes)
            .context("Failed to load WASM component")?;

        // Create linker and add WASI
        let mut linker = Linker::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_async(&mut linker)?;
        use_instruction_clock(&mut linker)?;

        // Instantiate and call the solver. Both run guest code, so both can trap.
        let run = async {
            let solver = bindings::MapfSolver::instantiate_async(&mut store, &component, &linker)
                .await
                .context("Failed to instantiate component")?;
            solver
                .mapf_solver_solver()
                .call_solve(
                    &mut store, &map.tiles, map.width, map.height, &starts, &goals,
                )
                .await
        };
        // The epoch only stops running code, not a solver that sleeps
        let time_left = timeout.saturating_sub(start_time.elapsed());
        let result = tokio::time::timeout(time_left, run)
            .await
            .unwrap_or_else(|_| Err(Trap::Interrupt.into()));

        let execution_time_ms = start_time.elapsed().as_millis() as u64;
        let fuel_consumed = self.fuel_limit - store.get_fuel().unwrap_or(0);

        let (solution, error) = match result {
            Ok(Ok(paths)) => (Some(from_wit_paths(paths)), None),
            Ok(Err(err_msg)) => (None, Some(err_msg)),
            Err(e) => match e.downcast_ref::<Trap>() {
                Some(Trap::Interrupt) => (
                    None,
                    Some(format!("Solver timeout after {}s", timeout.as_secs())),
                ),
                Some(Trap::OutOfFuel) => {
                    (None, Some("Solver exceeded instruction limit".to_string()))
                }
                // Solvers usually crash when they don't get the memory they ask for
                Some(_) if store.data().limits.out_of_memory => {
                    let limit = self.memory_limit / (1024 * 1024);
                    let error = format!("Solver ran out of memory (limit: {limit} MB)");
                    (None, Some(error))
                }
                Some(trap) => (None, Some(format!("Execution error: {}", trap))),
                // Not a trap: the component doesn't implement the contract
                None => return Err(e),
            },
        };

        Ok(SolverResult {
            solution,
            error,
            stats: SolverStats {
                instruction_count: Some(fuel_consumed),
                execution_time_ms,
            },
        })
    }
}

fn to_wit_coordinates(coords: &[Coordinate]) -> Result<Vec<wit::Coordinate>> {
    coords
        .iter()
        .map(|c| {
            Ok(wit::Coordinate {
                x: u32::try_from(c.x)?,
                y: u32::try_from(c.y)?,
            })
        })
        .collect()
}

/// Coordinates too large for `i32` saturate, so validation reports them as out
/// of bounds instead of seeing a wrapped value.
fn from_wit_paths(paths: Vec<wit::Path>) -> Solution {
    let to_i32 = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    Solution {
        paths: paths
            .into_iter()
            .map(|path| Path {
                steps: path
                    .steps
                    .into_iter()
                    .map(|c| Coordinate {
                        x: to_i32(c.x),
                        y: to_i32(c.y),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Replace the clocks by one that counts instructions, 1 billion per second. Real
/// time would give a solver that looks at it a different score in every run.
fn use_instruction_clock(linker: &mut Linker<ServerWasiState>) -> Result<()> {
    fn elapsed(store: &StoreContextMut<ServerWasiState>) -> Result<Duration> {
        Ok(Duration::from_nanos(
            store.data().fuel_limit - store.get_fuel()?,
        ))
    }

    linker.allow_shadowing(true);
    linker
        .instance("wasi:clocks/monotonic-clock@0.2.12")?
        .func_wrap("now", |store, ()| Ok((elapsed(&store)?.as_nanos() as u64,)))?;
    linker
        .instance("wasi:clocks/wall-clock@0.2.12")?
        .func_wrap("now", |store, ()| {
            let elapsed = elapsed(&store)?;
            Ok((Datetime {
                seconds: elapsed.as_secs(),
                nanoseconds: elapsed.subsec_nanos(),
            },))
        })?;
    linker.allow_shadowing(false);
    Ok(())
}

/// "Random" numbers that are the same in every run, for the same reason.
fn fixed_random() -> Deterministic {
    // It repeats these bytes, so make it a few thousand
    let bytes = (0..=255u8).flat_map(|i| Sha256::digest([i]));
    Deterministic::new(bytes.collect())
}

/// Enforces the limits, and remembers whether the solver asked for too much memory.
struct Limits {
    store: StoreLimits,
    out_of_memory: bool,
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> Result<bool> {
        let allowed = self.store.memory_growing(current, desired, maximum)?;
        self.out_of_memory |= !allowed;
        Ok(allowed)
    }

    fn memory_grow_failed(&mut self, error: Error) -> Result<()> {
        self.store.memory_grow_failed(error)
    }

    fn table_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> Result<bool> {
        self.store.table_growing(current, desired, maximum)
    }

    fn table_grow_failed(&mut self, error: Error) -> Result<()> {
        self.store.table_grow_failed(error)
    }

    fn instances(&self) -> usize {
        self.store.instances()
    }

    fn tables(&self) -> usize {
        self.store.tables()
    }

    fn memories(&self) -> usize {
        self.store.memories()
    }
}

/// WASI state for the component
struct ServerWasiState {
    ctx: WasiCtx,
    table: ResourceTable,
    limits: Limits,
    fuel_limit: u64,
}

impl ServerWasiState {
    fn new(memory_limit: usize, fuel_limit: u64) -> Self {
        Self {
            // No stdio, files, environment or network
            ctx: WasiCtxBuilder::new()
                .secure_random(fixed_random())
                .insecure_random(fixed_random())
                .insecure_random_seed(0x6d61_7066)
                .build(),
            fuel_limit,
            table: ResourceTable::new(),
            // The size limits are per memory and table, so cap their number too
            limits: Limits {
                store: StoreLimitsBuilder::new()
                    .memory_size(memory_limit)
                    .memories(2)
                    .table_elements(100_000)
                    .tables(16)
                    .instances(32)
                    .build(),
                out_of_memory: false,
            },
        }
    }
}

impl WasiView for ServerWasiState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_executor_creation() {
        let executor = WasmExecutor::new(30, 10_000_000_000, 64);
        assert!(executor.is_ok());
    }

    /// Prebuilt `solvers/mapf-test-component`: every agent waits at its start.
    const TEST_COMPONENT: &[u8] =
        include_bytes!("../../solvers/mapf-test-component/component.wasm");

    fn coord(x: i32, y: i32) -> Coordinate {
        Coordinate { x, y }
    }

    async fn run(executor: &WasmExecutor, starts: &[Coordinate]) -> Result<SolverResult> {
        let map = GridMap {
            width: 4,
            height: 4,
            tiles: vec![1; 16],
        };
        executor.execute(TEST_COMPONENT, &map, starts, starts).await
    }

    #[tokio::test]
    async fn runs_component_and_returns_paths() {
        let executor = WasmExecutor::new(30, 1_000_000_000, 64).unwrap();
        let result = run(&executor, &[coord(1, 2), coord(3, 0)]).await.unwrap();

        assert_eq!(result.error, None);
        let paths: Vec<Vec<(i32, i32)>> = result
            .solution
            .unwrap()
            .paths
            .iter()
            .map(|p| p.steps.iter().map(|c| (c.x, c.y)).collect())
            .collect();
        assert_eq!(paths, vec![vec![(1, 2), (1, 2)], vec![(3, 0), (3, 0)]]);
    }

    #[tokio::test]
    async fn instruction_count_is_deterministic() {
        let executor = WasmExecutor::new(30, 1_000_000_000, 64).unwrap();
        let first = run(&executor, &[coord(1, 2)]).await.unwrap().stats;
        let second = run(&executor, &[coord(1, 2)]).await.unwrap().stats;

        assert!(first.instruction_count.unwrap() > 0);
        assert_eq!(first.instruction_count, second.instruction_count);
    }

    /// `tests/solver`, set to one of its modes.
    fn solver(mode: &str) -> Vec<u8> {
        let mut wasm = include_bytes!("../tests/solver.wasm").to_vec();
        let marker = b"MODE=plan       ";
        let at = wasm
            .windows(marker.len())
            .position(|w| w == marker)
            .unwrap()
            + 5;
        wasm[at..at + 11].copy_from_slice(format!("{mode:<11}").as_bytes());
        wasm
    }

    async fn run_mode(executor: &WasmExecutor, mode: &str) -> SolverResult {
        let map = GridMap {
            width: 4,
            height: 4,
            tiles: vec![1; 16],
        };
        let (starts, goals) = ([coord(0, 0), coord(3, 0)], [coord(3, 0), coord(0, 0)]);
        let result = executor.execute(&solver(mode), &map, &starts, &goals).await;
        result.unwrap()
    }

    #[tokio::test]
    async fn every_run_is_the_same() {
        // Enough seconds to always finish, also on a busy computer
        let executor = WasmExecutor::new(600, 1_000_000_000, 64).unwrap();
        // "plan" uses a `HashMap`, which is seeded with a random number
        for mode in ["plan", "vary", "timed"] {
            let (a, b) = (
                run_mode(&executor, mode).await,
                run_mode(&executor, mode).await,
            );
            assert_eq!(a.error, b.error, "{mode}");
            assert_eq!(
                a.stats.instruction_count, b.stats.instruction_count,
                "{mode}"
            );
        }
    }

    #[tokio::test]
    async fn clock_counts_instructions() {
        let executor = WasmExecutor::new(30, 1_000_000_000, 64).unwrap();
        let result = run_mode(&executor, "timed").await;
        let count = result.stats.instruction_count.unwrap();
        assert!((100_000_000..110_000_000).contains(&count), "{count}");
    }

    #[tokio::test]
    async fn sleeping_does_not_avoid_the_timeout() {
        // Long enough to finish compiling, which is slow in debug builds
        let executor = WasmExecutor::new(10, 1_000_000_000, 64).unwrap();
        let start = Instant::now();
        let result = run_mode(&executor, "sleep").await;
        assert_eq!(result.error.as_deref(), Some("Solver timeout after 10s"));
        assert!(result.stats.instruction_count > Some(0), "never started");
        assert!(start.elapsed() < Duration::from_secs(30));
    }

    #[tokio::test]
    async fn reports_instruction_limit() {
        let executor = WasmExecutor::new(30, 1, 64).unwrap();
        let result = run(&executor, &[coord(1, 2)]).await.unwrap();

        assert!(result.solution.is_none());
        assert_eq!(
            result.error.as_deref(),
            Some("Solver exceeded instruction limit")
        );
    }

    #[tokio::test]
    async fn enforces_memory_limit() {
        // The test component needs more than 1 MB just to start
        let executor = WasmExecutor::new(30, 1_000_000_000, 1).unwrap();
        let error = run(&executor, &[coord(1, 2)]).await.unwrap_err();
        assert!(format!("{error:#}").contains("memory"), "{error:#}");
    }

    #[tokio::test]
    async fn reports_running_out_of_memory() {
        let executor = WasmExecutor::new(30, 1_000_000_000, 64).unwrap();
        let result = run_mode(&executor, "hog").await;
        assert_eq!(
            result.error.as_deref(),
            Some("Solver ran out of memory (limit: 64 MB)")
        );
        // Other crashes are not about memory
        let error = run_mode(&executor, "panic").await.error.unwrap();
        assert!(error.contains("wasm trap"), "{error}");
    }

    #[tokio::test]
    async fn reports_timeout() {
        // The deadline passes while the component is still compiling
        let executor = WasmExecutor::new(0, 1_000_000_000, 64).unwrap();
        let result = run(&executor, &[coord(1, 2)]).await.unwrap();

        assert!(result.solution.is_none());
        assert_eq!(result.error.as_deref(), Some("Solver timeout after 0s"));
    }

    #[tokio::test]
    async fn rejects_negative_coordinates() {
        let executor = WasmExecutor::new(30, 1_000_000_000, 64).unwrap();
        assert!(run(&executor, &[coord(-1, 0)]).await.is_err());
    }

    #[tokio::test]
    async fn rejects_component_without_solver_export() {
        let executor = WasmExecutor::new(30, 1_000_000_000, 64).unwrap();
        // Header of a valid but empty component
        let empty = b"\0asm\x0d\0\x01\0";
        let map = GridMap {
            width: 1,
            height: 1,
            tiles: vec![1],
        };
        assert!(executor.execute(empty, &map, &[], &[]).await.is_err());
    }
}
