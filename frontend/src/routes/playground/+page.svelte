<script lang="ts">
	import { onDestroy, onMount, tick } from 'svelte';
	import { backendClient } from '$lib/api';
	import Button from '$lib/components/Button.svelte';
	import Field from '$lib/components/Field.svelte';
	import MapViewer from '$lib/components/MapViewer.svelte';
	import Notice from '$lib/components/Notice.svelte';
	import { makespan, sumOfCosts } from '$lib/cost';
	import { blocked, emptyProblem, paint, type Tool } from '$lib/editor';
	import { compareCost, firstAgents, loadLadders, loadLevel, simpleBound } from '$lib/levels';
	import type { Bound, Ladder } from '$lib/levels';
	import { decodeMoves } from '$lib/moves';
	import { parseMap, parseScenario } from '$lib/parser';
	import { fitsInBrowser, solveInBrowser } from '$lib/solver';
	import { scenarioLabel } from '$lib/suites';
	import type { Coordinate, Path, Problem, Scenario } from '$lib/types';

	interface Result {
		paths: Path[];
		cost: number | null;
		makespan: number | null;
		/** Only measured on the server */
		instructions?: number | null;
		score?: number;
		/** Whose solution from the leaderboard this is */
		author?: { solver: string; user: string };
		/** Why it doesn't count */
		problem?: string;
		/** When and to whom that happened */
		at?: number | null;
		agent?: number;
	}

	const TOOLS: { id: Tool; label: string }[] = [
		{ id: 'agent', label: 'Agent' },
		{ id: 'wall', label: 'Wall' },
		{ id: 'erase', label: 'Erase' }
	];
	const DEFAULT = { scenario: 'scen-even/random-32-32-20-even-1.scen', agents: 30 };

	let ladders: Ladder[] = $state([]);
	let scenarioId = $state(DEFAULT.scenario);
	let numAgents = $state(DEFAULT.agents);
	let problem = $state.raw<Problem | null>(null);

	let isOwn = $state(false);
	let tool: Tool = $state('agent');
	/** Where the next agent starts, until its goal is chosen */
	let pendingStart = $state.raw<Coordinate | null>(null);
	let hint = $state('');
	let numAgentsFromFile = $state(10);
	let scenarioFile = $state.raw<Scenario | null>(null);

	let solver: 'built-in' | 'file' = $state('built-in');
	let wasm = $state.raw<File | null>(null);
	let running = $state.raw<AbortController | null>(null);
	let result = $state.raw<Result | null>(null);
	let error: string | null = $state(null);
	let selected: number | null = $state(null);
	let solverHeading: HTMLElement | undefined = $state();

	const ladder = $derived(ladders.find((l) => l.scenario === scenarioId));
	const level = $derived(ladder?.levels.find((l) => l.agents === numAgents));
	const bound: Bound | null = $derived.by(() => {
		if (!problem || !result) return null;
		return isOwn || !level ? simpleBound(problem) : level;
	});
	const tooLarge = $derived(solver === 'built-in' && !!problem && !fitsInBrowser(problem));
	const agents = $derived.by(() => {
		const placed = problem?.agents ?? [];
		return pendingStart ? [...placed, { start: pendingStart, goal: pendingStart }] : placed;
	});
	const cellSize = $derived(
		problem ? Math.min(96, Math.ceil(1100 / Math.max(problem.map.width, problem.map.height))) : 1
	);

	onMount(async () => {
		const params = new URLSearchParams(location.search);
		const scenario = params.get('scenario');
		const submission = params.get('submission');
		await attempt(async () => {
			ladders = await loadLadders();
			if (scenario && ladders.some((l) => l.scenario === scenario)) {
				scenarioId = scenario;
				numAgents = Number(params.get('agents'));
			}
			await showLevel();
			if (submission) await replay(submission);
		});
		if (!submission && !error) await run();
	});

	onDestroy(() => running?.abort());

	async function attempt(action: () => Promise<void>) {
		error = null;
		try {
			await action();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		}
	}

	function clearResult() {
		running?.abort();
		result = null;
		selected = null;
		error = null;
	}

	function setProblem(next: Problem) {
		clearResult();
		pendingStart = null;
		hint = '';
		problem = next;
	}

	async function showLevel() {
		if (!ladder) return;
		if (!level) numAgents = ladder.levels[0].agents;
		const [wanted, count] = [ladder, numAgents];
		const next = await loadLevel(wanted, count);
		// Another one may have been chosen in the meantime
		if (wanted === ladder && count === numAgents && !isOwn) setProblem(next);
	}

	async function replay(submission: string) {
		const solution = await backendClient.getSolution(submission, scenarioId, numAgents);
		const starts = problem?.agents.map((a) => a.start) ?? [];
		result = {
			paths: starts.map((start, i) => decodeMoves(start, solution.moves[i])),
			cost: solution.cost,
			makespan: solution.makespan,
			instructions: solution.instruction_count,
			score: solution.score,
			author: { solver: solution.solver_name, user: solution.username }
		};
	}

	/** Leave the replay, so that a solver can be chosen */
	async function chooseSolver() {
		clearResult();
		await tick();
		solverHeading?.focus();
	}

	function handleSourceChange() {
		pendingStart = null;
		hint = '';
		scenarioFile = null;
		// The level stays as something to start from
		if (isOwn) clearResult();
		else attempt(showLevel);
	}

	function handleCell(cell: Coordinate, first: boolean) {
		if (!problem) return;
		if (tool !== 'agent') {
			setProblem(paint(problem, tool, cell));
			return;
		}
		if (!first) return;
		const end = pendingStart ? 'goal' : 'start';
		const reason = blocked(problem, end, cell);
		if (reason) {
			hint = reason;
		} else if (pendingStart) {
			const agent = { start: pendingStart, goal: cell };
			setProblem({ ...problem, agents: [...problem.agents, agent] });
		} else {
			clearResult();
			pendingStart = cell;
			hint = 'Now choose its goal.';
		}
	}

	const isScenario = (file: File) => Number(file.name.endsWith('.scen'));

	const handleFiles = (event: Event & { currentTarget: HTMLInputElement }) => {
		const files = Array.from(event.currentTarget.files ?? []);
		event.currentTarget.value = ''; // so that the same file can be opened again
		return attempt(async () => {
			// The map first, since a scenario needs one
			for (const file of files.sort((a, b) => isScenario(a) - isScenario(b))) {
				const text = await file.text();
				if (isScenario(file)) {
					const scenario = parseScenario(text);
					const size = [scenario.entries[0]?.mapWidth, scenario.entries[0]?.mapHeight];
					if (size[0] !== problem?.map.width || size[1] !== problem?.map.height) {
						throw new Error(`${file.name} is for another map. Open its map as well.`);
					}
					scenarioFile = scenario;
					numAgentsFromFile = Math.min(10, scenario.entries.length);
					handleFileAgents();
				} else {
					scenarioFile = null;
					setProblem({ map: parseMap(text), agents: [] });
				}
			}
		});
	};

	function handleFileAgents() {
		if (!problem || !scenarioFile) return;
		setProblem({ ...problem, agents: firstAgents(scenarioFile, numAgentsFromFile) });
	}

	async function run() {
		if (!problem) return;
		clearResult();
		const controller = new AbortController();
		running = controller;
		const [current, file] = [problem, wasm];
		await attempt(async () => {
			const next =
				solver === 'file' && file
					? await runOnServer(current, file)
					: await runHere(current, controller.signal);
			if (controller.signal.aborted) return;
			result = next;
			selected = next.agent ?? null;
		});
		if (controller.signal.aborted) error = null;
		if (running === controller) running = null;
	}

	async function runHere(current: Problem, signal: AbortSignal): Promise<Result> {
		const paths = await solveInBrowser(current, signal);
		return { paths, cost: sumOfCosts(paths), makespan: makespan(paths) };
	}

	async function runOnServer({ map, agents }: Problem, file: File): Promise<Result> {
		const wasmBytes = new Uint8Array(await file.arrayBuffer());
		if (!(await backendClient.healthCheck())) {
			throw new Error('The server can’t be reached right now. The built-in solver still works.');
		}
		const custom = {
			map: { ...map, tiles: Array.from(map.tiles) },
			starts: agents.map((a) => a.start),
			goals: agents.map((a) => a.goal)
		};
		const ranked = { scenario_id: scenarioId, num_agents: numAgents };
		const response = await backendClient.verify({ wasmBytes, ...(isOwn ? custom : ranked) });
		const invalid = response.validation_errors[0];
		return {
			paths: response.solution?.paths.filter((p) => p.steps.length > 0) ?? [],
			cost: response.stats.cost,
			makespan: response.stats.makespan,
			instructions: response.stats.instruction_count,
			score: response.score?.score,
			problem: response.valid ? undefined : (response.error ?? invalid?.details),
			at: invalid?.timestep,
			agent: invalid?.agent_index
		};
	}
