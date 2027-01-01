use wasm_bindgen::prelude::*;

/// Starts and goals are positions in `tiles`. Returns the paths after each other,
/// each as its length followed by its cells.
#[wasm_bindgen]
pub fn solve(
    tiles: &[u8],
    width: usize,
    starts: &[usize],
    goals: &[usize],
) -> Result<Vec<usize>, JsError> {
    let agents: Vec<_> = starts.iter().copied().zip(goals.iter().copied()).collect();
    let paths = crate::solve(tiles, width, &agents).map_err(|e| JsError::new(&e))?;
    let with_length = |path: Vec<usize>| std::iter::once(path.len()).chain(path);
    Ok(paths.into_iter().flat_map(with_length).collect())
}
