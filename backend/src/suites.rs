//! The levels solvers are ranked on. A submission always covers a whole suite,
//! so a solver can't be tuned to a single level.
//!
//! To add levels, add a version to `VERSIONS` and run `mapf-server release-levels`.
//! Never change a released version, since that makes its scores incomparable.

use serde::{Deserialize, Serialize};

/// Suite containing every map.
pub const ALL: &str = "all";

struct Version {
    /// Group names and their maps
    groups: &'static [(&'static str, &'static [&'static str])],
    agent_counts: fn(map: &str) -> &'static [usize],
}

/// Version 1 comes first.
const VERSIONS: &[Version] = &[
    Version {
        groups: GROUPS_V1,
        agent_counts: |map| match map {
            // Limited by the number of agents in the map's scenarios
            "empty-8-8" => &[10, 30],
            "empty-16-16" | "random-32-32-10" | "random-32-32-20" | "random-64-64-10"
            | "random-64-64-20" | "room-32-32-4" | "maze-32-32-2" | "maze-32-32-4" | "den312d" => {
                &[10, 30, 90]
            }
            "empty-48-48"
            | "maze-128-128-1"
            | "maze-128-128-2"
            | "maze-128-128-10"
            | "warehouse-20-40-10-2-2"
            | "Paris_1_256"
            | "brc202d"
            | "lak303d"
            | "orz900d"
            | "w_woundedcoast"
            | "London_0_512"
            | "NewYork_0_512"
            | "AcrosstheCape"
            | "GhostTown" => &[10, 30, 90, 300, 1000],
            _ => &[10, 30, 90, 300],
        },
    },
    #[cfg(feature = "e2e")]
    Version {
        groups: GROUPS_V1,
        agent_counts: |_| &[2, 20],
    },
];

/// Newest version. It is only used once it has been released.
pub const LATEST: i32 = VERSIONS.len() as i32;

const GROUPS_V1: &[(&str, &[&str])] = &[
    (
        "empty",
        &["empty-8-8", "empty-16-16", "empty-32-32", "empty-48-48"],
    ),
    (
        "random",
        &[
            "random-32-32-10",
            "random-32-32-20",
            "random-64-64-10",
            "random-64-64-20",
        ],
    ),
    ("room", &["room-32-32-4", "room-64-64-8", "room-64-64-16"]),
    (
        "maze",
        &[
            "maze-32-32-2",
            "maze-32-32-4",
            "maze-128-128-1",
            "maze-128-128-2",
            "maze-128-128-10",
        ],
    ),
    (
        "warehouse",
        &[
            "warehouse-10-20-10-2-1",
            "warehouse-10-20-10-2-2",
            "warehouse-20-40-10-2-1",
            "warehouse-20-40-10-2-2",
        ],
    ),
    ("city", &["Berlin_1_256", "Boston_0_256", "Paris_1_256"]),
    (
        "game",
        &[
            "brc202d",
            "den312d",
            "den520d",
            "ht_chantry",
            "ht_mansion_n",
            "lak303d",
            "lt_gallowstemplar_n",
            "orz900d",
            "ost003d",
            "w_woundedcoast",
        ],
    ),
    (
        "large",
        &[
            "London_0_512",
            "NewYork_0_512",
            "AcrosstheCape",
            "GhostTown",
        ],
    ),
];

const SCENARIOS_PER_MAP: usize = 2;

/// One scenario at increasing agent counts; each count is a level. A solver
/// that fails one is not run on the larger ones.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ladder {
    pub map_name: String,
    pub scenario_id: String,
    pub agent_counts: Vec<usize>,
}

