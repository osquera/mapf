//! Runs every solver on small levels, and checks the paths by the rules of the contract.

use std::{collections::HashSet, fs};

use baselines::{astar, cbs, ecbs, lacam, lns, pbs, pibt, prioritized, Path, World};
use mapf_core::{GridMap, Scenario};

type Solve = fn(&mut World) -> Option<Vec<Path>>;

fn world(map: &str, agents: usize) -> World {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../maps/mapf-map");
    let read = |file: String| fs::read_to_string(format!("{dir}/{file}")).unwrap();
    let scenario = Scenario::parse(&read(format!("scen-even/{map}-even-1.scen"))).unwrap();
    let map = GridMap::parse(&read(format!("{map}.map"))).unwrap();
    let (starts, goals) = scenario.agents();
    let tiles = |cells: &[(u32, u32)]| -> Vec<u32> {
        let cells = cells.iter().take(agents);
        cells.map(|(x, y)| y * map.width() + x).collect()
    };
    World::new(
        &map.to_bytes(),
        map.width() as usize,
        &tiles(&starts),
        &tiles(&goals),
    )
}

/// Sum of costs of a valid solution
fn check(world: &World, paths: &[Path]) -> usize {
    assert_eq!(paths.len(), world.agents());
    for (agent, path) in paths.iter().enumerate() {
        assert_eq!(path[0], world.starts[agent]);
        assert_eq!(path[path.len() - 1], world.goals[agent]);
        for step in path.windows(2) {
            let near = world.neighbours[step[0] as usize].contains(&step[1]);
            assert!(near || step[0] == step[1]);
        }
    }
    let at = |agent: usize, time: usize| paths[agent][time.min(paths[agent].len() - 1)];
    for time in 0..paths.iter().map(Vec::len).max().unwrap() {
        let agents = 0..paths.len();
        let cells: HashSet<u32> = agents.clone().map(|a| at(a, time)).collect();
        assert_eq!(cells.len(), paths.len(), "two agents meet");
        let moves = agents.map(|a| (at(a, time), at(a, time + 1)));
        let moves: HashSet<(u32, u32)> = moves.filter(|(from, to)| from != to).collect();
        assert!(moves.iter().all(|&(from, to)| !moves.contains(&(to, from))));
    }
    paths.iter().map(|path| path.len() - 1).sum()
}

#[test]
fn solutions_are_valid() {
    let solvers: [(&str, Solve); 8] = [
        ("astar", astar::solve_exact),
        ("cbs", cbs::solve),
        ("ecbs", ecbs::solve),
        ("lacam", lacam::solve),
        ("lns", lns::solve),
        ("pbs", pbs::solve),
        ("pibt", pibt::solve),
        ("prioritized", prioritized::solve),
    ];
    for (map, agents) in [
        ("empty-8-8", 10),
        ("random-32-32-20", 30),
        ("room-32-32-4", 10),
    ] {
        let best = {
            let mut world = world(map, agents);
            let paths = cbs::solve(&mut world).unwrap();
            check(&world, &paths)
        };
        for (name, solve) in solvers {
            let mut world = world(map, agents);
            let paths = solve(&mut world).unwrap_or_else(|| panic!("{name} failed on {map}"));
            let cost = check(&world, &paths);
            assert!(cost >= best, "{name} beats the optimum on {map}");
            if name == "astar" {
                assert_eq!(cost, best, "{name} on {map}");
            }
            if name == "ecbs" {
                assert!(cost as f64 <= 1.1 * best as f64, "{cost} on {map}");
            }
        }
    }
}

#[test]
fn crowds_are_solved() {
    for (name, solve) in [("lacam", lacam::solve as Solve), ("lns", lns::solve)] {
        let mut world = world("random-32-32-20", 90);
        let paths = solve(&mut world).unwrap_or_else(|| panic!("{name} failed"));
        check(&world, &paths);
    }
}

/// Without the walls in its estimates, A* only solves small problems
#[test]
fn estimates_do_not_change_the_cost() {
    for map in ["empty-8-8", "random-32-32-20", "room-32-32-4"] {
        let costs = [cbs::solve, astar::solve_exact, astar::solve_manhattan].map(|solve| {
            let mut world = world(map, 10);
            let paths = solve(&mut world).unwrap();
            check(&world, &paths)
        });
        assert_eq!(costs, [costs[0]; 3], "{map}");
    }
}
