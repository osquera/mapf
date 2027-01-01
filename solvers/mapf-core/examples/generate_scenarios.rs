//! Generates the `even` scenarios of maps that MovingAI has none for:
//!
//! ```sh
//! cargo run --release -p mapf-core --example generate_scenarios -- maps/mapf-map London_0_512
//! ```
//!
//! Like MovingAI's, they have 10 agents for each range of 4 path lengths, from
//! next door to across the map, in random order. The length is that of the shortest
//! path without diagonal moves. The same map always gives the same files.

use std::{collections::VecDeque, fmt::Write, fs, path::Path};

use mapf_core::GridMap;

const SCENARIOS: u64 = 2;
const PER_BUCKET: usize = 10;
const BUCKET_LENGTH: u32 = 4;
/// Give up on lengths that are hard to find after this many starts in a row
const MAX_MISSES: usize = 200;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, names @ ..] = args.as_slice() else {
        panic!("Usage: generate_scenarios <maps dir> <map name>...");
    };
    let dir = Path::new(dir);
    for name in names {
        let text = fs::read_to_string(dir.join(format!("{name}.map"))).expect("reading the map");
        let map = GridMap::parse(&text).expect("parsing the map");
        for n in 1..=SCENARIOS {
            let file = dir.join(format!("scen-even/{name}-even-{n}.scen"));
            assert!(!file.exists(), "{} already exists", file.display());
            let (scenario, agents) = generate(&map, name, n);
            fs::write(&file, scenario).expect("writing the scenario");
            println!("{}: {agents} agents", file.display());
        }
    }
}

fn generate(map: &GridMap, name: &str, n: u64) -> (String, usize) {
    let mut random = Random::new(&format!("{name}-{n}"));
    let tiles = map.to_bytes();
    let width = map.width() as usize;
    let free: Vec<usize> = (0..tiles.len()).filter(|&cell| tiles[cell] == 1).collect();

    let mut is_start = vec![false; tiles.len()];
    let mut is_goal = vec![false; tiles.len()];
    let mut agents: Vec<(u32, usize, usize)> = Vec::new();
    let mut in_bucket: Vec<usize> = Vec::new();
    let mut misses = 0;
    while misses < MAX_MISSES {
        misses += 1;
        let start = free[random.below(free.len())];
        if is_start[start] {
            continue;
        }
        let distance = distances(&tiles, width, start);
        let longest = distance.iter().flatten().max().copied().unwrap_or(0);
        in_bucket.resize(
            in_bucket.len().max((longest / BUCKET_LENGTH) as usize + 1),
            0,
        );

        let open: Vec<u32> = (0..=longest / BUCKET_LENGTH)
            .filter(|&bucket| in_bucket[bucket as usize] < PER_BUCKET)
            .collect();
        if open.is_empty() {
            continue;
        }
        let bucket = open[random.below(open.len())];
        let goals: Vec<usize> = (0..tiles.len())
            .filter(|&cell| !is_goal[cell] && cell != start)
            .filter(|&cell| distance[cell].is_some_and(|d| d / BUCKET_LENGTH == bucket))
            .collect();
        if goals.is_empty() {
            continue;
        }
        let goal = goals[random.below(goals.len())];
        is_start[start] = true;
        is_goal[goal] = true;
        in_bucket[bucket as usize] += 1;
        agents.push((distance[goal].unwrap(), start, goal));
        misses = 0;
    }

    // Levels use the first agents, which should be a mix of lengths
    for i in (1..agents.len()).rev() {
        agents.swap(i, random.below(i + 1));
    }
    let mut scenario = String::from("version 1\n");
    for &(length, start, goal) in &agents {
        let bucket = length / BUCKET_LENGTH;
        let (sx, sy, gx, gy) = (start % width, start / width, goal % width, goal / width);
        writeln!(
            scenario,
            "{bucket}\t{name}.map\t{width}\t{}\t{sx}\t{sy}\t{gx}\t{gy}\t{length}",
            map.height()
        )
        .unwrap();
    }
    (scenario, agents.len())
}

/// Steps from `start` to every cell, `None` where it can't be reached
fn distances(tiles: &[u8], width: usize, start: usize) -> Vec<Option<u32>> {
    let mut distance = vec![None; tiles.len()];
    distance[start] = Some(0);
    let mut queue = VecDeque::from([(start, 0)]);
    while let Some((cell, d)) = queue.pop_front() {
        let x = cell % width;
        let neighbours = [
            (x > 0).then(|| cell - 1),
            (x + 1 < width).then(|| cell + 1),
            cell.checked_sub(width),
            Some(cell + width),
        ];
        for n in neighbours.into_iter().flatten() {
            if tiles.get(n) == Some(&1) && distance[n].is_none() {
                distance[n] = Some(d + 1);
                queue.push_back((n, d + 1));
            }
        }
    }
    distance
}

/// SplitMix64, so the files don't depend on the version of a library
struct Random(u64);

impl Random {
    fn new(seed: &str) -> Self {
        // FNV-1a
        let hash = |h: u64, b: u8| (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
        Self(seed.bytes().fold(0xcbf29ce484222325, hash))
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}
