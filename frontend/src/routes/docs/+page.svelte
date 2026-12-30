<script>
    // Simple docs page
</script>

<div class="docs-container">
    <h1>Documentation & Roadmap</h1>

    <section>
        <h2>Workflows & Architecture</h2>
        <p>
            The MAPF Arena is built using <strong>SvelteKit</strong> (frontend) and <strong>Rust</strong> (solvers), 
            orchestrated by a <code>Taskfile.yaml</code> in the root.
        </p>

        <h3>Key Commands</h3>
        <ul>
            <li><code>task dev</code>: Starts the frontend development server.</li>
            <li><code>task test</code>: Runs all tests (Rust unit tests, Frontend unit tests, and E2E tests).</li>
            <li><code>task build:wasm</code>: Compiles the built-in Rust solver (`mapf-astar`) to WASM.</li>
            <li><code>task build:test-component</code>: Compiles the example Component Model solver.</li>
        </ul>

        <h3>Architecture</h3>
        <p>
            There are two kinds of solvers:
        </p>
        <ol>
            <li>
                <strong>Built-in Solver (wasm-bindgen)</strong>: The reference A* implementation runs in the browser using wasm-bindgen.
            </li>
            <li>
                <strong>Custom Solvers (Component Model)</strong>: User-uploaded WASM Components (.wasm files) are verified on the backend server using Wasmtime. Custom solvers cannot run in the browser on Cloudflare Pages.
            </li>
        </ol>
    </section>

    <section id="solver">
        <h2>Solver Contract</h2>
        <p>
            A solver is a <strong>WebAssembly component</strong> that implements
            <a href="https://github.com/osquera/mapf/blob/main/solvers/wit/mapf-solver.wit"><code>mapf-solver.wit</code></a>. Each level is one call to its <code>solve</code> function:
        </p>
        <pre>solve: func(
    map-data: list&lt;u8&gt;,         // Row by row. 1 = free, 0 = blocked.
    width: u32,
    height: u32,
    starts: list&lt;coordinate&gt;,   // One &#123;x, y&#125; per agent
    goals: list&lt;coordinate&gt;     // In the same order
) -> result&lt;solution, string&gt;;  // One path per agent, or an error message</pre>

        <h3>Map and agents</h3>
        <ul>
            <li><code>x</code> counts from the left and <code>y</code> from the top, both from 0. Cell <code>&#123;x, y&#125;</code> is <code>map-data[y * width + x]</code>.</li>
            <li>Every start and goal is a free cell. No two agents share a start, and no two share a goal. An agent may start at its goal.</li>
        </ul>

        <h3>Paths</h3>
        <ul>
            <li>Return exactly one path per agent, in the same order as <code>starts</code>.</li>
            <li>A path lists the agent's cell at every timestep. It begins with the start and ends with the goal. An agent that starts at its goal has a path of one cell.</li>
            <li>In each timestep an agent moves one cell up, down, left or right, or waits by repeating its cell. There are no diagonal moves.</li>
            <li>Two agents may never be in the same cell at the same time, or swap cells in one timestep. An agent may enter a cell that another one leaves in the same timestep.</li>
            <li>Paths can have different lengths. An agent whose path has ended stays at its goal, where others can still collide with it.</li>
        </ul>
        <p>Breaking any of these rules means the level isn't solved.</p>

        <h3>Limits</h3>
        <ul>
            <li>Per level: 10 billion instructions, 512 MB of memory, and 30 seconds including the time to load the solver.</li>
            <li>The file can be at most 10 MB.</li>
            <li>There are no files, network, arguments or environment variables. Anything printed is thrown away.</li>
            <li>Every level gets a fresh copy of the solver, so nothing can be kept between levels.</li>
            <li>Give the same answer every time: don't depend on the clock or on random numbers without a fixed seed.</li>
        </ul>

        <h3>Score</h3>
        <p>
            Each solved level gives up to 100 points: 50 for cost, 20 if the cost is known to be the lowest possible, and 30 for using few instructions.
            Cost is the sum over all agents of the timestep at which they reach their goal for good, including time spent waiting.
        </p>
    </section>

    <section>
        <h2>How to Build a Solver (Rust)</h2>
        <ol>
            <li>
                <strong>Create a project</strong> with a copy of the contract:
                <pre>cargo new --lib my-solver && cd my-solver
cargo add wit-bindgen@0.64
mkdir wit
curl -o wit/mapf-solver.wit https://raw.githubusercontent.com/osquera/mapf/main/solvers/wit/mapf-solver.wit</pre>
            </li>
            <li>
                <strong>Build a library</strong> by adding this to <code>Cargo.toml</code>:
                <pre>[lib]
