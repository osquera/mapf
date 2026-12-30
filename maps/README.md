# Maps

The maps in `mapf-map` and most of their scenarios are from Nathan Sturtevant's
[Moving AI Lab](https://movingai.com/benchmarks/), who makes them available under the
[Open Data Commons Attribution License](https://opendatacommons.org/licenses/by/1-0/).

- Most are the [MAPF benchmarks](https://movingai.com/benchmarks/mapf/index.html), described in
  Stern et al., [Multi-Agent Pathfinding: Definitions, Variants, and Benchmarks](https://arxiv.org/abs/1906.08291),
  SoCS 2019.
- `London_0_512`, `NewYork_0_512`, `AcrosstheCape` and `GhostTown` are from the
  [2D grid benchmarks](https://movingai.com/benchmarks/grids.html), described in Sturtevant,
  [Benchmarks for Grid-Based Pathfinding](https://doi.org/10.1109/TCIAIG.2012.2197681), IEEE
  Transactions on Computational Intelligence and AI in Games, 2012. They have no multi-agent
  scenarios, so we generated those with `solvers/mapf-core/examples/generate_scenarios.rs`.
