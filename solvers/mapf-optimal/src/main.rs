//! Finds the best possible costs of levels, for `backend/src/bounds.tsv`:
//!
//! ```sh
//! cargo run --release -p mapf-optimal -- maps/mapf-map backend/src/bounds.tsv 180 8
//! ```
//!
//! The numbers are seconds per level and levels to work on at once, which each take up
//! to about 2 GB of memory. Levels that are solved already are skipped, so running it
//! again with more time only improves the file.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

use anyhow::{ensure, Context};
use mapf_core::{GridMap, Scenario};
use mapf_optimal::{solve, Cell, Grid};

/// Every level the arena has, in any version. Those with too few agents are skipped.
const SCENARIOS: [u32; 2] = [1, 2];
const AGENT_COUNTS: [usize; 5] = [10, 30, 90, 300, 1000];

/// Scenario and number of agents
type Level = (String, usize);
/// Lowest cost, and whether there is a solution with it
type Bounds = BTreeMap<Level, (u32, bool)>;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [maps_dir, file, seconds, threads] = args.as_slice() else {
        anyhow::bail!("Usage: mapf-optimal <maps dir> <bounds file> <seconds per level> <threads>");
    };
    let (maps_dir, file) = (Path::new(maps_dir), Path::new(file));
    let limit = Duration::from_secs(seconds.parse()?);

    let bounds = if file.exists() {
        parse(&fs::read_to_string(file)?)?
    } else {
        Bounds::new()
    };
    let mut todo = Vec::new();
    for entry in fs::read_dir(maps_dir)? {
        let name = entry?.file_name().into_string().unwrap_or_default();
        let Some(map) = name.strip_suffix(".map") else {
            continue;
        };
        for n in SCENARIOS {
            let scenario = format!("{map}-even-{n}");
            let available = read_scenario(maps_dir, &scenario)?.entries().len();
            for agents in AGENT_COUNTS.into_iter().filter(|&n| n <= available) {
                let level = (scenario.clone(), agents);
                if !bounds.get(&level).is_some_and(|bound| bound.1) {
                    todo.push((map.to_string(), level));
                }
            }
        }
    }
    // Taken from the end: small ones first
    todo.sort_by_key(|(_, (scenario, agents))| std::cmp::Reverse((*agents, scenario.clone())));

    let (todo, bounds) = (Mutex::new(todo), Mutex::new(bounds));
    std::thread::scope(|scope| {
        let work = || -> anyhow::Result<()> {
            loop {
                let next = todo.lock().unwrap().pop();
                let Some((map, level)) = next else {
                    return Ok(());
                };
                let started = Instant::now();
                let (cost, optimal) = bound(maps_dir, &map, &level, limit)
                    .with_context(|| format!("{} with {} agents", level.0, level.1))?;
                let seconds = started.elapsed().as_secs();
                println!("{}\t{}\t{cost}\t{optimal}\t{seconds} s", level.0, level.1);

                let mut bounds = bounds.lock().unwrap();
                let known = bounds.entry(level).or_default();
                *known = (*known).max((cost, optimal));
                fs::write(file, format(&bounds))?;
            }
        };
        let count = threads.parse::<usize>()?;
        let threads: Vec<_> = (0..count).map(|_| scope.spawn(work)).collect();
        threads
            .into_iter()
            .try_for_each(|thread| thread.join().unwrap())
    })
}

fn bound(
    maps_dir: &Path,
    map: &str,
    level: &Level,
    limit: Duration,
) -> anyhow::Result<(u32, bool)> {
    let map = GridMap::parse(&fs::read_to_string(maps_dir.join(format!("{map}.map")))?)?;
    let width = map.width() as usize;
    let free: Vec<bool> = map.to_bytes().iter().map(|&tile| tile == 1).collect();
    let scenario = read_scenario(maps_dir, &level.0)?;
    let agents = scenario.entries().iter().take(level.1);
    let cell = |x: u32, y: u32| (y as usize * width + x as usize) as Cell;
    let (starts, goals): (Vec<Cell>, Vec<Cell>) = agents
        .map(|a| (cell(a.start_x, a.start_y), cell(a.goal_x, a.goal_y)))
        .unzip();
    let bound =
        solve(&Grid::new(width, &free), &starts, &goals, limit).context("goal is unreachable")?;
    Ok((bound.cost, bound.paths.is_some()))
}

fn read_scenario(maps_dir: &Path, name: &str) -> anyhow::Result<Scenario> {
    let path = maps_dir.join(format!("scen-even/{name}.scen"));
    let text = fs::read_to_string(&path).with_context(|| format!("Reading {}", path.display()))?;
    Ok(Scenario::parse(&text)?)
}

fn parse(text: &str) -> anyhow::Result<Bounds> {
    text.lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            ensure!(fields.len() == 4, "Expected 4 fields: {line}");
            let level = (fields[0].to_string(), fields[1].parse()?);
            Ok((level, (fields[2].parse()?, fields[3] == "optimal")))
        })
        .collect()
}

fn format(bounds: &Bounds) -> String {
    let line = |((scenario, agents), (cost, optimal)): (&Level, &(u32, bool))| {
        let kind = if *optimal { "optimal" } else { "at least" };
        format!("{scenario}\t{agents}\t{cost}\t{kind}\n")
    };
    bounds.iter().map(line).collect()
}
