<script lang="ts">
	import '../app.css';
	import ThemeButton from '$lib/components/ThemeButton.svelte';
	import type { Snippet } from 'svelte';
	import { page } from '$app/state';

	interface Props {
		children: Snippet;
	}

	let { children }: Props = $props();

	const links = [
		{ href: '/leaderboard', label: 'Leaderboard' },
		{ href: '/playground', label: 'Playground' },
		{ href: '/docs', label: 'Docs' },
		{ href: '/upload', label: 'Submit' },
		{ href: '/account', label: 'Account' }
	];
</script>

<svelte:head>
	<title>mapf.dev</title>
</svelte:head>

<div class="flex min-h-screen flex-col">
	<header class="border-b border-line">
		<nav
			class="mx-auto flex max-w-6xl flex-wrap items-baseline gap-x-4 gap-y-2 px-5 py-4 text-[0.95rem] sm:gap-x-6 sm:px-8"
		>
			<a
				href="/"
				aria-current={page.url.pathname === '/' ? 'page' : undefined}
				class="mr-auto font-semibold tracking-tight text-ink no-underline"
			>
				mapf.dev
			</a>
			<div class="self-center sm:order-last"><ThemeButton /></div>
			<!-- The links go below on phones -->
			<div class="w-full sm:hidden"></div>
			{#each links as { href, label } (href)}
				<a
					{href}
					aria-current={page.url.pathname === href ? 'page' : undefined}
					class="text-muted no-underline hover:text-ink aria-[current]:text-ink aria-[current]:underline aria-[current]:decoration-accent aria-[current]:decoration-2 aria-[current]:underline-offset-8"
				>
					{label}
				</a>
			{/each}
		</nav>
	</header>

	<main class="mx-auto w-full max-w-6xl flex-1 px-5 py-10 sm:px-8 sm:py-14">
		{@render children()}
	</main>

	<footer class="border-t border-line text-sm text-muted">
		<p class="mx-auto max-w-6xl px-5 py-6 sm:px-8">
			mapf.dev &copy; {new Date().getFullYear()} &middot;
			<a class="text-muted" href="/about">About</a> &middot;
			<a class="text-muted" href="/about#privacy">Privacy</a> &middot;
			<a class="text-muted" href="https://github.com/osquera/mapf">Source code</a> (AGPL-3.0)
		</p>
	</footer>
</div>
