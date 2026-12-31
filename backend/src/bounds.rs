//! The best possible costs of the ranked levels, found by `solvers/mapf-optimal`.

use std::{collections::HashMap, sync::LazyLock};

/// Scenario, number of agents, cost, and whether that is `optimal` or `at least`
const BOUNDS: &str = include_str!("bounds.tsv");

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bound {
    /// No solution costs less
    pub cost: i64,
    /// Whether there is a solution with this cost
    pub reachable: bool,
}

static LEVELS: LazyLock<HashMap<(&str, usize), Bound>> = LazyLock::new(|| {
    let parse = |line: &'static str| {
        let mut fields = line.split('\t');
        let level = (fields.next()?, fields.next()?.parse().ok()?);
        let cost = fields.next()?.parse().ok()?;
        let reachable = match fields.next()? {
            "optimal" => true,
            "at least" => false,
            _ => return None,
        };
        Some((level, Bound { cost, reachable }))
    };
    let parse = |line| parse(line).unwrap_or_else(|| panic!("Bad line in bounds.tsv: {line}"));
    BOUNDS.lines().map(parse).collect()
});

/// `None` if nobody has looked for it, which is fine but gives less precise scores.
pub fn find(scenario_id: &str, num_agents: usize) -> Option<Bound> {
    let scenario = scenario_id
        .strip_prefix("scen-even/")?
        .strip_suffix(".scen")?;
    LEVELS.get(&(scenario, num_agents)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{benchmark, scoring, suites};
    use std::path::Path;

    #[tokio::test]
    async fn every_level_has_a_bound() {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map"));
        for ladder in suites::find(1, suites::ALL).unwrap().ladders {
            for n in ladder.agent_counts {
                let bound = find(&ladder.scenario_id, n).expect("run solvers/mapf-optimal");
                if n > 10 {
                    continue; // takes too long to check
                }
                let problem = benchmark::load(dir, &ladder.map_name, &ladder.scenario_id, n).await;
                let simple = scoring::lower_bound(&problem.unwrap()).unwrap();
                assert!(bound.cost >= simple, "{} {n}", ladder.scenario_id);
            }
        }
        assert_eq!(find("scen-even/empty-8-8-even-1.scen", 7), None);
    }

    /// Changing them changes the scores of a released version, so solvers that ran
    /// before and after could no longer be compared.
    #[test]
    fn released_bounds_never_change() {
        use sha2::{Digest, Sha256};
        let digest = format!("{:x}", Sha256::digest(BOUNDS));
        assert_eq!(&digest[..16], "c3ef2221cb607dd8");
    }
}
