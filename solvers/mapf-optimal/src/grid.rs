use std::collections::VecDeque;

/// Index into the grid, row by row
pub type Cell = u32;
/// Position at every time step. The agent stays at the last one.
pub type Path = Vec<Cell>;

pub const UNREACHABLE: u16 = u16::MAX;

pub struct Grid {
    neighbours: Vec<[Cell; 4]>,
    degree: Vec<u8>,
}

impl Grid {
    pub fn new(width: usize, free: &[bool]) -> Self {
        let mut neighbours = vec![[0; 4]; free.len()];
        let mut degree = vec![0; free.len()];
        for cell in (0..free.len()).filter(|&cell| free[cell]) {
            let x = cell % width;
            let around = [
                (x > 0).then(|| cell - 1),
                (x + 1 < width).then(|| cell + 1),
                cell.checked_sub(width),
                Some(cell + width),
            ];
            for n in around.into_iter().flatten() {
                if free.get(n) == Some(&true) {
                    neighbours[cell][degree[cell] as usize] = n as Cell;
                    degree[cell] += 1;
                }
            }
        }
        Self { neighbours, degree }
    }

    /// From the cells next to each cell. Those that don't exist are left out.
    pub fn from_neighbours(cells: &[[Cell; 4]]) -> Self {
        let mut grid = Self {
            neighbours: vec![[0; 4]; cells.len()],
            degree: vec![0; cells.len()],
        };
        for (cell, around) in cells.iter().enumerate() {
            for &n in around.iter().filter(|&&n| (n as usize) < cells.len()) {
                grid.neighbours[cell][grid.degree[cell] as usize] = n;
                grid.degree[cell] += 1;
            }
        }
        grid
    }

    pub fn neighbours(&self, cell: Cell) -> &[Cell] {
        &self.neighbours[cell as usize][..self.degree[cell as usize] as usize]
    }

    /// Where an agent can be one step later: next to the cell or still there
    pub fn moves(&self, cell: Cell) -> impl Iterator<Item = Cell> + '_ {
        self.neighbours(cell).iter().copied().chain([cell])
    }

    /// Steps from a cell to every other, without entering the blocked ones
    pub fn distances(&self, from: Cell, blocked: &[Cell]) -> Vec<u16> {
        let mut distance = vec![UNREACHABLE; self.neighbours.len()];
        distance[from as usize] = 0;
        let mut queue = VecDeque::from([from]);
        while let Some(cell) = queue.pop_front() {
            let next = distance[cell as usize] + 1;
            assert!(next < UNREACHABLE, "map too large");
            for &n in self.neighbours(cell) {
                if distance[n as usize] == UNREACHABLE && !blocked.contains(&n) {
                    distance[n as usize] = next;
                    queue.push_back(n);
                }
            }
        }
        distance
    }
}

pub fn position(path: &Path, time: usize) -> Cell {
    path[time.min(path.len() - 1)]
}

pub fn cost(path: &Path) -> u32 {
    path.len() as u32 - 1
}
