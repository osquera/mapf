<script lang="ts">
	import { onMount } from 'svelte';
	import {
		backendClient,
		type LevelEntry,
		type Method,
		type SortBy,
		type Suite,
		type SuiteEntry,
		type SuiteLeaderboard,
		type Versions
	} from '$lib/api';
	import AccountLink from '$lib/components/AccountLink.svelte';
	import Field from '$lib/components/Field.svelte';
	import Notice from '$lib/components/Notice.svelte';
	import { cite } from '$lib/papers';
	import { mapPapers, scenarioLabel, suiteLabel } from '$lib/suites';

	let versions = $state<Versions | null>(null);
	let version = $state(0);
	let suites: Suite[] = $state([]);
	let suiteName = $state('all');
	let methods: Method[] = $state([]);
	let sort: SortBy = $state('score');
	/** Scenario of a single level, or empty to rank over the whole suite */
	let scenarioId = $state('');
	let numAgents = $state(0);

	let overall = $state<SuiteLeaderboard | null>(null);
	let levelEntries: LevelEntry[] = $state([]);
	let loading = $state(true);
	let error: string | null = $state(null);
	let latestRequest = 0;

	const ladders = $derived(suites.find((s) => s.name === suiteName)?.ladders ?? []);
	const ladder = $derived(ladders.find((l) => l.scenario_id === scenarioId));
	const entryCount = $derived(ladder ? levelEntries.length : (overall?.entries.length ?? 0));

	onMount(async () => {
		// The ranking is useful without them
		backendClient.getMethods().then(
			(result) => (methods = result),
			(e) => console.warn('Failed to fetch the methods', e)
		);
		try {
			versions = await backendClient.getVersions();
			version = versions.ranked;
			await handleVersionChange();
		} catch (e) {
			showError(e);
			loading = false;
		}
	});

	function showError(e: unknown) {
		error = `Failed to load the leaderboard: ${e instanceof Error ? e.message : String(e)}`;
	}

	async function handleVersionChange() {
		scenarioId = '';
		suites = await backendClient.getSuites(version);
		if (!suites.some((s) => s.name === suiteName)) suiteName = 'all';
		await load();
	}

	function versionLabel(v: number) {
		if (v === versions?.ranked) return `Version ${v} (current)`;
		return v > (versions?.ranked ?? 0) ? `Version ${v} (being run)` : `Version ${v}`;
	}

	async function load() {
		// Ignore responses that arrive after the selection has changed again
		const request = ++latestRequest;
		loading = true;
		error = null;
		try {
			if (ladder) {
				const entries = await backendClient.getLevelLeaderboard(version, ladder, numAgents, sort);
				if (request === latestRequest) levelEntries = entries;
			} else {
				const result = await backendClient.getLeaderboard(version, suiteName, sort);
				if (request === latestRequest) overall = result;
			}
		} catch (e) {
			if (request !== latestRequest) return;
			overall = null;
			levelEntries = [];
			showError(e);
		} finally {
			if (request === latestRequest) loading = false;
		}
	}

	function handleSuiteChange() {
		scenarioId = '';
		load();
	}

	function handleScenarioChange() {
		if (ladder && !ladder.agent_counts.includes(numAgents)) numAgents = ladder.agent_counts[0];
		load();
	}

	function replayUrl({ submission_id }: LevelEntry) {
		const params = { scenario: scenarioId, agents: String(numAgents), submission: submission_id };
		return `/playground?${new URLSearchParams(params)}`;
	}
</script>

<svelte:head>
	<title>Leaderboard · mapf.dev</title>
</svelte:head>

