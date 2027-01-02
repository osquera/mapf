<script lang="ts">
	import { onMount } from 'svelte';
	import { backendClient } from '$lib/api';
	import AccountLink from '$lib/components/AccountLink.svelte';
	import Button from '$lib/components/Button.svelte';
	import { mapPapers } from '$lib/suites';

	const AUTHOR = 'Anton Mosquera Storgaard';

	let version: number | null = $state(null);
	let copied = $state(false);

	const year = new Date().getFullYear();
	const bibtex = $derived(
		[
			'@misc{mapfdev,',
			`  author = {${AUTHOR}},`,
			'  title  = {mapf.dev: A benchmark for multi-agent path finding},',
			`  year   = {${year}},`,
			'  url    = {https://mapf.dev},',
			...(version ? [`  note   = {Level version ${version}}`] : []),
			'}'
		].join('\n')
	);

	onMount(async () => {
		try {
			version = (await backendClient.getVersions()).ranked;
		} catch (e) {
			// Only the note is missing then
			console.warn('Failed to load the level version', e);
		}
	});

	async function copy() {
		await navigator.clipboard.writeText(bibtex);
		copied = true;
	}
</script>

<svelte:head>
	<title>About · mapf.dev</title>
</svelte:head>

{#snippet heading(title: string, id?: string)}
	<h2 {id} class="mt-12 mb-4 border-b border-ink pb-2 text-xl font-semibold tracking-tight">
		{title}
	</h2>
{/snippet}

<article
	class="max-w-2xl leading-relaxed [&_li]:mb-2 [&_p]:mb-4 [&_ul]:mb-4 [&_ul]:list-disc [&_ul]:pl-5"
>
	<h1 class="mb-3 text-3xl font-semibold tracking-tight">About</h1>
	<p>
		mapf.dev is an open benchmark for multi-agent path finding. Published results are often hard to
		compare, because they come from different hardware, maps and time limits. Here every solver gets
		the same levels and limits, and its work is counted in instructions instead of seconds.
	</p>
	<p>
		It is a project by {AUTHOR} (<AccountLink provider="orcid" handle="0009-0001-1437-6004" />).
	</p>

	{@render heading('What the results show')}
	<p>
		The <a href="/leaderboard">leaderboard</a> compares how good a solver's solutions are, and how much
		work it needs on one thread. Keep in mind:
	</p>
	<ul>
		<li>Solvers that need many cores, a GPU or a commercial optimiser can't take part.</li>
		<li>
			An entry shows how one implementation does, not how good its method can be. The entries LaCAM,
			LNS and CBS by osquera are our own simple versions, not the code of the papers' authors.
		</li>
	</ul>

	{@render heading('How results are kept fair')}
	<ul>
		<li>The server checks that every solution follows <a href="/docs#paths">the rules</a>.</li>
		<li>
			Solvers also run on maps that are never published, to find those that have memorised answers.
		</li>
	</ul>

	{@render heading('Server')}
	<p>
		A rented virtual server with 4 cores of an AMD EPYC processor and 8 GB of memory, running
		Ubuntu. Each solver gets one core and 512 MB. The score counts instructions, so it doesn't
		depend on this hardware. Only the limit of 30 seconds per level does.
	</p>

	{@render heading('Cite', 'cite')}
	<p>
		There is no paper, so please cite the website. Scores from different versions of the levels
		can't be compared, so say which one you used. Please also cite the papers of the maps and of the
		methods you compare with.
	</p>
	<pre
		class="mb-3 overflow-x-auto rounded-md border border-line bg-surface px-4 py-3.5 font-mono text-[0.85em]">{bibtex}</pre>
	<Button onclick={copy}>{copied ? 'Copied' : 'Copy BibTeX'}</Button>

	{@render heading('Maps')}
	<p>
		The maps come from the <a href="https://movingai.com/benchmarks/">MovingAI benchmarks</a>, which
		are described in:
	</p>
	<ul>
		{#each mapPapers('all') as paper (paper.url)}
			<li>{paper.authors}, {paper.year}. <a href={paper.url}>{paper.title}</a>.</li>
		{/each}
	</ul>

	{@render heading('Your data', 'privacy')}
	<p>You don't need an account to look around. If you create one or submit a solver:</p>
	<ul>
		<li>
			<strong>Public:</strong> your username, linked GitHub and ORCID accounts, and the names, methods,
			papers and results of your solvers. The best solution of each level can be replayed by anyone.
		</li>
		<li>
			<strong>Not public:</strong> your solver files, and your email address if you sign in with it. We
			keep the files of the best solvers to run them on future levels, and delete the others after they
			have run.
		</li>
		<li>
			<strong>Cookies:</strong> one, which keeps you signed in for 30 days. Your choice of light or dark
			mode is only saved in your browser. There are no ads and no tracking.
		</li>
		<li>
			<strong>Logs and backups:</strong> the server logs IP addresses to handle errors and abuse. Logs
			and backups are deleted after about two weeks.
		</li>
		<li>
			<strong>Where:</strong> the website is hosted by Cloudflare, and the data is on a server rented
			from Contabo. We don't sell it or share it with anyone else.
		</li>
	</ul>
	<p>
		We use this data only to run the benchmark. Write to
		<a href="mailto:hello@mapf.dev">hello@mapf.dev</a> to see, correct or delete yours. If you are
		unhappy with how we handle it, you can complain to the
		<a href="https://www.datatilsynet.dk/english">Danish Data Protection Agency</a>.
	</p>

	{@render heading('Contact')}
	<p>
		Report mistakes and suggest maps on <a href="https://github.com/osquera/mapf/issues">GitHub</a>,
		where the source code is too (AGPL-3.0). For anything else, write to
		<a href="mailto:hello@mapf.dev">hello@mapf.dev</a>.
	</p>

	{@render heading('Support', 'support')}
	<p>
		mapf.dev is free to use. If you'd like to help pay for the server, you can donate through
		<a href="https://github.com/sponsors/osquera">GitHub Sponsors</a> or
		<a href="https://ko-fi.com/osquera">Ko-fi</a>. Donations have no influence on results or
		rankings.
	</p>
</article>