/// Work queued for a submission.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubmissionJob {
    Ladder(Ladder),
    /// Run the secret twins of these maps, see `secret.rs`
    SecretCheck {
        public_maps: Vec<String>,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Suite {
    pub name: &'static str,
    pub ladders: Vec<Ladder>,
}

impl Suite {
    pub fn level_count(&self) -> usize {
        self.ladders.iter().map(|l| l.agent_counts.len()).sum()
    }

    /// Everything to run for a submission, as stored in the job queue.
    pub fn jobs(&self) -> serde_json::Result<Vec<String>> {
        let ladders = self.ladders.iter().cloned().map(SubmissionJob::Ladder);
        let secret_check = SubmissionJob::SecretCheck {
            public_maps: self.map_names(),
        };
        ladders
            .chain([secret_check])
            .map(|job| serde_json::to_string(&job))
            .collect()
    }

    pub fn map_names(&self) -> Vec<String> {
        self.ladders.iter().map(|l| l.map_name.clone()).collect()
    }
}

/// Every suite of a version, starting with the one that covers all maps. Empty if
/// there is no such version.
pub fn list(version: i32) -> Vec<Suite> {
    let index = usize::try_from(version - 1).unwrap_or(usize::MAX);
    let Some(version) = VERSIONS.get(index) else {
        return Vec::new();
    };
    let groups: Vec<Suite> = version
        .groups
        .iter()
        .map(|&(name, maps)| Suite {
            name,
            ladders: maps.iter().flat_map(|map| ladders(version, map)).collect(),
        })
        .collect();
    let all = Suite {
        name: ALL,
        ladders: groups.iter().flat_map(|g| g.ladders.clone()).collect(),
    };
    std::iter::once(all).chain(groups).collect()
}

pub fn find(version: i32, name: &str) -> Option<Suite> {
    list(version).into_iter().find(|suite| suite.name == name)
}

/// The ladder that a level of any version is on.
pub fn find_level(scenario_id: &str, num_agents: usize) -> Option<Ladder> {
    (1..=LATEST)
        .filter_map(|version| find(version, ALL))
        .flat_map(|suite| suite.ladders)
        .find(|l| l.scenario_id == scenario_id && l.agent_counts.contains(&num_agents))
}

fn ladders<'a>(version: &'a Version, map: &'a str) -> impl Iterator<Item = Ladder> + 'a {
    (1..=SCENARIOS_PER_MAP).map(move |n| Ladder {
        map_name: format!("{map}.map"),
        scenario_id: format!("scen-even/{map}-even-{n}.scen"),
        agent_counts: (version.agent_counts)(map).to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashSet, path::Path};

    #[tokio::test]
    async fn every_level_exists() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map"));
        for ladder in (1..=LATEST).flat_map(|v| find(v, ALL).unwrap().ladders) {
            let most = *ladder.agent_counts.iter().max().unwrap();
            crate::benchmark::load(dir, &ladder.map_name, &ladder.scenario_id, most)
                .await
                .unwrap_or_else(|e| panic!("{ladder:?}: {e}"));
        }
    }

    #[tokio::test]
    async fn version_1_uses_every_agent_count_that_fits() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map"));
        for ladder in find(1, ALL).unwrap().ladders {
            let mut fits = Vec::new();
            for n in [10, 30, 90, 300, 1000] {
                if crate::benchmark::load(dir, &ladder.map_name, &ladder.scenario_id, n)
                    .await
                    .is_ok()
                {
                    fits.push(n);
                }
            }
            assert_eq!(ladder.agent_counts, fits, "{}", ladder.scenario_id);
        }
    }

    #[test]
    fn all_covers_every_map_once() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map");
        let files: HashSet<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.ends_with(".map"))
            .collect();

        let all = find(LATEST, ALL).unwrap();
        assert_eq!(all.ladders.len(), files.len() * SCENARIOS_PER_MAP);
        assert_eq!(all.map_names().into_iter().collect::<HashSet<_>>(), files);
        assert!(find(LATEST, "nope").is_none());
        assert!(find(LATEST + 1, ALL).is_none());
        assert!(find(0, ALL).is_none());

        assert!(find_level("scen-even/empty-8-8-even-1.scen", 30).is_some());
        assert!(find_level("scen-even/empty-8-8-even-1.scen", 31).is_none());
        assert!(find_level("scen-even/empty-8-8-even-3.scen", 30).is_none());
    }

    /// If this fails, add a new version instead of changing a released one.
    #[test]
    fn released_versions_never_change() {
        use sha2::{Digest, Sha256};
        let digest = |v| {
            let suites = serde_json::to_string(&list(v)).unwrap();
            format!("{:x}", Sha256::digest(suites))[..16].to_string()
        };
        assert_eq!(digest(1), "113546520fdcad19");
    }
}
