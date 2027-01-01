//! Loads benchmark problems from the server's own MovingAI files, so ranked
//! results never depend on a map or agents supplied by the client.

use std::path::Path;

use anyhow::Context;

use crate::{
    error::{AppError, Result},
    validation::{Coordinate, GridMap},
};

const SCENARIO_DIR: &str = "scen-even";

#[derive(Debug)]
pub struct Problem {
    pub map: GridMap,
    pub starts: Vec<Coordinate>,
    pub goals: Vec<Coordinate>,
}

/// Load the first `num_agents` agents of a scenario.
///
/// Names match the frontend's `maps/levels.json`, for example `empty-8-8.map`
/// and `scen-even/empty-8-8-even-1.scen`.
pub async fn load(
    maps_dir: &Path,
    map_name: &str,
    scenario_id: &str,
    num_agents: usize,
) -> Result<Problem> {
    let unknown_scenario = || AppError::NotFound(format!("Unknown scenario: {}", scenario_id));

    if !is_plain_file_name(map_name, ".map") {
        return Err(AppError::NotFound(format!("Unknown map: {}", map_name)));
    }
    let scenario_file = scenario_id
        .strip_prefix(SCENARIO_DIR)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|file| is_plain_file_name(file, ".scen"))
        .ok_or_else(unknown_scenario)?;

    let map = read(&maps_dir.join(map_name))
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Unknown map: {}", map_name)))?;
    let scenario = read(&maps_dir.join(SCENARIO_DIR).join(scenario_file))
        .await?
        .ok_or_else(unknown_scenario)?;

    let map = mapf_core::GridMap::parse(&map).with_context(|| format!("Parsing {}", map_name))?;
    let scenario = mapf_core::Scenario::parse(&scenario)
        .with_context(|| format!("Parsing {}", scenario_id))?;

    let entries = scenario.entries();
    if entries.iter().any(|e| e.map_name != map_name) {
        return Err(AppError::BadRequest(format!(
            "Scenario {} is not for map {}",
            scenario_id, map_name
        )));
    }
    if num_agents == 0 || num_agents > entries.len() {
        return Err(AppError::BadRequest(format!(
            "num_agents must be between 1 and {} for {}",
            entries.len(),
            scenario_id
        )));
    }

    let coord = |x: u32, y: u32| Coordinate {
        x: x as i32,
        y: y as i32,
    };
    let agents = &entries[..num_agents];
    Ok(Problem {
        starts: agents.iter().map(|e| coord(e.start_x, e.start_y)).collect(),
        goals: agents.iter().map(|e| coord(e.goal_x, e.goal_y)).collect(),
        map: GridMap {
            width: map.width(),
            height: map.height(),
            tiles: map.to_bytes(),
        },
    })
}

/// Names come from the client and are joined to a path, so nothing that could
/// leave the maps directory is allowed.
fn is_plain_file_name(name: &str, extension: &str) -> bool {
    name.ends_with(extension)
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Read a file, or return `None` if it doesn't exist.
async fn read(path: &Path) -> Result<Option<String>> {
    match tokio::fs::read_to_string(path).await {
        Ok(content) => Ok(Some(content)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(anyhow::Error::from(e)
            .context(format!("Reading {}", path.display()))
            .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = "empty-8-8.map";
    const SCENARIO: &str = "scen-even/empty-8-8-even-1.scen";

    async fn load_repo(map: &str, scenario: &str, num_agents: usize) -> Result<Problem> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map");
        load(Path::new(dir), map, scenario, num_agents).await
    }

    #[tokio::test]
    async fn loads_first_agents_of_scenario() {
        let problem = load_repo(MAP, SCENARIO, 2).await.unwrap();
        assert_eq!((problem.map.width, problem.map.height), (8, 8));
        assert_eq!(problem.map.tiles, vec![1; 64]);
        let xy = |c: &Coordinate| (c.x, c.y);
        assert_eq!(
            problem.starts.iter().map(xy).collect::<Vec<_>>(),
            [(0, 0), (5, 3)]
        );
        assert_eq!(
            problem.goals.iter().map(xy).collect::<Vec<_>>(),
            [(1, 0), (5, 6)]
        );
    }

    #[tokio::test]
    async fn rejects_unknown_or_unsafe_names() {
        for (map, scenario) in [
            ("nope.map", SCENARIO),
            ("../mapf-map/empty-8-8.map", SCENARIO),
            ("/etc/passwd", SCENARIO),
            (MAP, "scen-even/nope.scen"),
            (MAP, "scen-even/../scen-even/empty-8-8-even-1.scen"),
            (MAP, "empty-8-8-even-1.scen"),
        ] {
            let result = load_repo(map, scenario, 1).await;
            assert!(
                matches!(result, Err(AppError::NotFound(_))),
                "{map} {scenario}"
            );
        }
    }

    #[tokio::test]
    async fn rejects_scenario_for_another_map() {
        let result = load_repo("empty-16-16.map", SCENARIO, 1).await;
        assert!(matches!(result, Err(AppError::BadRequest(_))));
    }

    #[tokio::test]
    async fn rejects_bad_agent_counts() {
        for num_agents in [0, usize::MAX] {
            let result = load_repo(MAP, SCENARIO, num_agents).await;
            assert!(matches!(result, Err(AppError::BadRequest(_))));
        }
    }
}