crate-type = ["cdylib"]</pre>
            </li>
            <li>
                <strong>Write the solver</strong> in <code>src/lib.rs</code>. This one finds shortest paths but doesn't avoid collisions yet:
                <pre>wit_bindgen::generate!(&#123; path: "wit", world: "mapf-solver" &#125;);

use std::collections::VecDeque;

use exports::mapf::solver::solver::Guest;
use mapf::solver::types::&#123;Coordinate, Path, Solution, Stats&#125;;

struct MySolver;

impl Guest for MySolver &#123;
    fn solve(
        map: Vec&lt;u8&gt;,
        width: u32,
        _height: u32,
        starts: Vec&lt;Coordinate&gt;,
        goals: Vec&lt;Coordinate&gt;,
    ) -&gt; Result&lt;Solution, String&gt; &#123;
        let mut paths = Vec::new();
        for (start, goal) in starts.iter().zip(&amp;goals) &#123;
            // TODO: avoid the other agents
            paths.push(shortest_path(&amp;map, width, start, goal).ok_or("no path")?);
        &#125;
        let cost = paths.iter().map(|p| p.steps.len() as u64 - 1).sum();
        Ok(Solution &#123; paths, cost &#125;)
    &#125;

    fn get_stats() -&gt; Option&lt;Stats&gt; &#123;
        None
    &#125;

    fn info() -&gt; String &#123;
        "My solver 0.1".to_string()
    &#125;
&#125;

/// Breadth-first search from the goal, then walk downhill from the start.
fn shortest_path(map: &amp;[u8], width: u32, start: &amp;Coordinate, goal: &amp;Coordinate) -&gt; Option&lt;Path&gt; &#123;
    let w = width as usize;
    let index = |c: &amp;Coordinate| c.y as usize * w + c.x as usize;
    let neighbours = |cell: usize| &#123;
        let x = cell % w;
        [
            (x &gt; 0).then(|| cell - 1),
            (x + 1 &lt; w).then(|| cell + 1),
            cell.checked_sub(w),
            Some(cell + w),
        ]
        .into_iter()
        .flatten()
        .filter(|&amp;n| map.get(n) == Some(&amp;1))
    &#125;;

    let mut distance = vec![u32::MAX; map.len()];
    distance[index(goal)] = 0;
    let mut queue = VecDeque::from([index(goal)]);
    while let Some(cell) = queue.pop_front() &#123;
        for n in neighbours(cell) &#123;
            if distance[n] == u32::MAX &#123;
                distance[n] = distance[cell] + 1;
                queue.push_back(n);
            &#125;
        &#125;
    &#125;

    let mut cell = index(start);
    if distance[cell] == u32::MAX &#123;
        return None;
    &#125;
    let mut cells = vec![cell];
    while distance[cell] &gt; 0 &#123;
        cell = neighbours(cell).find(|&amp;n| distance[n] &lt; distance[cell])?;
        cells.push(cell);
    &#125;
    let coordinate = |c: usize| Coordinate &#123; x: (c % w) as u32, y: (c / w) as u32 &#125;;
    Some(Path &#123; steps: cells.into_iter().map(coordinate).collect() &#125;)
&#125;

export!(MySolver);</pre>
            </li>
            <li>
                <strong>Compile it</strong>. The result is already a component:
                <pre>rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2</pre>
            </li>
            <li>
                <strong>Try it</strong> by uploading <code>target/wasm32-wasip2/release/my_solver.wasm</code> in the <a href="/arena">Arena</a>.
            </li>
        </ol>
        <p>Other languages that can build WebAssembly components work too.</p>
    </section>

    <section class="todo-section">
        <h2>Roadmap & Missing Features</h2>
        <div class="todo-list">
            <div class="todo-item done">
                <input type="checkbox" checked disabled />
                <span>Map & Scenario Selection (MovingAI format)</span>
            </div>
            <div class="todo-item done">
                <input type="checkbox" checked disabled />
                <span>Browser-based WASM Runner (Web Workers)</span>
            </div>
            <div class="todo-item done">
                <input type="checkbox" checked disabled />
                <span>Backend Server Verification with Wasmtime</span>
            </div>
            <div class="todo-item">
                <input type="checkbox" disabled />
                <span><strong>Backend Algorithm Support</strong>: Frontend sends `algorithm`/`heuristic` options, but Rust solvers currently ignore them.</span>
            </div>
            <div class="todo-item">
                <input type="checkbox" disabled />
                <span><strong>Large Map Optimization</strong>: Move map parsing (JS) to a worker thread to prevent UI freeze on large maps.</span>
            </div>
            <div class="todo-item">
                <input type="checkbox" disabled />
                <span><strong>Persistent Leaderboard</strong>: Connect the "Leaderboard" page to a backend API/Database.</span>
            </div>
        </div>
    </section>
</div>

<style>
    .docs-container {
        max-width: 800px;
        margin: 0 auto;
        padding: 2rem;
        color: #e0e0e0;
    }

    h1, h2, h3 {
        color: #fff;
    }

    h1 { margin-bottom: 2rem; border-bottom: 1px solid #333; padding-bottom: 1rem; }
    h2 { margin-top: 2rem; color: #64ffda; }
    
    section {
        background: #1e1e2f;
        padding: 1.5rem;
        border-radius: 8px;
        margin-bottom: 2rem;
    }

    ul, ol {
        margin-left: 1.5rem;
        line-height: 1.6;
    }

    code {
        background: #2a2a40;
        padding: 0.2rem 0.4rem;
        border-radius: 4px;
        font-family: 'Fira Code', monospace;
        color: #ff79c6;
    }

    pre {
        background: #111;
        padding: 1rem;
        border-radius: 6px;
        overflow-x: auto;
    }

    .todo-list {
        display: flex;
        flex-direction: column;
        gap: 0.5rem;
    }

    .todo-item {
        display: flex;
        align-items: flex-start;
        gap: 0.8rem;
        background: #252538;
        padding: 0.8rem;
        border-radius: 4px;
    }

    .todo-item.done {
        opacity: 0.6;
        text-decoration: line-through;
    }

    .todo-item input {
        margin-top: 0.3rem;
        accent-color: #64ffda;
    }
</style>
