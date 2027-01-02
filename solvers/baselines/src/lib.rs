//! Simple versions of well-known MAPF algorithms. Each has a `solve` function, which
//! `examples/` turns into a WebAssembly component.

pub mod astar;
pub mod cbs;
mod collisions;
pub mod ecbs;
mod focal;
pub mod lacam;
pub mod lns;
pub mod pbs;
pub mod pibt;
mod plan;
pub mod prioritized;
mod table;
mod world;

pub use world::{Path, World, NO};

/// Implements `solvers/wit/mapf-solver.wit` with a function that takes a `World`.
#[macro_export]
macro_rules! component {
    ($solve:path) => {
        wit_bindgen::generate!({ path: "../wit", world: "mapf-solver" });
        use mapf::solver::types::{Coordinate, Path};

        struct Solver;

        impl exports::mapf::solver::solver::Guest for Solver {
            fn solve(
                map: Vec<u8>,
                width: u32,
                _height: u32,
                starts: Vec<Coordinate>,
                goals: Vec<Coordinate>,
            ) -> Result<Vec<Path>, String> {
                let tiles = |cells: Vec<Coordinate>| -> Vec<u32> {
                    cells.iter().map(|c| c.y * width + c.x).collect()
                };
                let mut world =
                    $crate::World::new(&map, width as usize, &tiles(starts), &tiles(goals));
                let paths = $solve(&mut world).ok_or("no solution found")?;
                let coordinate = |&cell: &u32| {
                    let tile = world.tiles[cell as usize];
                    Coordinate {
                        x: tile % width,
                        y: tile / width,
                    }
                };
                Ok(paths
                    .iter()
                    .map(|path| Path {
                        steps: path.iter().map(coordinate).collect(),
                    })
                    .collect())
            }
        }

        export!(Solver);
    };
}
