<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import { backendClient, type Method, type SubmissionStatus, type Suite } from '$lib/api';
	import { levelCount, suiteLabel } from '$lib/suites';

	const POLL_MS = 2000;

	let suites: Suite[] = $state([]);
	let suiteName = $state('all');
	let methods: Method[] = $state([]);
	let methodId = $state('');
	const method = $derived(methods.find((m) => m.id === methodId));
	let file: File | null = $state(null);
	let solverName = $state('');
	let apiKey = $state('');

	let username = $state('');
	let email = $state('');
	let newApiKey: string | null = $state(null);

	let busy = $state(false);
	let error: string | null = $state(null);
	let submission = $state<SubmissionStatus | null>(null);
	let pollTimer: ReturnType<typeof setTimeout> | undefined;
	let destroyed = false;

	const failures = $derived(
		submission?.results.filter((r) => !r.valid && !r.error_message?.startsWith('Skipped')) ?? []
	);

	onMount(async () => {
		try {
			[suites, methods] = await Promise.all([
				backendClient.getSuites(),
				backendClient.getMethods()
			]);
		} catch {
			error = 'The backend is not available, so solvers cannot be submitted right now.';
		}
	});

	onDestroy(() => {
		destroyed = true;
		clearTimeout(pollTimer);
	});

	function handleFileSelect(event: Event) {
		const input = event.target as HTMLInputElement;
		file = input.files?.[0] ?? null;
		if (file && !solverName) solverName = file.name.replace(/\.wasm$/, '');
		error = null;
	}

	/** Run an action, showing its error if it fails */
	async function attempt(action: () => Promise<void>) {
		busy = true;
		error = null;
		try {
			await action();
		} catch (e) {
			error = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	function handleRegister(event: SubmitEvent) {
		event.preventDefault();
		return attempt(async () => {
			const result = await backendClient.register({ username, email, key_name: 'web' });
			newApiKey = result.api_key;
			apiKey = result.api_key;
		});
	}

	function handleSubmit(event: SubmitEvent) {
		event.preventDefault();
		return attempt(async () => {
			if (!file) return;
			const wasmBytes = new Uint8Array(await file.arrayBuffer());
			backendClient.setApiKey(apiKey.trim());
			const { submission_id } = await backendClient.submit({
				solver_name: solverName,
				suite: suiteName,
				method: methodId || undefined,
				wasmBytes
			});
			clearTimeout(pollTimer);
			await poll(submission_id);
		});
	}

	async function poll(id: string) {
		try {
			submission = await backendClient.getSubmission(id);
		} catch (e) {
			// The submission is safely queued, so keep trying
			console.warn('Failed to fetch submission progress', e);
		}
		if (!submission?.completed && !destroyed) {
			pollTimer = setTimeout(() => poll(id), POLL_MS);
		}
	}
</script>

<h1>📤 Upload Solver</h1>
<p>
	Submit your WASM solver to the <a href="/leaderboard">leaderboard</a>. It is run on every level of
	the group you pick, so it has to work well in general. To try it on a single map first, use the
	<a href="/playground">playground</a>.
</p>

{#if error}
	<div class="error">{error}</div>
{/if}

<form class="upload-area" onsubmit={handleSubmit}>
	<h2>Submit</h2>
	<label>
		Solver (.wasm)
		<input type="file" accept=".wasm" onchange={handleFileSelect} required />
	</label>
	<label>
		Solver name
		<input type="text" bind:value={solverName} maxlength="255" required />
	</label>
	<label>
		Method (optional, shown on the leaderboard)
		<select bind:value={methodId} disabled={methods.length === 0}>
			<option value="">Other or not specified</option>
			{#each methods as m}
				<option value={m.id}>{m.name}</option>
			{/each}
		</select>
	</label>
	{#if method}
		<p class="hint">
			Pick the one your solver is mainly based on. Introduced in
			<a href={method.paper.url} target="_blank" rel="noopener">{method.paper.title}</a>,
			{method.paper.authors}, {method.paper.year}.
		</p>
	{/if}
	<label>
		Levels
		<select bind:value={suiteName} disabled={suites.length === 0}>
			{#each suites as suite}
				<option value={suite.name}>{suiteLabel(suite.name)} ({levelCount(suite)} levels)</option>
			{/each}
		</select>
	</label>
	<p class="hint">
		Solvers submitted to all maps are also ranked in every group. We also run each solver on secret
		maps, to check that it hasn't memorised the public ones.
	</p>
	<label>
		API key
		<input type="password" bind:value={apiKey} autocomplete="off" required />
	</label>
	<button type="submit" disabled={busy || !file || suites.length === 0}>
		{busy ? 'Submitting...' : 'Submit solver'}
	</button>
</form>

{#if submission}
	<div class="upload-area" data-testid="progress">
		<h2>{submission.solver_name}</h2>
		<progress value={submission.levels_done} max={submission.levels}></progress>
		<p>
			{submission.levels_done} of {submission.levels} levels run, {submission.levels_solved} solved.
			{#if submission.under_review}
				🔍 Held for review: results on the public maps differ a lot from those on our secret maps.
				It will appear on the leaderboard once approved.
			{:else if submission.completed}
				✅ Done, see the <a href="/leaderboard">leaderboard</a>.
			{:else}
				⏳ {submission.levels_done === submission.levels ? 'Running final checks.' : ''}
				This continues if you leave the page.
			{/if}
		</p>
		{#if failures.length > 0}
			<details>
				<summary>Failed levels ({failures.length})</summary>
				<ul>
					{#each failures as f}
						<li>{f.scenario_id}, {f.num_agents} agents: {f.error_message}</li>
					{/each}
				</ul>
			</details>
		{/if}
	</div>
{/if}

<form class="upload-area" onsubmit={handleRegister}>
	<h2>No API key yet?</h2>
	<label>
		Username (shown on the leaderboard)
		<input type="text" bind:value={username} maxlength="255" required />
	</label>
	<label>
		Email
		<input type="email" bind:value={email} maxlength="255" required />
	</label>
	<button type="submit" disabled={busy}>Create API key</button>
	{#if newApiKey}
		<div class="success">
			Your API key is <code>{newApiKey}</code>. Save it now, it won't be shown again. You can
			<a href="/account">link your GitHub account or ORCID iD</a> with it.
		</div>
	{/if}
</form>

<div class="requirements">
	<h2>Solver Requirements</h2>
	<ul>
		<li>A WebAssembly component, see <a href="/docs">how to build one</a></li>
		<li>
			Exports the <code>solve</code> function per the
			<a href="/docs">WIT interface</a>
		</li>
		<li>No external dependencies (filesystem, network)</li>
		<li>Maximum binary size: 10 MB</li>
	</ul>
	<p>
		We store the files of the 20 best solvers in each ranking, to run them on levels we add later.
		We don't publish them. All other files are deleted after running.
	</p>
</div>

<style>
	.upload-area {
		background: #1a1a2e;
		border-radius: 8px;
		padding: 1.5rem;
		margin: 1.5rem 0;
	}

	.upload-area h2 {
		margin-top: 0;
		font-size: 1.1rem;
		color: #4fc3f7;
	}

	.hint {
		color: #888;
		font-size: 0.9rem;
		margin-bottom: 1rem;
	}

	label {
		display: block;
		margin-bottom: 1rem;
	}

	input,
	select {
		display: block;
		box-sizing: border-box;
		width: 100%;
		max-width: 28rem;
		margin-top: 0.25rem;
		background: #2a2a4a;
		border: 1px solid #3a3a5a;
		border-radius: 4px;
		padding: 0.5rem;
		color: #eee;
		font: inherit;
	}

	progress {
		width: 100%;
	}

	button {
		background: #4fc3f7;
		color: #000;
		border: none;
		border-radius: 4px;
		padding: 0.75rem 1.5rem;
		cursor: pointer;
		font-weight: 500;
		font-size: 1rem;
	}

	button:hover:not(:disabled) {
		background: #81d4fa;
	}

	button:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}

	.error {
		background: #4a1a1a;
		border: 1px solid #f44336;
		border-radius: 4px;
		padding: 0.75rem;
		color: #f44336;
		margin-top: 1rem;
	}

	.success {
		background: #1a4a1a;
		border: 1px solid #4caf50;
		border-radius: 4px;
		padding: 0.75rem;
		color: #4caf50;
		margin-top: 1rem;
	}

	.requirements {
		background: #1a1a2e;
		border-radius: 8px;
		padding: 1.5rem;
	}

	.requirements h2 {
		margin-top: 0;
		color: #4fc3f7;
	}

	.requirements p {
		color: #aaa;
	}

	.requirements ul {
		color: #aaa;
		padding-left: 1.5rem;
	}

	.requirements li {
		margin: 0.5rem 0;
	}

	code {
		background: #2a2a4a;
		padding: 0.1rem 0.3rem;
		border-radius: 3px;
		font-size: 0.9em;
	}
</style>
