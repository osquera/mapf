<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import {
		backendClient,
		type Account,
		type Method,
		type Paper,
		type SubmissionStatus,
		type Suite
	} from '$lib/api';
	import Button from '$lib/components/Button.svelte';
	import Field from '$lib/components/Field.svelte';
	import Notice from '$lib/components/Notice.svelte';
	import { cite } from '$lib/papers';
	import { levelCount, suiteLabel } from '$lib/suites';

	const POLL_MS = 2000;
	/** Choice in the list of methods, next to their ids */
	const OWN_PAPER = 'own-paper';

	let suites: Suite[] = $state([]);
	let suiteName = $state('all');
	let methods: Method[] = $state([]);
	let methodId = $state('');
	const method = $derived(methods.find((m) => m.id === methodId));
	let paperLink = $state('');
	/** What was found for `paperLink` */
	let paper = $state<Paper | null>(null);
	let paperError = $state('');
	let file: File | null = $state(null);
	let solverName = $state('');
	let account = $state<Account | null>(null);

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
			[suites, methods, account] = await Promise.all([
				backendClient.getSuites(),
				backendClient.getMethods(),
				backendClient.getAccount()
			]);
		} catch {
			error = 'The server could not be reached, so solvers cannot be submitted right now.';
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

	/** Show which paper will be linked. The server looks it up again when submitting */
	async function findPaper() {
		paper = null;
		paperError = '';
		const wanted = paperLink.trim();
		if (!wanted || !account) return;
		const isCurrent = () => wanted === paperLink.trim();
		try {
			const found = await backendClient.findPaper(wanted);
			if (isCurrent()) paper = found;
		} catch (e) {
			if (isCurrent()) paperError = e instanceof Error ? e.message : String(e);
		}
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

	function handleSubmit(event: SubmitEvent) {
		event.preventDefault();
		return attempt(async () => {
			if (!file) return;
			const wasmBytes = new Uint8Array(await file.arrayBuffer());
			const { submission_id } = await backendClient.submit({
				solver_name: solverName,
				suite: suiteName,
				...(methodId === OWN_PAPER
					? { paper: paperLink.trim() }
					: { method: methodId || undefined }),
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

<svelte:head>
	<title>Submit a solver · mapf.dev</title>
</svelte:head>

{#snippet step(number: number, title: string)}
	<h2 class="flex gap-3 border-b border-ink pb-2 text-xl font-semibold tracking-tight">
		<span class="text-muted">{number}</span>
		{title}
	</h2>
{/snippet}

<div class="max-w-2xl">
	<h1 class="text-3xl font-semibold tracking-tight">Submit a solver</h1>
	<p class="mt-3 text-muted">
		We run it on every level of the group you pick and rank it on the
		<a href="/leaderboard">leaderboard</a>. To try it on a single level first, use the
		<a href="/playground">Playground</a>.
	</p>

	<section class="mt-10">
		{@render step(1, 'Sign in')}
		<p class="mt-4">
			{#if account}
				Submitting as <a href="/account">{account.username}</a>.
			{:else}
				<a href="/account">Sign in</a> to submit your solver.
			{/if}
		</p>
	</section>

	<section class="mt-12">
		{@render step(2, 'Choose your solver')}
		<form class="mt-5 flex flex-col gap-6" onsubmit={handleSubmit}>
			<div>
				<Field label="Solver (.wasm)">
					<input
						type="file"
						accept=".wasm"
						onchange={handleFileSelect}
						aria-describedby="file-hint"
						required
					/>
				</Field>
				<p id="file-hint" class="mt-1.5 text-sm text-muted">
					A WebAssembly component of at most 10 MB. See <a href="/docs#build">how to build one</a>
					and <a href="/docs#paths">the rules</a>.
				</p>
			</div>
			<Field label="Solver name">
				<input class="control" type="text" bind:value={solverName} maxlength="255" required />
			</Field>
			<div>
				<Field label="Method or paper (optional, shown on the leaderboard)">
					<select class="control" bind:value={methodId}>
						<option value="">Not specified</option>
						<option value={OWN_PAPER}>Your own or another paper…</option>
						{#each methods as m}
							<option value={m.id}>{m.name}</option>
						{/each}
					</select>
				</Field>
				{#if method}
					<p class="mt-1.5 text-sm text-muted">
						Pick the one your solver is mainly based on. Introduced in
						<a href={method.paper.url} target="_blank" rel="noopener">{method.paper.title}</a>,
						{method.paper.authors}, {method.paper.year}.
					</p>
				{:else if methodId === OWN_PAPER}
					<div class="mt-4">
						<Field label="DOI or arXiv link">
							<input
								class="control"
								type="text"
								bind:value={paperLink}
								onchange={findPaper}
								maxlength="300"
								placeholder="https://arxiv.org/abs/…"
								aria-describedby="paper-hint"
								required
							/>
						</Field>
						<p id="paper-hint" class="mt-1.5 text-sm text-muted" aria-live="polite">
							{#if paper}
								Links to <a href={paper.url} target="_blank" rel="noopener">{paper.title}</a>,
								{cite(paper)}.
							{:else if paperError}
								{paperError}.
							{:else}
								The paper that describes your solver. We look up the title and authors.
							{/if}
						</p>
					</div>
				{/if}
			</div>
			<div>
				<Field label="Levels">
					<select
						class="control"
						bind:value={suiteName}
						disabled={suites.length === 0}
						aria-describedby="levels-hint"
					>
						{#each suites as suite}
							<option value={suite.name}>
								{suiteLabel(suite.name)} ({levelCount(suite)} levels)
							</option>
						{/each}
					</select>
				</Field>
				<p id="levels-hint" class="mt-1.5 text-sm text-muted">
					Solvers submitted to all maps are also ranked in every group. We also run each solver on
					secret maps, to check that it hasn't memorised the public ones.
				</p>
			</div>
			<div>
				<Button main type="submit" disabled={busy || !file || !account}>
					{busy ? 'Submitting…' : 'Submit solver'}
				</Button>
				<p class="mt-3 text-sm text-muted">
					We keep the files of the 20 best solvers in each ranking, to run them on levels we add
					later, and never publish them. All others are deleted after running.
				</p>
			</div>
			{#if error}
				<Notice error>{error}</Notice>
			{/if}
		</form>
	</section>

	<section class="mt-12">
		{@render step(3, 'Follow its progress')}
		{#if submission}
			<div class="mt-5" data-testid="progress">
				<h3 class="font-semibold wrap-anywhere">{submission.solver_name}</h3>
				<progress
					class="mt-3 block h-1.5 w-full appearance-none overflow-hidden rounded-full bg-line [&::-moz-progress-bar]:bg-accent [&::-webkit-progress-bar]:bg-line [&::-webkit-progress-value]:bg-accent"
					value={submission.levels_done}
					max={submission.levels}
					aria-label="Levels run"
				></progress>
				<p class="mt-2">
					{submission.levels_done} of {submission.levels} levels run, {submission.levels_solved}
					solved.
				</p>
				<p class="mt-1 text-muted" role="status">
					{#if submission.under_review}
						Held for review: results on the public maps differ a lot from those on our secret maps.
						It will appear on the leaderboard once approved.
					{:else if submission.completed}
						Done, see the <a href="/leaderboard">leaderboard</a>.
					{:else}
						{submission.levels_done === submission.levels ? 'Running final checks.' : ''}
						This continues if you leave the page.
					{/if}
				</p>
				{#if failures.length > 0}
					<details class="mt-4">
						<summary>Levels not solved ({failures.length})</summary>
						<ul class="mt-2 divide-y divide-line border-y border-line text-sm">
							{#each failures as f}
								<li class="py-2 wrap-anywhere">
									{f.scenario_id}, {f.num_agents} agents:
									<span class="text-muted">{f.error_message}</span>
								</li>
							{/each}
						</ul>
					</details>
				{/if}
			</div>
		{:else}
			<p class="mt-4 text-muted">Shown here once you have submitted a solver.</p>
		{/if}
	</section>
</div>
