# Starter projects

Two small solvers to build on, in Rust and C++. Both find each agent's shortest path,
but don't avoid collisions yet, so they only solve the easiest levels.

The rules and limits are in [mapf-solver.wit](../solvers/wit/mapf-solver.wit).

## Rust

Edit `rust/src/lib.rs`, then build `rust/target/wasm32-wasip2/release/my_solver.wasm`:

```bash
cd starters/rust
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
```

## C++

Unpack the [WASI SDK](https://github.com/WebAssembly/wasi-sdk/releases) (tested with
version 35), edit `cpp/solver.cpp`, then build `cpp/solver.wasm`:

```bash
cd starters/cpp
make WASI_SDK=/path/to/wasi-sdk
```

- C++ exceptions and `std::thread` aren't available.
- To use SIMD, add `-msimd128` to `CXXFLAGS`.
- Add more source files, or `-I` for header-only libraries, in the `Makefile`.

`cpp/bindings` is generated from the contract. After a contract change, update it with
[wit-bindgen](https://github.com/bytecodealliance/wit-bindgen) 0.64:
`wit-bindgen c ../../solvers/wit --world mapf-solver --out-dir bindings`

## Test it on your own machine

This uses the server's own limits, rules and scoring, and needs Rust but no database.
From the root of the repository:

```bash
cargo run --release -p mapf-server -- test path/to/solver.wasm empty
```

The last word is the group of levels: `empty`, `random`, `room`, `maze`, `warehouse`,
`city` or `game`. Leave it out to run them all, which gives the score you would get on
the overall leaderboard.

## License

The starters and [mapf-solver.wit](../solvers/wit/mapf-solver.wit) are under the
[MIT license](LICENSE), so your solver can have any license you like, or stay private.
