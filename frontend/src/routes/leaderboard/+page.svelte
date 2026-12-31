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
	import { mapPapers, suiteLabel } from '$lib/suites';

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
				const entries = await backendClient.getLevelLeaderboard(
					version,
					ladder,
					numAgents,
					sort
				);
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

	const scenarioLabel = (id: string) => id.replace(/^.*\//, '').replace(/\.scen$/, '');
</script>

{#snippet authorCell(entry: LevelEntry | SuiteEntry)}
	<td>
		{entry.username}
		{#if entry.github || entry.orcid}
			<div class="links">
				{#if entry.github}<AccountLink provider="github" handle={entry.github} />{/if}
				{#if entry.orcid}<AccountLink provider="orcid" handle={entry.orcid} />{/if}
			</div>
		{/if}
	</td>
{/snippet}

{#snippet methodCell(id: string | null)}
	{@const method = methods.find((m) => m.id === id)}
	<td>
		{#if method}
			{@const { title, authors, year, url } = method.paper}
			<a href={url} target="_blank" rel="noopener" title="{title}, {authors}, {year}"
				>{method.name}</a
			>
		{:else}
			{id ?? '–'}
		{/if}
	</td>
{/snippet}

<h1>🏆 Leaderboard</h1>

<div class="controls">
	{#if versions && versions.versions.length > 1}
		<label>
			Version
			<select bind:value={version} onchange={() => handleVersionChange().catch(showError)}>
				{#each versions.versions.toReversed() as v}
					<option value={v}>{versionLabel(v)}</option>
				{/each}
			</select>
		</label>
	{/if}
	<label>
		Maps
		<select bind:value={suiteName} onchange={handleSuiteChange}>
			{#each suites.length > 0 ? suites.map((s) => s.name) : ['all'] as name}
				<option value={name}>{suiteLabel(name)}</option>
			{/each}
		</select>
	</label>
	<label>
		Level
		<select bind:value={scenarioId} onchange={handleScenarioChange}>
			<option value="">Overall</option>
			{#each ladders as l}
				<option value={l.scenario_id}>{scenarioLabel(l.scenario_id)}</option>
			{/each}
		</select>
	</label>
	{#if ladder}
		<label>
			Agents
			<select bind:value={numAgents} onchange={load}>
				{#each ladder.agent_counts as n}
					<option value={n}>{n}</option>
				{/each}
			</select>
		</label>
	{/if}
	<label>
		Rank by
		<select bind:value={sort} onchange={load}>
			<option value="score">Score</option>
			<option value="cost">Lowest cost</option>
			<option value="speed">Fewest instructions</option>
		</select>
	</label>
</div>

<p class="hint">
	{#if ladder}
		Cost is the sum of all agents' arrival times. A ✓ means it is proven to be the lowest possible.
	{:else}
		A solved level gives up to 100 points for its cost, for being optimal and for using few
		instructions. Unsolved levels give 0, and the score is the average.
		<a href="/docs#solver">Read more</a>
	{/if}
	{#if versions && versions.open > versions.ranked}
		Version {versions.open} of the levels is being run now, and will be ranked when it is done.
	{/if}
</p>
<p class="hint" data-testid="map-papers">
	Maps:
	{#each mapPapers(suiteName) as paper, i}
		{i > 0 ? ' · ' : ''}<a href={paper.url} target="_blank" rel="noopener">{paper.title}</a>,
		{paper.authors}, {paper.year}
	{/each}
</p>

{#if error}
	<p class="error">{error}</p>
{/if}

<div class="scroll">
	<table data-testid="ranking">
		<thead>
			<tr>
				<th>Rank</th>
				<th>Solver</th>
				<th>Author</th>
				<th>Method</th>
				<th>Score</th>
				{#if ladder}
					<th>Cost</th>
					<th>Makespan</th>
					<th>Instructions</th>
				{:else}
					<th>Solved</th>
					<th title="Solved with a cost that is proven to be the lowest possible">Proven optimal</th>
					<th>Cost score</th>
					<th>Speed score</th>
				{/if}
			</tr>
		</thead>
		<tbody>
			{#if ladder}
				{#each levelEntries as entry, i}
					<tr>
						<td class="rank">#{i + 1}</td>
						<td class="solver">{entry.solver_name}</td>
						{@render authorCell(entry)}
						{@render methodCell(entry.method)}
						<td>{entry.score.toFixed(1)}</td>
						<td>{entry.cost.toLocaleString()}{entry.optimal ? ' ✓' : ''}</td>
						<td>{entry.makespan.toLocaleString()}</td>
						<td>{entry.instruction_count.toLocaleString()}</td>
					</tr>
				{/each}
			{:else if overall}
				{#each overall.entries as entry, i}
					<tr>
						<td class="rank">#{i + 1}</td>
						<td class="solver">{entry.solver_name}</td>
						{@render authorCell(entry)}
						{@render methodCell(entry.method)}
						<td>{entry.score.toFixed(1)}</td>
						<td>{entry.solved} / {overall.levels}</td>
						<td>{entry.optimal}</td>
						<td>{entry.cost_score.toFixed(1)}</td>
						<td>{entry.speed_score.toFixed(1)}</td>
					</tr>
				{/each}
			{/if}
			{#if !error && entryCount === 0}
				<tr>
					<td colspan="9">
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
</div>

{#if !ladder && overall && overall.earlier.length > 0}
	<h2>Not run on these levels</h2>
	<p class="hint">
		These solvers were ranked on earlier versions of the levels, so their scores can't be compared
		with the ones above. Submit a solver again under the same name to have it ranked.
	</p>
	<div class="scroll">
		<table data-testid="earlier">
			<thead>
				<tr>
					<th>Solver</th>
					<th>Author</th>
					<th>Method</th>
					<th>Last ranked</th>
					<th>Score then</th>
					<th>Solved then</th>
				</tr>
			</thead>
			<tbody>
				{#each overall.earlier as entry}
					<tr>
						<td class="solver">{entry.solver_name}</td>
						{@render authorCell(entry)}
						{@render methodCell(entry.method)}
						<td>#{entry.rank} in version {entry.version}</td>
						<td>{entry.score.toFixed(1)}</td>
						<td>{entry.solved} / {entry.levels}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
{/if}

<style>
	.controls {
		display: flex;
		flex-wrap: wrap;
		gap: 1rem;
	}

	select {
		display: block;
		margin-top: 0.25rem;
		background: #2a2a4a;
		border: 1px solid #3a3a5a;
		border-radius: 4px;
		padding: 0.5rem;
		color: #eee;
		font: inherit;
	}

	.hint {
		color: #888;
		font-size: 0.9rem;
	}

	.error {
		color: #f44336;
	}

	.scroll {
		overflow-x: auto;
	}

	h2 {
		margin-top: 2.5rem;
		font-size: 1.1rem;
	}

	table {
		width: 100%;
		border-collapse: collapse;
		margin-top: 1.5rem;
	}

	th,
	td {
		padding: 0.75rem 1rem;
		text-align: left;
		border-bottom: 1px solid #3a3a5a;
	}

	th {
		background: #1a1a2e;
		color: #4fc3f7;
		font-weight: 600;
	}

	tr:hover {
		background: #1a1a2e;
	}

	.rank {
		color: #ffb74d;
		font-weight: bold;
	}

	.links {
		display: grid;
		width: min-content;
		font-size: 0.8rem;
	}

	.solver {
		color: #4fc3f7;
	}
</style>
