<script lang="ts">
	import { BACKEND_URL } from '$lib/api';

	const SECTIONS = [
		{ id: 'solver', title: 'Interface' },
		{ id: 'map', title: 'Map and agents' },
		{ id: 'paths', title: 'Paths' },
		{ id: 'limits', title: 'Limits' },
		{ id: 'score', title: 'Score' },
		{ id: 'build', title: 'Build a solver' },
		{ id: 'scripts', title: 'Submit from a script' }
	];

	// Must match backend/src/scoring.rs
	const SPEED_POINTS = [
		['1 million', '27.7'],
		['10 million', '22.2'],
		['100 million', '15.0'],
		['1 billion', '7.5'],
		['10 billion or more', '0.0']
	];
</script>

<svelte:head>
	<title>Docs · mapf.dev</title>
</svelte:head>

{#snippet heading(id: string)}
	<h2 {id}>{SECTIONS.find((section) => section.id === id)?.title}</h2>
{/snippet}

<h1 class="text-3xl font-semibold tracking-tight">Docs</h1>
<p class="mt-3 max-w-2xl text-muted">
	What a solver gets, what it has to return, and how it is scored.
</p>

<div class="mt-10 grid grid-cols-1 gap-10 lg:grid-cols-[11rem_minmax(0,42rem)] lg:gap-16">
	<nav aria-label="On this page" class="lg:sticky lg:top-8 lg:self-start">
		<ul class="flex flex-wrap gap-x-5 gap-y-2 text-sm lg:flex-col">
			{#each SECTIONS as { id, title } (id)}
				<li><a href="#{id}">{title}</a></li>
			{/each}
		</ul>
	</nav>

	<article>
		{@render heading('solver')}
		<p>
			A solver is a <strong>WebAssembly component</strong> that implements
			<a href="https://github.com/osquera/mapf/blob/main/solvers/wit/mapf-solver.wit"
				><code>mapf-solver.wit</code></a
			>. Each level is one call to its <code>solve</code> function:
		</p>
		<pre>solve: func(
    map-data: list&lt;u8&gt;,         // Row by row. 1 = free, 0 = blocked.
    width: u32,
    height: u32,
    starts: list&lt;coordinate&gt;,   // One &#123;x, y&#125; per agent
    goals: list&lt;coordinate&gt;     // In the same order
) -> result&lt;list&lt;path&gt;, string&gt;;  // One path per agent, or an error message</pre>

		{@render heading('map')}
		<ul>
			<li>
				<code>x</code> counts from the left and <code>y</code> from the top, both from 0. Cell
				<code>&#123;x, y&#125;</code>
				is <code>map-data[y * width + x]</code>.
			</li>
			<li>
				Every start and goal is a free cell. No two agents share a start, and no two share a goal.
				An agent may start at its goal.
			</li>
		</ul>

		{@render heading('paths')}
		<ul>
			<li>Return exactly one path per agent, in the same order as <code>starts</code>.</li>
			<li>
				A path lists the agent's cell at every timestep. It begins with the start and ends with the
				goal. An agent that starts at its goal has a path of one cell.
			</li>
			<li>
				In each timestep an agent moves one cell up, down, left or right, or waits by repeating its
				cell. There are no diagonal moves.
			</li>
			<li>
				Two agents may never be in the same cell at the same time, or swap cells in one timestep. An
				agent may enter a cell that another one leaves in the same timestep.
			</li>
			<li>
				Paths can have different lengths. An agent whose path has ended stays at its goal, where
				others can still collide with it.
			</li>
		</ul>
		<p>Breaking any of these rules means the level isn't solved.</p>

		{@render heading('limits')}
		<ul>
			<li>
				Per level: 30 billion instructions, 512 MB of memory, and 30 seconds including the time to
				load the solver.
			</li>
			<li>One thread and no GPU. 128-bit SIMD instructions work.</li>
			<li>
				The instruction count, and so the score, doesn't depend on the server's hardware. Only the
				time limit does.
			</li>
			<li>The file can be at most 10 MB.</li>
			<li>
				You can submit 5 solvers in 24 hours, and have 3 waiting at a time. Runs in the
				<a href="/playground">Playground</a> don't count.
			</li>
			<li>
				There are no files, network, arguments or environment variables. Anything printed is thrown
				away.
			</li>
			<li>Every level gets a fresh copy of the solver, so nothing can be kept between levels.</li>
			<li>
				Every run is identical. Random numbers are the same each time, and the clock counts
				instructions: 1 billion is 1 second.
			</li>
		</ul>

		<h3>What doesn't fit</h3>
		<p>
			The ranking compares how much work algorithms need on one thread. Solvers that depend on many
			cores, a GPU or commercial optimisers such as Gurobi and CPLEX can't take part, so the best
			solver here isn't necessarily the best one known.
		</p>

		{@render heading('score')}
		<p>
			Each solved level gives up to 100 points, and an unsolved one 0. The score on the
			<a href="/leaderboard">leaderboard</a> is the average over all levels, and doesn't depend on other
			solvers.
		</p>
		<table>
			<thead>
				<tr><th>Part</th><th>Points</th></tr>
			</thead>
			<tbody>
				<tr><td>Cost</td><td>50 × lowest possible cost / cost</td></tr>
				<tr><td>Optimal</td><td>20 if the cost is the lowest possible, otherwise 0</td></tr>
				<tr>
					<td>Speed</td>
					<td
						>30 × (1 − ln(1 + instructions / 10<sup>6</sup>) / ln(1 + 10<sup>4</sup>)), at least 0</td
					>
				</tr>
			</tbody>
		</table>
		<p>
			<strong>Cost</strong> is the sum over all agents of the timestep at which they reach their goal
			for good, including time spent waiting.
		</p>
		<p>
			<strong>Speed</strong> is logarithmic: from 10 billion down to 10 million instructions, every ten
			times fewer give about 7 points more. Below that, there is less left to gain.
		</p>
		<table>
			<thead>
				<tr><th>Instructions</th><th>Points for speed</th></tr>
			</thead>
			<tbody>
				{#each SPEED_POINTS as [instructions, points] (instructions)}
					<tr><td>{instructions}</td><td>{points}</td></tr>
				{/each}
			</tbody>
		</table>

		<h3>Example</h3>
		<p>
			A solution costs 125, the lowest possible cost is 100, and the solver used 100 million
			instructions. That gives 50 × 100 / 125 = 40 points for cost, 0 for optimal and 15 for speed:
			<strong>55</strong> in total. With a cost of 100 it would be 50 + 20 + 15 =
			<strong>85</strong>.
		</p>

		<h3>When the lowest possible cost isn't known</h3>
		<p>
			On some hard levels, nobody knows the lowest possible cost. There the cost is compared with
			one that no solution can be below. A solution that reaches it is optimal and scored as above.
			For any other we can't tell, so the 20 points are left out and the other 80 count as 100: the
			example would get 55 × 100 / 80 = <strong>69</strong>.
		</p>

		<h3>Columns on the leaderboard</h3>
		<p>
			<strong>Cost score</strong> and <strong>Speed score</strong> show those two parts from 0 to
			100 instead of 50 and 30, also averaged over all levels. <strong>Optimal</strong> is the number
			of levels solved with a cost that is proven to be the lowest possible.
		</p>

		{@render heading('build')}
		<ol>
			<li>
				<strong>Get the starter projects</strong> for Rust and C++:
				<pre>git clone https://github.com/osquera/mapf &amp;&amp; cd mapf/starters</pre>
			</li>
			<li>
				<strong>Edit and compile one.</strong> They find shortest paths but don't avoid collisions
				yet.
				<a href="https://github.com/osquera/mapf/tree/main/starters#readme">The instructions</a>
				cover both languages. For Rust:
				<pre>cd rust
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2</pre>
			</li>
			<li>
				<strong>Test it on your own machine</strong>, with the server's limits, rules and scoring:
				<pre>cargo run --release --manifest-path ../../Cargo.toml -p mapf-server -- \
    test target/wasm32-wasip2/release/my_solver.wasm empty</pre>
			</li>
			<li>
				<strong>Watch it</strong> by uploading the file in the <a href="/playground">Playground</a>.
			</li>
		</ol>
		<p>Other languages that can build WebAssembly components work too.</p>

		{@render heading('scripts')}
		<p>
			Create an API key on your <a href="/account">account page</a>, and send the solver with it:
		</p>
		<pre>curl {BACKEND_URL}/api/submit \
    -H "Authorization: Bearer $API_KEY" \
    -F 'request=&#123;"solver_name": "My solver", "suite": "all"&#125;' \
    -F wasm=@my_solver.wasm</pre>
		<p>
			To link a paper, add <code>"paper"</code> with its DOI or arXiv link to the request. The
			answer contains a <code>submission_id</code>. Its progress and results are at
			<code>/api/submissions/&lt;submission_id&gt;</code>.
		</p>
	</article>
</div>

<style>
	article {
		line-height: 1.65;
	}

	h2 {
		margin: 3.5rem 0 1rem;
		padding-bottom: 0.5rem;
		border-bottom: 1px solid var(--color-ink);
		font-size: 1.25rem;
		font-weight: 600;
		letter-spacing: -0.025em;
		scroll-margin-top: 1rem;
	}

	h2:first-child {
		margin-top: 0;
	}

	h3 {
		margin: 2rem 0 0.5rem;
		font-weight: 600;
	}

	p,
	pre,
	table,
	article ul,
	ol {
		margin-bottom: 1rem;
	}

	article ul,
	ol {
		padding-left: 1.25rem;
	}

	article ul {
		list-style: disc;
	}

	ol {
		list-style: decimal;
	}

	article li {
		margin-bottom: 0.5rem;
	}

	li::marker {
		color: var(--color-muted);
	}

	table {
		width: 100%;
		border-collapse: collapse;
		font-size: 0.9375rem;
	}

	th,
	td {
		padding: 0.5rem 1rem 0.5rem 0;
		border-bottom: 1px solid var(--color-line);
		text-align: left;
		vertical-align: top;
	}

	th {
		color: var(--color-muted);
		font-weight: 400;
	}

	code,
	pre {
		font-family: var(--font-mono);
		font-size: 0.85em;
		/* Show -> and -- as they are typed */
		font-variant-ligatures: none;
	}

	pre {
		overflow-x: auto;
		margin-top: 0.75rem;
		padding: 0.875rem 1rem;
		border: 1px solid var(--color-line);
		border-radius: 0.375rem;
		background: var(--color-surface);
	}
</style>
