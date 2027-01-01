//! Detects solvers that memorised the public levels.
//!
//! Each secret map is an altered twin of a public map: mirrored or rotated, with
//! some walls changed and new agents. A real solver does about equally well on
//! both. One with stored answers does much worse on the secret twin, or needs
//! far more instructions there.
//!
//! The secret maps must stay secret: they live outside the repository, only
//! workers read them, and nothing about individual runs leaves the database.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
    path::Path,
};

use anyhow::{ensure, Context};
use rand::{rngs::OsRng, seq::SliceRandom, Rng};
use serde::{Deserialize, Serialize};

use crate::{
    scoring::distances,
    suites::{self, Ladder},
    validation::GridMap,
};

pub const MANIFEST: &str = "manifest.json";

/// Public maps per group that get a secret twin. Two, so that submissions to a
/// single group are checked too.
const TWINS_PER_GROUP: usize = 2;

/// Share of a map's cells that are changed in its twin.
const CHANGED_CELLS: f64 = 0.01;

/// Levels solved on both twins that are needed to judge the instruction ratio.
const MIN_INSTRUCTION_SAMPLES: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretMap {
    /// Public map this one is compared with, e.g. `maze-32-32-4.map`
    pub twin_map: String,
    pub map_name: String,
    pub scenario_id: String,
    pub agent_counts: Vec<usize>,
}

/// When to flag a submission. Drawn at random with the maps and kept with them,
/// so that nobody can tune a solver to stay just within the limits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Limits {
    /// Largest allowed drop in solution quality (0 to 1) on the secret maps of one
    /// group. It shrinks if more maps are compared, see `judge`
    pub max_quality_gap: f64,
    /// Most times the instructions that secret levels may typically take
    pub max_instruction_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub limits: Limits,
    pub maps: Vec<SecretMap>,
}

impl Manifest {
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join(MANIFEST);
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("Reading {}", path.display()))?;
        serde_json::from_str(&content).with_context(|| format!("Parsing {}", path.display()))
    }

    /// Secret maps whose public twin is in `public_maps`.
    pub fn twins_of(&self, public_maps: &[String]) -> Vec<SecretMap> {
        self.maps
            .iter()
            .filter(|m| public_maps.contains(&m.twin_map))
            .cloned()
            .collect()
    }
}

/// One level, on a public map or on its secret twin.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Sample {
    pub twin_map: String,
    pub num_agents: i32,
    pub valid: bool,
    pub cost: Option<i64>,
    pub lower_bound: Option<i64>,
    pub instruction_count: Option<i64>,
}

impl Sample {
    /// 1 for a perfect solution, 0 for none.
    fn quality(&self) -> f64 {
        match (self.valid, self.cost, self.lower_bound) {
            (true, Some(cost), Some(bound)) => bound.max(1) as f64 / cost.max(1) as f64,
            _ => 0.0,
        }
    }
}

#[derive(Debug)]
pub struct Verdict {
    pub flagged: bool,
    pub note: String,
}

