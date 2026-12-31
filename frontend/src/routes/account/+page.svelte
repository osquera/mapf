<script lang="ts">
	import { onMount } from 'svelte';
	import { backendClient, type Account, type Provider } from '$lib/api';
	import { finishSignIn, startSignIn } from '$lib/sign-in';
	import AccountLink from '$lib/components/AccountLink.svelte';

	let apiKey = $state('');
	let account = $state<Account | null>(null);
	let providers: Provider[] = $state([]);
	let busy = $state(true);
	let error: string | null = $state(null);

	onMount(() =>
		attempt(async () => {
			const params = new URLSearchParams(location.search);
			if (params.size > 0) {
				// The code only works once, so keep it out of the history
				history.replaceState(history.state, '', location.pathname);
			}
			providers = await backendClient.getProviders();
			const signIn = finishSignIn(params);
			if (!signIn) return;
			apiKey = signIn.apiKey;
			backendClient.setApiKey(apiKey);
			account = await backendClient.getAccount();
			account = await backendClient.linkAccount(signIn);
		})
	);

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

	function handleOpen(event: SubmitEvent) {
		event.preventDefault();
		return attempt(async () => {
			account = null;
			backendClient.setApiKey(apiKey.trim());
			account = await backendClient.getAccount();
		});
	}

	const link = (provider: Provider) =>
		attempt(async () => {
			location.assign(await startSignIn(provider, apiKey.trim()));
		});

	const unlink = (provider: Provider) =>
		attempt(async () => {
			await backendClient.unlinkAccount(provider.id);
			account = await backendClient.getAccount();
		});
</script>

<h1>👤 Account</h1>
<p>
	Link your GitHub account or ORCID iD to show who is behind your solvers. You sign in there, so
	nobody else can use your name. Everyone can see linked accounts on the
	<a href="/leaderboard">leaderboard</a>.
</p>

{#if error}
	<p class="error">{error}</p>
{/if}

{#if account}
	<section data-testid="account">
		<h2>{account.username}</h2>
		{#each providers as provider}
			{@const linked = account.linked.find((l) => l.provider === provider.id)}
			<div class="provider">
				<span class="name">{provider.name}</span>
				{#if linked}
					<AccountLink provider={provider.id} handle={linked.handle} full />
					<button disabled={busy} onclick={() => unlink(provider)}>Unlink</button>
				{:else}
					<button disabled={busy} onclick={() => link(provider)}>Link {provider.name}</button>
				{/if}
			</div>
		{:else}
			<p>Linking accounts is not available right now.</p>
		{/each}
	</section>
{:else}
	<form onsubmit={handleOpen}>
		<label>
			API key
			<input type="password" bind:value={apiKey} autocomplete="off" required />
		</label>
		<button type="submit" disabled={busy}>Open</button>
		<p class="hint">No API key yet? <a href="/upload">Create one</a></p>
	</form>
{/if}

<style>
	form,
	section {
		background: #1a1a2e;
		border-radius: 8px;
		padding: 1.5rem;
		margin: 1.5rem 0;
	}

	h2 {
		margin-top: 0;
		font-size: 1.1rem;
		color: #4fc3f7;
	}

	input {
		display: block;
		box-sizing: border-box;
		width: 100%;
		max-width: 28rem;
		margin: 0.25rem 0 1rem;
		background: #2a2a4a;
		border: 1px solid #3a3a5a;
		border-radius: 4px;
		padding: 0.5rem;
		color: #eee;
		font: inherit;
	}

	.provider {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 1rem;
		margin-top: 1rem;
	}

	.name {
		width: 4rem;
	}

	button {
		background: #4fc3f7;
		color: #000;
		border: none;
		border-radius: 4px;
		padding: 0.5rem 1rem;
		cursor: pointer;
		font: inherit;
		font-weight: 500;
	}

	button:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}

	.hint {
		color: #888;
		font-size: 0.9rem;
	}

	.error {
		color: #f44336;
	}
</style>
