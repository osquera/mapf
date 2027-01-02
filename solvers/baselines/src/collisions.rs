//! Collisions between finished paths, for the searches that start with them

use crate::world::Path;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Collision {
    /// Both are at a cell at a time, before either has stopped for good
    Meet { cell: u32, time: u32 },
    /// The first goes from one cell to the other and arrives at a time, while the
    /// second goes the other way
    Swap { from: u32, to: u32, time: u32 },
    /// The agent (0 or 1) has stopped at a cell where the other comes by at a time
    Parked { agent: usize, cell: u32, time: u32 },
}

fn at(path: &Path, time: usize) -> u32 {
    path[time.min(path.len() - 1)]
}

/// The first collision of two paths
pub fn collision(p: &Path, q: &Path) -> Option<Collision> {
    for time in 0..p.len().max(q.len()) {
        let (a, b) = (at(p, time), at(q, time));
        if a == b {
            let (cell, time) = (a, time as u32);
            let parked = [p, q].map(|path| time >= path.len() as u32 - 1);
            return Some(match parked {
                [true, false] => Collision::Parked {
                    agent: 0,
                    cell,
                    time,
                },
                [false, true] => Collision::Parked {
                    agent: 1,
                    cell,
                    time,
                },
                _ => Collision::Meet { cell, time },
            });
        }
        if time > 0 && a == at(q, time - 1) && b == at(p, time - 1) {
            return Some(Collision::Swap {
                from: b,
                to: a,
                time: time as u32,
            });
        }
    }
    None
}

/// Update the colliding pairs after the path of an agent has changed
pub fn update_pairs<P: AsRef<Path>>(pairs: &mut Vec<(u32, u32)>, paths: &[P], agent: usize) {
    let agent = agent as u32;
    pairs.retain(|&(a, b)| a != agent && b != agent);
    for other in (0..paths.len() as u32).filter(|&other| other != agent) {
        let path = |agent: u32| paths[agent as usize].as_ref();
        if collision(path(agent), path(other)).is_some() {
            pairs.push((agent.min(other), agent.max(other)));
        }
    }
}