/// Compare a submission's public levels with their secret twins. Returns `None`
/// if there is nothing to compare.
pub fn judge(limits: &Limits, public: &[Sample], secret: &[Sample]) -> Option<Verdict> {
    if public.is_empty() || secret.is_empty() {
        return None;
    }
    let mean_quality = |s: &[Sample]| s.iter().map(Sample::quality).sum::<f64>() / s.len() as f64;
    let (public_quality, secret_quality) = (mean_quality(public), mean_quality(secret));

    let mut public_instructions: HashMap<(&str, i32), Vec<f64>> = HashMap::new();
    for s in public.iter().filter(|s| s.valid) {
        public_instructions
            .entry((&s.twin_map, s.num_agents))
            .or_default()
            .push(s.instruction_count.unwrap_or(0).max(1) as f64);
    }
    let mut ratios: Vec<f64> = secret
        .iter()
        .filter(|s| s.valid)
        .filter_map(|s| {
            let public = public_instructions.get(&(&*s.twin_map, s.num_agents))?;
            let mean = public.iter().sum::<f64>() / public.len() as f64;
            Some(s.instruction_count.unwrap_or(0) as f64 / mean)
        })
        .collect();
    ratios.sort_by(f64::total_cmp);
    let ratio = (ratios.len() >= MIN_INSTRUCTION_SAMPLES).then(|| ratios[ratios.len() / 2]);

    let mut note = format!(
        "quality: public {:.0}%, secret {:.0}%",
        public_quality * 100.0,
        secret_quality * 100.0
    );
    if let Some(ratio) = ratio {
        write!(note, "; secret maps took {ratio:.1}x the instructions").unwrap();
    }
    // Chance differences between twins even out over many maps, so allow less then
    let twins = secret
        .iter()
        .map(|s| &s.twin_map)
        .collect::<HashSet<_>>()
        .len();
    let max_quality_gap =
        limits.max_quality_gap * (TWINS_PER_GROUP as f64 / twins as f64).min(1.0).sqrt();
    Some(Verdict {
        flagged: public_quality - secret_quality > max_quality_gap
            || ratio.is_some_and(|r| r > limits.max_instruction_ratio),
        note,
    })
}

/// Create a new set of secret maps in `dir`, laid out like the public ones.
pub fn generate(public_dir: &Path, dir: &Path) -> anyhow::Result<usize> {
    let exists = dir.is_dir() && std::fs::read_dir(dir)?.next().is_some();
    ensure!(!exists, "{} is not empty", dir.display());
    std::fs::create_dir_all(dir.join("scen-even"))?;

    let mut maps = Vec::new();
    for (i, ladder) in pick_twins().into_iter().enumerate() {
        let twin_map = ladder.map_name;
        let num_agents = *ladder.agent_counts.iter().max().context("No levels")?;

        let content = std::fs::read_to_string(public_dir.join(&twin_map))
            .with_context(|| format!("Reading {twin_map}"))?;
        let public = mapf_core::GridMap::parse(&content)?;
        let public = GridMap {
            width: public.width(),
            height: public.height(),
            tiles: public.to_bytes(),
        };

        let (map, area) = alter(&public)?;
        let map_name = format!("secret-{i}.map");
        let scenario_id = format!("scen-even/secret-{i}.scen");
        std::fs::write(dir.join(&map_name), format_map(&map))?;
        std::fs::write(
            dir.join(&scenario_id),
            pick_agents(&map, &map_name, &area, num_agents)?,
        )?;
        maps.push(SecretMap {
            twin_map,
            map_name,
            scenario_id,
            agent_counts: ladder.agent_counts,
        });
    }

    // Honest solvers have stayed below a gap of 0.2 in every group, 0.05 over all of
    // them, and a ratio of 2
    let manifest = Manifest {
        limits: Limits {
            max_quality_gap: OsRng.gen_range(0.25..0.35),
            max_instruction_ratio: OsRng.gen_range(4.0..8.0),
        },
        maps,
    };
    std::fs::write(dir.join(MANIFEST), serde_json::to_string_pretty(&manifest)?)?;
    Ok(manifest.maps.len())
}

