<script lang="ts">
	import { onMount } from 'svelte';
	import { backendClient, type SuiteEntry } from '$lib/api';
	import MapViewer from '$lib/components/MapViewer.svelte';
	import { demo } from '$lib/demo';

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
		<h1 class="text-3xl leading-tight font-semibold tracking-tight sm:text-5xl">
			Many agents, one map, no collisions
		</h1>
		<p class="mt-6 max-w-xl text-lg text-muted">
			MAPF Arena is an open benchmark for multi-agent path finding. Every solver runs on the same
			public levels, and earns points for short paths, optimal solutions and speed.
		</p>
		<div class="mt-8 flex flex-wrap items-center gap-x-6 gap-y-4">
			<a
				href="/upload"
				class="inline-flex h-11 items-center rounded-md bg-accent px-5 font-medium text-paper no-underline transition-colors hover:bg-accent-strong"
			>
				Submit a solver
			</a>
			<a href="/docs">Read the rules</a>
		</div>
	</div>

	<figure>
		<MapViewer {...demo} cellSize={32} loop label="26 agents moving between rooms" />
		<figcaption class="mt-1 text-sm text-muted">
			26 agents on a 32 × 32 map, with their goals as rings. No plan gets them all to their goals at
			a lower total cost.
		</figcaption>
	</figure>
</div>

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