{#snippet solverCell(entry: LevelEntry | SuiteEntry, replay?: string)}
	<td class="py-3 pr-4">
		<div class="font-medium">{entry.solver_name}</div>
		<div class="flex flex-wrap items-start gap-x-3 text-sm text-muted">
			{#if entry.github || entry.orcid}
				<!-- Closes when another entry takes this row -->
				{#key entry}
					<details>
						<summary class="cursor-pointer list-none [&::-webkit-details-marker]:hidden">
							submitted by
							<span
								class="text-accent underline decoration-accent/35 underline-offset-3 hover:decoration-accent"
								>{entry.username}</span
							>
						</summary>
						<div class="flex flex-col items-start gap-1 py-1">
							{#if entry.github}<AccountLink provider="github" handle={entry.github} />{/if}
							{#if entry.orcid}<AccountLink provider="orcid" handle={entry.orcid} />{/if}
						</div>
					</details>
				{/key}
			{:else}
				<span>submitted by {entry.username}</span>
			{/if}
			{#if replay}<a href={replay}>Replay</a>{/if}
		</div>
	</td>
{/snippet}

{#snippet methodCell({ method: id, paper }: SuiteEntry | LevelEntry)}
	{@const method = methods.find((m) => m.id === id)}
	<td class="hidden py-3 pr-4 text-sm md:table-cell">
		{#if method}
			{@const { title, authors, year, url } = method.paper}
			<a href={url} target="_blank" rel="noopener" title="{title}, {authors}, {year}"
				>{method.name}</a
			>
		{:else if paper}
			<a href={paper.url} target="_blank" rel="noopener" title={paper.title}>{cite(paper)}</a>
		{:else}
			{id ?? '–'}
		{/if}
	</td>
{/snippet}

{#snippet scoreCell(score: number)}
	<td class="py-3 pl-3 text-right font-mono text-sm font-semibold sm:pl-4">
		{score.toFixed(1)}
		<div class="mt-1.5 ml-auto h-0.5 w-12 bg-line sm:w-16" aria-hidden="true">
			<div class="h-full bg-accent" style:width="{score}%"></div>
		</div>
	</td>
{/snippet}

{#snippet number(text: string, always = false)}
	<td
		class={[
			'py-3 pl-3 text-right font-mono text-sm whitespace-nowrap sm:pl-4',
			!always && 'hidden md:table-cell'
		]}>{text}</td
	>
{/snippet}

{#snippet numberHead(text: string, always = false, title?: string)}
	<th
		{title}
		class={['pb-2 pl-3 text-right font-normal sm:pl-4', !always && 'hidden md:table-cell']}
	>
		{text}
	</th>
{/snippet}

<h1 class="text-3xl font-semibold tracking-tight">Leaderboard</h1>
<p class="mt-3 max-w-2xl text-muted">
	{#if ladder}
		Cost is the sum of all agents' arrival times. A ✓ means it is proven to be the lowest possible.
	{:else}
		A solved level gives up to 50 points for a low cost, 20 if it is the lowest possible, and 30 for
		using few instructions. Unsolved levels give 0, and the score is the average.
		<a href="/docs#score">How the score is calculated</a>
	{/if}
</p>

<div class="mt-8 grid grid-cols-2 gap-4 sm:flex sm:flex-wrap">
	{#if versions && versions.versions.length > 1}
		<Field label="Version">
			<select
				class="control"
				bind:value={version}
				onchange={() => handleVersionChange().catch(showError)}
			>
				{#each versions.versions.toReversed() as v}
					<option value={v}>{versionLabel(v)}</option>
				{/each}
			</select>
		</Field>
	{/if}
	<Field label="Maps">
		<select class="control" bind:value={suiteName} onchange={handleSuiteChange}>
			{#each suites.length > 0 ? suites.map((s) => s.name) : ['all'] as name}
				<option value={name}>{suiteLabel(name)}</option>
			{/each}
		</select>
	</Field>
	<Field label="Level">
		<select class="control" bind:value={scenarioId} onchange={handleScenarioChange}>
			<option value="">Overall</option>
			{#each ladders as l}
				<option value={l.scenario_id}>{scenarioLabel(l.scenario_id)}</option>
			{/each}
		</select>
	</Field>
	{#if ladder}
		<Field label="Agents">
			<select class="control" bind:value={numAgents} onchange={load}>
				{#each ladder.agent_counts as n}
					<option value={n}>{n}</option>
				{/each}
			</select>
		</Field>
	{/if}
	<Field label="Rank by">
		<select class="control" bind:value={sort} onchange={load}>
			<option value="score">Score</option>
			<option value="cost">Lowest cost</option>
			<option value="speed">Fewest instructions</option>
		</select>
	</Field>
</div>

{#if versions && versions.open > versions.ranked}
	<p class="mt-4 text-sm text-muted">
		Version {versions.open} of the levels is being run now, and will be ranked when it is done.
	</p>
{/if}

{#if error}
	<div class="mt-8"><Notice error>{error}</Notice></div>
{/if}

<table class="mt-8 w-full border-collapse" data-testid="ranking">
	<thead class="border-b border-ink text-sm text-muted">
		<tr>
			<th class="w-8 pb-2 text-left font-normal sm:w-12"><span class="sr-only">Rank</span></th>
			<th class="pb-2 text-left font-normal">Solver</th>
			<th class="hidden pb-2 text-left font-normal md:table-cell">Method</th>
			{@render numberHead('Score', true)}
			{#if ladder}
				{@render numberHead('Cost', true)}
				{@render numberHead('Makespan')}
				{@render numberHead('Instructions')}
			{:else}
				{@render numberHead('Solved', true)}
				{@render numberHead(
					'Optimal',
					false,
					'Solved with a cost that is proven to be the lowest possible'
				)}
				{@render numberHead('Cost score')}
				{@render numberHead('Speed score')}
			{/if}
		</tr>
	</thead>
	<tbody class={['divide-y divide-line transition-opacity', loading && 'opacity-50']}>
		{#if ladder}
			{#each levelEntries as entry, i}
				<tr>
					<td class="py-3 pr-3 font-mono text-sm text-muted">{i + 1}</td>
					{@render solverCell(entry, entry.has_solution ? replayUrl(entry) : undefined)}
					{@render methodCell(entry)}
					{@render scoreCell(entry.score)}
					{@render number(`${entry.cost.toLocaleString()}${entry.optimal ? ' ✓' : ''}`, true)}
					{@render number(entry.makespan.toLocaleString())}
					{@render number(entry.instruction_count.toLocaleString())}
				</tr>
			{/each}
		{:else if overall}
			{#each overall.entries as entry, i}
				<tr>
					<td class="py-3 pr-3 font-mono text-sm text-muted">{i + 1}</td>
					{@render solverCell(entry)}
					{@render methodCell(entry)}
					{@render scoreCell(entry.score)}
					{@render number(`${entry.solved}/${overall.levels}`, true)}
					{@render number(String(entry.optimal))}
					{@render number(entry.cost_score.toFixed(1))}
					{@render number(entry.speed_score.toFixed(1))}
				</tr>
			{/each}
		{/if}
		{#if !error && entryCount === 0}
			<tr>
				<td colspan="8" class="py-10 text-center text-muted">
					{#if loading}
						Loading...
					{:else}
						No results yet. <a href="/upload">Submit a solver</a>
					{/if}
				</td>
			</tr>
		{/if}
	</tbody>
</table>

{#if !ladder && overall && overall.earlier.length > 0}
	<h2 class="mt-14 text-xl font-semibold tracking-tight">Not run on these levels</h2>
	<p class="mt-2 max-w-2xl text-muted">
		These solvers were ranked on earlier versions of the levels, so their scores can't be compared
		with the ones above. Submit a solver again under the same name to have it ranked.
	</p>
	<table class="mt-6 w-full border-collapse" data-testid="earlier">
		<thead class="border-b border-ink text-sm text-muted">
			<tr>
				<th class="pb-2 text-left font-normal">Solver</th>
				<th class="hidden pb-2 text-left font-normal md:table-cell">Method</th>
				{@render numberHead('Last ranked', true)}
				{@render numberHead('Score then', true)}
				{@render numberHead('Solved then')}
			</tr>
		</thead>
		<tbody class="divide-y divide-line">
			{#each overall.earlier as entry}
				<tr>
					{@render solverCell(entry)}
					{@render methodCell(entry)}
					{@render number(`${entry.rank} in version ${entry.version}`, true)}
					{@render number(entry.score.toFixed(1), true)}
					{@render number(`${entry.solved}/${entry.levels}`)}
				</tr>
			{/each}
		</tbody>
	</table>
{/if}

<p class="mt-14 max-w-2xl text-sm text-muted" data-testid="map-papers">
	Maps from
	{#each mapPapers(suiteName) as paper, i}
		{i > 0 ? ' and ' : ''}<a href={paper.url} target="_blank" rel="noopener">{paper.title}</a>
		({paper.authors}, {paper.year}){/each}.
</p>
