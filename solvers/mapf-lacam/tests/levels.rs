use std::{collections::HashSet, fs};

use mapf_core::{GridMap, Scenario};
use mapf_lacam::{solve, Cell};

fn check(tiles: &[u8], width: usize, agents: &[(Cell, Cell)], paths: &[Vec<Cell>]) {
    assert_eq!(paths.len(), agents.len());
    for (path, &(start, goal)) in paths.iter().zip(agents) {
        assert_eq!((path[0], path[path.len() - 1]), (start, goal));
        for (&a, &b) in path.iter().zip(&path[1..]) {
            let (dx, dy) = (
                (a % width).abs_diff(b % width),
                (a / width).abs_diff(b / width),
            );
            assert!(dx + dy <= 1 && tiles[b] == 1);
        }
    }
    let at = |path: &Vec<Cell>, t: usize| path[t.min(path.len() - 1)];
    for t in 0..paths.iter().map(Vec::len).max().unwrap() {
        let cells: HashSet<Cell> = paths.iter().map(|p| at(p, t)).collect();
        assert_eq!(cells.len(), paths.len(), "collision at {t}");
        let moves: HashSet<_> = paths.iter().map(|p| (at(p, t), at(p, t + 1))).collect();
        assert!(
            moves
                .iter()
                .all(|&(a, b)| a == b || !moves.contains(&(b, a))),
            "agents trade cells at {t}"
        );
    }
}

/// Solve the start of a scenario, or return `None` if it has too few agents.
fn level(map: &str, scenario: u32, num_agents: usize) -> Option<Result<(), String>> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../maps/mapf-map");
    let read = |path: String| fs::read_to_string(path).unwrap();
    let grid = GridMap::parse(&read(format!("{dir}/{map}.map"))).unwrap();
    let scenario = read(format!("{dir}/scen-even/{map}-even-{scenario}.scen"));
    let scenario = Scenario::parse(&scenario).unwrap();
    let width = grid.width() as usize;
    let cell = |x: u32, y: u32| y as usize * width + x as usize;
    let agents: Vec<_> = scenario
        .entries()
        .get(..num_agents)?
        .iter()
        .map(|e| (cell(e.start_x, e.start_y), cell(e.goal_x, e.goal_y)))
        .collect();
    let tiles = grid.to_bytes();
    Some(solve(&tiles, width, &agents).map(|paths| check(&tiles, width, &agents, &paths)))
}

#[test]
fn solves_levels() {
    for (map, num_agents) in [
        ("empty-8-8", 30),
        ("random-32-32-20", 90),
        ("room-32-32-4", 90),
        ("maze-32-32-4", 30),
        ("warehouse-10-20-10-2-1", 300),
    ] {
        level(map, 1, num_agents).unwrap().unwrap();
    }
}

#[test]
fn lets_agents_pass_each_other_in_a_corridor() {
    // A corridor with room to pass in the middle
    let tiles = [1, 1, 1, 1, 1, 0, 0, 1, 0, 0];
    let agents = [(0, 4), (4, 0)];
    check(&tiles, 5, &agents, &solve(&tiles, 5, &agents).unwrap());
}

#[test]
fn explains_what_is_wrong() {
    let corridor = [1, 1, 1];
    for (agents, expected) in [
        (&[(0, 2), (2, 0)][..], "no solution"),
        (&[(0, 2), (1, 2)], "same goal"),
        (&[(0, 1), (0, 2)], "same start"),
        (&[(0, 9)], "not on a free cell"),
    ] {
        let error = solve(&corridor, 3, agents).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    let error = solve(&[1, 0, 1], 3, &[(0, 2)]).unwrap_err();
    assert!(error.contains("can't reach"), "{error}");
}

/// Shows which levels are quick enough for the browser:
/// `cargo test --release -p mapf-lacam -- --ignored --nocapture`
#[test]
#[ignore]
fn all_levels() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../maps/mapf-map");
    let mut maps: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|f| {
            Some(
                f.unwrap()
                    .file_name()
                    .to_str()?
                    .strip_suffix(".map")?
                    .to_string(),
            )
        })
        .collect();
    maps.sort();
    std::thread::scope(|scope| {
        for chunk in maps.chunks(maps.len().div_ceil(6)) {
            scope.spawn(move || {
                for map in chunk {
                    for num_agents in [10, 30, 90, 300] {
                        let start = std::time::Instant::now();
                        if let Some(result) = level(map, 1, num_agents) {
                            println!("{map} {num_agents}: {result:?} {:.2?}", start.elapsed());
                            if result.is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    });
}