/// Random public maps from every group.
fn pick_twins() -> Vec<Ladder> {
    suites::list(suites::LATEST)
        .into_iter()
        .filter(|suite| suite.name != suites::ALL)
        .flat_map(|mut suite| {
            suite.ladders.dedup_by(|a, b| a.map_name == b.map_name);
            suite
                .ladders
                .choose_multiple(&mut OsRng, TWINS_PER_GROUP)
                .cloned()
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Mirror or rotate a map and change some cells. Also returns its largest
/// connected area, which is where agents can be placed.
fn alter(map: &GridMap) -> anyhow::Result<(GridMap, Vec<usize>)> {
    let original_area = largest_area(map).len();
    let mut changes = (map.tiles.len() as f64 * CHANGED_CELLS).ceil() as usize;
    loop {
        // Always at least one mirroring, so the map never stays as it was
        let mut altered = mirror(map);
        if OsRng.gen() {
            altered = transpose(&altered);
        }
        if OsRng.gen() {
            altered = mirror(&transpose(&altered));
        }
        for _ in 0..changes {
            // Swap a wall with a free cell, or just add one if there are no walls
            let free = random_cell(&altered, 1).context("Map has no free cells")?;
            if let Some(wall) = random_cell(&altered, 0) {
                altered.tiles[wall] = 1;
            }
            altered.tiles[free] = 0;
        }
        let area = largest_area(&altered);
        if area.len() * 10 >= original_area * 9 {
            return Ok((altered, area));
        }
        // The map was cut apart, as happens in narrow mazes: change less of it
        changes = changes * 3 / 4;
    }
}

fn random_cell(map: &GridMap, tile: u8) -> Option<usize> {
    if !map.tiles.contains(&tile) {
        return None;
    }
    loop {
        let cell = OsRng.gen_range(0..map.tiles.len());
        if map.tiles[cell] == tile {
            return Some(cell);
        }
    }
}

fn mirror(map: &GridMap) -> GridMap {
    let mut tiles = map.tiles.clone();
    for row in tiles.chunks_mut(map.width as usize) {
        row.reverse();
    }
    GridMap {
        tiles,
        ..map.clone()
    }
}

fn transpose(map: &GridMap) -> GridMap {
    let (w, h) = (map.width as usize, map.height as usize);
    GridMap {
        width: map.height,
        height: map.width,
        tiles: (0..w)
            .flat_map(|x| (0..h).map(move |y| map.tiles[y * w + x]))
            .collect(),
    }
}

fn largest_area(map: &GridMap) -> Vec<usize> {
    let mut seen = vec![false; map.tiles.len()];
    let mut largest = Vec::new();
    for start in 0..map.tiles.len() {
        if map.tiles[start] == 1 && !seen[start] {
            let area: Vec<usize> = distances(map, start)
                .iter()
                .enumerate()
                .filter_map(|(i, d)| d.map(|_| i))
                .collect();
            area.iter().for_each(|&cell| seen[cell] = true);
            if area.len() > largest.len() {
                largest = area;
            }
        }
    }
    largest
}

fn format_map(map: &GridMap) -> String {
    let mut out = format!(
        "type octile\nheight {}\nwidth {}\nmap\n",
        map.height, map.width
    );
    for row in map.tiles.chunks(map.width as usize) {
        out.extend(row.iter().map(|&t| if t == 1 { '.' } else { '@' }));
        out.push('\n');
    }
    out
}

/// Random agents with distinct starts and distinct goals, as a `.scen` file.
fn pick_agents(
    map: &GridMap,
    map_name: &str,
    area: &[usize],
    count: usize,
) -> anyhow::Result<String> {
    ensure!(area.len() >= count, "Map is too small for {count} agents");
    let starts: Vec<_> = area.choose_multiple(&mut OsRng, count).collect();
    let goals: Vec<_> = area.choose_multiple(&mut OsRng, count).collect();
    let w = map.width as usize;

    let mut out = String::from("version 1\n");
    for (s, g) in starts.into_iter().zip(goals) {
        writeln!(
            out,
            "0\t{map_name}\t{}\t{}\t{}\t{}\t{}\t{}\t0",
            map.width,
            map.height,
            s % w,
            s / w,
            g % w,
            g / w
        )?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUBLIC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map");

    fn samples(solved: usize, cost: i64, instructions: i64) -> Vec<Sample> {
        (0..8)
            .map(|i| Sample {
                twin_map: "a.map".to_string(),
                num_agents: i as i32,
                valid: i < solved,
                cost: Some(cost),
                lower_bound: Some(100),
                instruction_count: Some(instructions),
            })
            .collect()
    }

    #[test]
    fn judges_the_gap_between_public_and_secret() {
        let limits = Limits {
            max_quality_gap: 0.3,
            max_instruction_ratio: 5.0,
        };
        let flagged =
            |public: &[Sample], secret: &[Sample]| judge(&limits, public, secret).unwrap().flagged;
        let honest = samples(7, 110, 1000);
        assert!(
            !flagged(&honest, &samples(6, 120, 2000)),
            "normal variation"
        );
        assert!(!flagged(&samples(1, 110, 1000), &samples(0, 0, 0)), "weak");
        assert!(flagged(&honest, &samples(0, 0, 0)), "solves only public");
        assert!(flagged(&honest, &samples(7, 200, 1000)), "worse solutions");
        assert!(flagged(&honest, &samples(7, 110, 9000)), "slower");
        assert!(judge(&limits, &honest, &[]).is_none(), "check not set up");

        // The same gap is more suspicious on more maps
        let on_maps = |maps: usize, solved: usize| -> Vec<Sample> {
            let map = |i| {
                let samples = samples(solved, 100, 1000).into_iter();
                samples.map(move |s| Sample {
                    twin_map: format!("{i}.map"),
                    ..s
                })
            };
            (0..maps).flat_map(map).collect()
        };
        assert!(!flagged(&on_maps(2, 6), &on_maps(2, 4)));
        assert!(flagged(&on_maps(16, 6), &on_maps(16, 4)));
        assert!(!flagged(&on_maps(16, 6), &on_maps(16, 6)));
    }

    #[tokio::test]
    async fn generates_solvable_secret_maps() {
        let dir = tempfile::tempdir().unwrap();
        let public_dir = Path::new(PUBLIC_DIR);
        generate(public_dir, dir.path()).unwrap();
        assert!(generate(public_dir, dir.path()).is_err(), "keeps old maps");

        let manifest = Manifest::load(dir.path()).unwrap();
        for suite in suites::list(suites::LATEST)
            .iter()
            .filter(|s| s.name != suites::ALL)
        {
            let twins = manifest.twins_of(&suite.map_names());
            assert_eq!(twins.len(), TWINS_PER_GROUP, "{}", suite.name);
        }
        for m in manifest.maps {
            let most = *m.agent_counts.last().unwrap();
            let load = |dir, map, scen| crate::benchmark::load(dir, map, scen, most);
            let mut secret = load(dir.path(), &m.map_name, &m.scenario_id).await.unwrap();
            // All agents are in the same area, so a few are enough
            secret.starts.truncate(10);
            secret.goals.truncate(10);
            assert!(
                crate::scoring::lower_bound(&secret).is_some(),
                "{}: unreachable goal",
                m.twin_map
            );

            let twin_scenario = m.twin_map.replace(".map", "-even-1.scen");
            let public = load(
                public_dir,
                &m.twin_map,
                &format!("scen-even/{twin_scenario}"),
            )
            .await
            .unwrap();
            assert_ne!(secret.map.tiles, public.map.tiles, "{}", m.twin_map);
        }
    }

    #[test]
    fn every_public_map_can_be_altered() {
        for map_name in suites::find(suites::LATEST, suites::ALL)
            .unwrap()
            .map_names()
        {
            let content = std::fs::read_to_string(Path::new(PUBLIC_DIR).join(&map_name)).unwrap();
            let map = mapf_core::GridMap::parse(&content).unwrap();
            // The largest maps take too long in a debug build
            if map.width() * map.height() > 100_000 {
                continue;
            }
            let map = GridMap {
                width: map.width(),
                height: map.height(),
                tiles: map.to_bytes(),
            };
            let (altered, area) = alter(&map).unwrap();
            assert_ne!(altered.tiles, map.tiles, "{map_name}");
            assert!(area.len() >= 32, "{map_name}");
        }
    }
}
