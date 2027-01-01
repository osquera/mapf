<script lang="ts">
	import { onMount } from 'svelte';
	import { backendClient, type SuiteEntry } from '$lib/api';
	import MapViewer from '$lib/components/MapViewer.svelte';
	import { demo, DEMO_COST } from '$lib/demo';
	import { MAPF_BENCHMARKS } from '$lib/suites';

	const METHOD = [
		{
			term: 'Levels',
			text: 'Maps and agents come from the MovingAI benchmarks: 37 maps of rooms, mazes, warehouses, cities and games, with 10 to 1,000 agents.'
		},
		{
			term: 'Measures',
			text: 'Solution quality is the sum of costs, compared with the lowest one possible. Speed is the number of executed instructions, which does not depend on the hardware.'
		},
		{
			term: 'Checks',
			text: 'Every solution is validated. Solvers also run on maps that are never published, to find those that have memorised the public ones.'
		}
	];

	const PAPERS = [
		{ ...MAPF_BENCHMARKS, about: 'Defines the problem as used here, and its benchmarks.' },
		{
			title: 'Conflict-Based Search for Optimal Multi-Agent Path Finding',
			authors: 'Sharon et al.',
			year: 2012,
			url: 'https://doi.org/10.1609/aaai.v26i1.8140',
			about: 'The basis of many solvers that find optimal solutions.'
		},
		{
			title: 'LaCAM: Search-Based Algorithm for Quick Multi-Agent Pathfinding',
			authors: 'Okumura',
			year: 2023,
			url: 'https://doi.org/10.1609/aaai.v37i10.26377',
			about: 'Finds solutions for thousands of agents within seconds.'
		}
	];

	let best: SuiteEntry[] = $state([]);

	onMount(async () => {
		try {
			const { ranked } = await backendClient.getVersions();
			best = (await backendClient.getLeaderboard(ranked, 'all', 'score')).entries.slice(0, 5);
		} catch (e) {
			// The page is useful without them
			console.warn('Failed to load the best solvers', e);
		}
	});
</script>

<div class="grid items-center gap-12 lg:grid-cols-[1fr_30rem] lg:gap-16">
	<div>
		<h1 class="text-3xl leading-tight font-semibold tracking-tight sm:text-4xl">
			A benchmark for multi-agent path finding
		</h1>
		<div class="mt-6 max-w-xl space-y-4 text-lg text-muted">
			<p>
				In multi-agent path finding (MAPF), every agent needs a path from its start to its goal,
				such that no two agents ever collide. The problem comes up in automated warehouses, traffic
				and games, and finding the best solution is NP-hard.
			</p>
			<p>
				mapf.dev runs solvers on the same levels, with the same limits and on the same server, so
				that their results can be compared.
			</p>
		</div>
		<div class="mt-8 flex flex-wrap items-center gap-x-6 gap-y-4">
			<a
				href="/upload"
				class="inline-flex h-11 items-center rounded-md bg-accent px-5 font-medium text-paper no-underline transition-colors hover:bg-accent-strong"
			>
				Submit a solver
			</a>
			<a href="/docs">Rules and scoring</a>
		</div>
	</div>

	<figure>
		<MapViewer {...demo} cellSize={32} loop label="26 agents moving between rooms" />
		<figcaption class="mt-1 text-sm text-muted">
			An optimal solution for 26 agents on the map room-32-32-4, with a sum of costs of {DEMO_COST}.
			Goals are shown as rings.
		</figcaption>
	</figure>
</div>

<section class="mt-20">
	<h2 class="border-b border-ink pb-2 text-xl font-semibold tracking-tight">
		How solvers are compared
	</h2>
	<dl class="mt-6 grid gap-x-10 gap-y-6 md:grid-cols-3">
		{#each METHOD as { term, text } (term)}
			<div>
				<dt class="font-medium">{term}</dt>
				<dd class="mt-1 text-muted">{text}</dd>
			</div>
		{/each}
	</dl>
</section>

{#if best.length > 0}
	<section class="mt-20">
		<div class="flex items-baseline justify-between border-b border-ink pb-2">
			<h2 class="text-xl font-semibold tracking-tight">Best solvers</h2>
			<a href="/leaderboard" class="text-sm">Full leaderboard</a>
		</div>
		<ol class="divide-y divide-line">
			{#each best as entry, i}
				<li class="flex items-baseline gap-4 py-3">
					<span class="w-6 font-mono text-sm text-muted">{i + 1}</span>
					<span class="font-medium">{entry.solver_name}</span>
					<span class="text-sm text-muted">{entry.username}</span>
					<span class="ml-auto font-mono text-sm font-semibold">{entry.score.toFixed(1)}</span>
				</li>
			{/each}
		</ol>
	</section>
{/if}

<section class="mt-20">
	<h2 class="border-b border-ink pb-2 text-xl font-semibold tracking-tight">Background</h2>
	<ul class="mt-4 max-w-3xl space-y-3">
		{#each PAPERS as { title, authors, year, url, about } (url)}
			<li>
				<a href={url} target="_blank" rel="noopener">{title}</a>
				<span class="text-muted">({authors}, {year}). {about}</span>
			</li>
		{/each}
	</ul>
</section>
