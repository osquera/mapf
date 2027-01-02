# Baseline solvers

Our own simple versions of well-known algorithms, to compare other solvers with. They
aren't the code of the papers' authors, so they don't show how good a method can be.

| Solver | Method | Paper | Gives up when |
|---|---|---|---|
| `lacam` | Search over the positions of all agents | Okumura, 2023 | Out of instructions |
| `lns` | Improves a first solution, a few agents at a time | Li et al., 2021 | Out of instructions |
| `pibt` | One step at a time, without search | Okumura et al., 2019 | Agents get stuck |
| `prioritized` | One agent after the other | Erdmann and Lozano-Pérez, 1987 | No order works in time |
| `pbs` | Searches for who gives way to whom | Ma et al., 2019 | No priorities work |
| `ecbs` | Resolves collisions, within 10% of the best cost | Barer et al., 2014 | Out of instructions |
| `astar` | Search over the positions of all agents, only optimal solutions | Standley, 2010 | Out of memory or instructions |
| `astar_manhattan` | The same, but its estimates ignore walls | Standley, 2010 | Out of memory or instructions |
| `cbs` | Resolves collisions, only optimal solutions | Sharon et al., 2012 | Out of instructions |

Each is a file in `src/` with a `solve` function. `cbs` uses
[mapf-optimal](../mapf-optimal), which also finds the lowest possible costs for the
leaderboard. The files in `examples/` turn them into WebAssembly components.

## Build and test

From the root of the repository:

```bash
cargo test -p baselines
rustup target add wasm32-wasip2
cargo build --profile solver -p baselines --examples --target wasm32-wasip2
cargo run --release -p mapf-server -- test target/wasm32-wasip2/solver/examples/lns.wasm empty
```

To start a solver of your own, the [starter projects](../../starters) are simpler.