</script>

<svelte:head>
	<title>Playground · mapf.dev</title>
</svelte:head>

{#snippet choice(label: string, checked: boolean, onchange: () => void, name: string)}
	<label class="flex cursor-pointer items-center gap-2">
		<input type="radio" {name} {checked} {onchange} class="accent-accent" />
		{label}
	</label>
{/snippet}

{#snippet row(term: string, value: string, note?: string)}
	<div class="flex flex-wrap items-baseline justify-between gap-x-4 py-2">
		<dt class="text-muted">{term}</dt>
		<dd class="font-mono">{value}</dd>
		{#if note}<dd class="w-full text-right text-sm text-muted">{note}</dd>{/if}
	</div>
{/snippet}

<h1 class="text-3xl font-semibold tracking-tight">Playground</h1>
<p class="mt-3 max-w-2xl text-muted">
	Watch a solver work on a level of the benchmark, or on a map you draw. Nothing here counts for the
	leaderboard.
</p>

<div class="mt-8 grid gap-10 lg:grid-cols-[1fr_19rem]">
	<div class="min-w-0">
		{#if problem}
			<MapViewer
				{...problem.map}
				{agents}
				{cellSize}
				paths={result?.paths}
				at={result?.at}
				bind:selected
				oncell={isOwn ? handleCell : undefined}
				label={isOwn
					? 'Map to draw on. Move with the arrow keys and press Enter to use the chosen tool.'
					: `${scenarioLabel(scenarioId)} with ${problem.agents.length} agents`}
			/>
			{#if problem.agents.length > 1 && result && !isOwn}
				<p class="mt-3 text-sm text-muted">
					{#if selected === null}
						Click an agent to see its path and goal.
					{:else}
						Showing agent {selected}.
						<button type="button" class="underline" onclick={() => (selected = null)}>
							Show all
						</button>
					{/if}
				</p>
			{/if}
		{/if}
	</div>

	<div class="space-y-8">
		<section aria-labelledby="level-heading">
			<h2 id="level-heading" class="border-b border-ink pb-2 font-semibold">Level</h2>
			<div class="mt-3 flex gap-6">
				{@render choice(
					'Benchmark',
					!isOwn,
					() => {
						isOwn = false;
						handleSourceChange();
					},
					'source'
				)}
				{@render choice(
					'Draw your own',
					isOwn,
					() => {
						isOwn = true;
						handleSourceChange();
					},
					'source'
				)}
			</div>
			{#if !isOwn}
				<div class="mt-4 grid grid-cols-[1fr_6rem] gap-3">
					<Field label="Map and scenario">
						<select class="control" bind:value={scenarioId} onchange={() => attempt(showLevel)}>
							{#each ladders as { scenario } (scenario)}
								<option value={scenario}>{scenarioLabel(scenario)}</option>
							{/each}
						</select>
					</Field>
					<Field label="Agents">
						<select class="control" bind:value={numAgents} onchange={() => attempt(showLevel)}>
							{#each ladder?.levels ?? [] as { agents } (agents)}
								<option value={agents}>{agents}</option>
							{/each}
						</select>
					</Field>
				</div>
			{:else}
				<div class="mt-4 flex gap-5" role="radiogroup" aria-label="Tool">
					{#each TOOLS as { id, label } (id)}
						{@render choice(
							label,
							tool === id,
							() => {
								tool = id;
								pendingStart = null;
								hint = '';
							},
							'tool'
						)}
					{/each}
				</div>
				<p class="mt-2 min-h-10 text-sm text-muted" role="status">
					{#if hint}
						{hint}
					{:else if tool === 'agent'}
						Click where an agent starts, then where it has to go.
					{:else if tool === 'wall'}
						Click or drag to draw walls.
					{:else}
						Click or drag to remove walls and agents.
					{/if}
				</p>
				<div class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 text-sm text-muted">
					Empty map:
					{#each [8, 16, 32] as size}
						<button
							type="button"
							class="text-accent underline"
							onclick={() => {
								scenarioFile = null;
								setProblem(emptyProblem(size));
							}}>{size} × {size}</button
						>
					{/each}
				</div>
				<details class="mt-3 text-sm text-muted">
					<summary>Open a file</summary>
					<label class="mt-2 block">
						MovingAI map and scenario (.map, .scen)
						<input
							type="file"
							multiple
							accept=".map,.scen"
							class="mt-2 block w-full"
							onchange={handleFiles}
						/>
					</label>
					{#if scenarioFile}
						<div class="mt-3">
							<Field label="Agents from the scenario">
								<input
									type="number"
									class="control"
									min="1"
									max={scenarioFile.entries.length}
									bind:value={numAgentsFromFile}
									onchange={handleFileAgents}
								/>
							</Field>
						</div>
					{/if}
				</details>
			{/if}
		</section>

		<section aria-labelledby="solver-heading">
			<h2
				id="solver-heading"
				class="border-b border-ink pb-2 font-semibold outline-none"
				tabindex="-1"
				bind:this={solverHeading}
			>
				Solver
			</h2>
			{#if result?.author}
				<p class="mt-3">
					<span class="font-medium">{result.author.solver}</span> by {result.author.user}
				</p>
				<p class="mt-1 mb-4 text-sm text-muted">
					This is its solution from the <a href="/leaderboard">leaderboard</a>.
				</p>
				<Button onclick={chooseSolver}>Try another solver</Button>
			{:else}
				<div class="mt-3 flex gap-6">
					{@render choice('Built-in', solver === 'built-in', () => (solver = 'built-in'), 'solver')}
					{@render choice('Your own', solver === 'file', () => (solver = 'file'), 'solver')}
				</div>
				<p class="mt-3 text-sm text-muted">
					{#if solver === 'built-in'}
						<a href="https://doi.org/10.1609/aaai.v37i10.26377" target="_blank" rel="noopener"
							>LaCAM</a
						>, which is fast but doesn’t look for the best solution. Runs in your browser.
					{:else}
						Runs on our server, with the <a href="/docs">limits of the leaderboard</a>.
					{/if}
				</p>
				{#if solver === 'file'}
					<label class="mt-3 block text-sm text-muted">
						Solver (.wasm)
						<input
							type="file"
							accept=".wasm"
							class="mt-2 block w-full"
							onchange={(e) => (wasm = e.currentTarget.files?.[0] ?? null)}
						/>
					</label>
				{/if}
				{#if tooLarge}
					<p class="mt-3 text-sm">This level needs more memory than a browser has.</p>
				{/if}
				<div class="mt-4">
					{#if running}
						<Button onclick={clearResult}>Stop</Button>
						<span class="ml-3 text-sm text-muted" role="status">Running…</span>
					{:else}
						<Button
							main
							onclick={run}
							disabled={!problem?.agents.length ||
								!!pendingStart ||
								tooLarge ||
								(solver === 'file' && !wasm)}
						>
							Run
						</Button>
					{/if}
				</div>
			{/if}
		</section>

		{#if error}
			<Notice error>{error}</Notice>
		{/if}

		{#if result}
			<section aria-labelledby="result-heading" data-testid="result">
				<h2 id="result-heading" class="border-b border-ink pb-2 font-semibold">Result</h2>
				{#if result.problem}
					<div class="mt-4"><Notice error>Not solved. {result.problem}</Notice></div>
				{/if}
				<dl class="divide-y divide-line">
					{#if result.score !== undefined}
						{@render row('Score', `${result.score.toFixed(1)} / 100`)}
					{/if}
					{#if result.cost !== null}
						{@render row(
							'Cost',
							result.cost.toLocaleString('en'),
							bound ? compareCost(result.cost, bound) : undefined
						)}
					{/if}
					{#if result.makespan !== null}
						{@render row('Last arrival', `step ${result.makespan.toLocaleString('en')}`)}
					{/if}
					{#if result.instructions}
						{@render row('Instructions', result.instructions.toLocaleString('en'))}
					{/if}
				</dl>
				{#if !result.problem && result.score === undefined}
					<p class="mt-2 text-sm text-muted">
						Scores also depend on the number of instructions, which only the server measures.
					</p>
				{/if}
			</section>
		{/if}
	</div>
</div>
