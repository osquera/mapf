//! `mapf-server test`: run a solver on your own machine, with the same limits,
//! rules and scoring as the arena. Needs no database.

use std::path::Path;

use anyhow::Context;

use crate::{config::Config, suites, worker};

pub async fn run(wasm: &str, suite: &str) -> anyhow::Result<()> {
    let config = Config::without_database()?;
    let suite = suites::find(suites::LATEST, suite).with_context(|| {
        let names: Vec<_> = suites::list(suites::LATEST)
            .iter()
            .map(|s| s.name)
            .collect();
        format!("Unknown suite {suite}, choose one of: {}", names.join(", "))
    })?;
    let wasm = std::fs::read(wasm).with_context(|| format!("Reading {wasm}"))?;
    anyhow::ensure!(
        wasm.len() <= config.max_wasm_bytes(),
        "The solver is larger than {} MB",
        config.max_wasm_size_mb
    );

    let (mut solved, mut total) = (0, 0.0);
    println!(
        "{:<34} {:>6} {:>6} {:>8} {:>13}",
        "scenario", "agents", "score", "cost", "instructions"
    );
    for ladder in &suite.ladders {
        let scenario = Path::new(&ladder.scenario_id)
            .file_stem()
            .unwrap_or_default();
        for level in worker::climb(&config, &wasm, &config.maps_dir, ladder).await {
            print!(
                "{:<34} {:>6} ",
                scenario.to_string_lossy(),
                level.num_agents
            );
            if let Some(error) = &level.error_message {
                println!("{error}");
                continue;
            }
            solved += 1;
            total += level.score.score;
            println!(
                "{:>6.1} {:>8} {:>13}{}",
                level.score.score,
                level.cost.unwrap_or_default(),
                level.instruction_count.unwrap_or_default(),
                if level.score.optimal == Some(true) {
                    "  optimal"
                } else {
                    ""
                }
            );
        }
    }
    let levels = suite.level_count();
    println!(
        "\nSolved {solved} of {levels} levels, score {:.1}",
        total / levels as f64
    );
    Ok(())
}
