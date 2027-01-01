<script lang="ts">
	import { onMount } from 'svelte';
	import { beforeNavigate } from '$app/navigation';
	import { backendClient, type Account, type NewKey, type Provider } from '$lib/api';
	import AccountLink from '$lib/components/AccountLink.svelte';
	import Button from '$lib/components/Button.svelte';
	import Field from '$lib/components/Field.svelte';
	import Notice from '$lib/components/Notice.svelte';
	import { finishSignIn, startSignIn } from '$lib/sign-in';

	/** Where an error is shown */
	type Place = 'page' | 'create' | 'open';

	let username = $state('');
	let email = $state('');
	let apiKey = $state('');
	/** Only set right after it was created */
	let newKey: string | null = $state(null);
	/** Whether the new key replaced another one */
	let replaced = $state(false);
	/** Null until the visitor tries to copy the new key */
	let copied: boolean | null = $state(null);
	let account = $state<Account | null>(null);
	let providers: Provider[] = $state([]);
	let busy = $state(true);
	let error = $state<{ place: Place; message: string } | null>(null);

	onMount(() =>
		attempt('page', async () => {
			const params = new URLSearchParams(location.search);
			if (params.size > 0) {
				// The code only works once, so keep it out of the history
				history.replaceState(history.state, '', location.pathname);
			}
			providers = await backendClient.getProviders();
			const signIn = finishSignIn(params);
			if (!signIn) return;
			if (signIn.apiKey === null) {
				await showReplacement(await backendClient.recoverKey(signIn));
				return;
			}
			apiKey = signIn.apiKey;
			backendClient.setApiKey(apiKey);
			account = await backendClient.getAccount();
			account = await backendClient.linkAccount(signIn);
		})
	);

	// A lost key can't be replaced, and linking an account leaves the page too
	beforeNavigate(({ willUnload, cancel }) => {
		if (!newKey || copied) return;
		// The browser asks by itself if the page unloads
		if (willUnload || !confirm("You haven't copied your API key. Leave without it?")) cancel();
	});

	/** Run an action, showing its error if it fails */
	async function attempt(place: Place, action: () => Promise<void>) {
		busy = true;
		error = null;
		try {
			await action();
		} catch (e) {
			// What fetch throws if there is no answer
			const offline = e instanceof TypeError;
			const message = e instanceof Error ? e.message : String(e);
			error = { place, message: offline ? 'The server could not be reached.' : message };
		} finally {
			busy = false;
		}
	}

	function handleCreate(event: SubmitEvent) {
		event.preventDefault();
		return attempt('create', async () => {
			const name = username.trim();
			showKey(await backendClient.register({ username: name, email, key_name: 'web' }));
			account = { username: name, linked: [] };
		});
	}

	function showKey({ api_key }: NewKey) {
		apiKey = newKey = api_key;
		copied = null;
		backendClient.setApiKey(api_key);
	}

	async function showReplacement(key: NewKey) {
		replaced = true;
		showKey(key);
		account ??= { username: key.username, linked: [] };
		account = await backendClient.getAccount();
	}

	const replaceKey = () =>
		attempt('page', async () => {
			if (!confirm('Replace your API key? The current one will stop working.')) return;
			await showReplacement(await backendClient.replaceKey());
		});

	const recover = (provider: Provider) =>
		attempt('open', async () => {
			location.assign(await startSignIn(provider, null));
		});

	function handleOpen(event: SubmitEvent) {
		event.preventDefault();
		return attempt('open', async () => {
			backendClient.setApiKey(apiKey.trim());
			account = await backendClient.getAccount();
		});
	}

	async function copyKey() {
		try {
			await navigator.clipboard.writeText(apiKey);
			copied = true;
		} catch {
			copied = false;
		}
	}

	const link = (provider: Provider) =>
		attempt('page', async () => {
			location.assign(await startSignIn(provider, apiKey.trim()));
		});

	const unlink = (provider: Provider) =>
		attempt('page', async () => {
			await backendClient.unlinkAccount(provider.id);
			account = await backendClient.getAccount();
		});

	/** Move on to what replaced the form, which also makes screen readers read it */
	function focus(node: HTMLElement, active: unknown) {
		const update = (active: unknown) => {
			if (active) node.focus();
		};
		update(active);
		return { update };
	}
</script>

<svelte:head>
	<title>Account · mapf.dev</title>
</svelte:head>

{#snippet errorAt(place: Place)}
	{#if error?.place === place}
		<div class="mt-6"><Notice error>{error.message}</Notice></div>
	{/if}
{/snippet}

<h1 class="text-3xl font-semibold tracking-tight">Account</h1>
{#if !account}
	<p class="mt-3 max-w-2xl text-muted">
		You need an account to submit solvers to the <a href="/leaderboard">leaderboard</a>. There is no
		password. You get an API key instead, which is the only way into your account.
	</p>
{/if}

{@render errorAt('page')}

{#if account}
	{#if newKey}
		<section class="mt-10 max-w-2xl">
			<h2 class="border-b border-ink pb-2 text-xl font-semibold tracking-tight">
				Save your {replaced ? 'new' : ''} API key
			</h2>
			<p id="key-warning" class="mt-4">
				{replaced ? 'Your old key no longer works.' : 'Your account has been created.'}
				Copy the key now and keep it somewhere safe:
				<strong class="font-semibold">it can't be shown again.</strong>
				{#if account.linked.length === 0 && providers.length > 0}
					If you lose it, you can only get a new one with a linked account, so link one below.
				{/if}
			</p>
			<div class="mt-5 flex flex-col gap-3 sm:flex-row sm:items-end">
				<div class="sm:w-96">
					<Field label="API key">
						<input
							class="control font-mono"
							value={newKey}
							readonly
							aria-describedby="key-warning"
							onfocus={(e) => e.currentTarget.select()}
							oncopy={() => (copied = true)}
							use:focus={newKey}
						/>
					</Field>
				</div>
				<Button main onclick={copyKey}>Copy key</Button>
			</div>
			<p role="status" class="mt-2 min-h-5 text-sm text-muted">
				{#if copied}
					Copied.
				{:else if copied === false}
					Your browser didn't allow copying. Select the key and copy it yourself.
				{/if}
			</p>
		</section>
	{/if}

	<section class="mt-10 max-w-2xl" data-testid="account">
		<h2
			class="border-b border-ink pb-2 text-xl font-semibold tracking-tight wrap-anywhere outline-none"
			tabindex="-1"
			use:focus={!newKey}
		>
			{account.username}
		</h2>
		<p class="mt-4">
			<a href="/upload">Submit a solver</a> with your API key.
		</p>

		<h3 class="mt-10 font-semibold">Linked accounts</h3>
		<p class="mt-1 text-muted">
			Link GitHub or ORCID to show who is behind your solvers. You sign in there, which proves that
			they are yours. Linked accounts are shown on the leaderboard, and let you replace a lost API
			key.
		</p>
		<ul class="mt-4 divide-y divide-line border-y border-line">
			{#each providers as provider}
				{@const linked = account.linked.find((l) => l.provider === provider.id)}
				<li class="flex flex-wrap items-center gap-x-4 gap-y-1 py-3">
					<span class="flex-1 sm:w-16 sm:flex-none">{provider.name}</span>
					<span class="order-last w-full text-sm text-muted sm:order-none sm:w-auto sm:flex-1">
						{#if linked}
							<AccountLink provider={provider.id} handle={linked.handle} full />
						{:else}
							Not linked
						{/if}
					</span>
					<Button
						disabled={busy}
						aria-label="{linked ? 'Unlink' : 'Link'} {provider.name}"
						onclick={() => (linked ? unlink(provider) : link(provider))}
					>
						{linked ? 'Unlink' : 'Link'}
					</Button>
				</li>
			{:else}
				<li class="py-3 text-muted">Linking accounts is not available right now.</li>
			{/each}
		</ul>

		<h3 class="mt-10 font-semibold">API key</h3>
		<p class="mt-1 mb-4 text-muted">
			Replace it if someone else may have seen it. The current one stops working right away.
		</p>
		<Button disabled={busy} onclick={replaceKey}>Replace API key</Button>
	</section>
{:else}
	<div class="mt-10 grid gap-14 md:grid-cols-2 md:gap-16">
		<section>
			<h2 class="border-b border-ink pb-2 text-xl font-semibold tracking-tight">
				Create an account
			</h2>
			<form class="mt-5 flex flex-col gap-5" onsubmit={handleCreate}>
				<Field label="Username (shown on the leaderboard)">
					<input
						class="control"
						bind:value={username}
						autocomplete="username"
						maxlength="255"
						required
					/>
				</Field>
				<div>
					<Field label="Email (not shown publicly)">
						<input
							class="control"
							type="email"
							bind:value={email}
							autocomplete="email"
							maxlength="255"
							aria-describedby="email-hint"
							required
						/>
					</Field>
					<p id="email-hint" class="mt-1.5 text-sm text-muted">
						Each address can be used for one account.
					</p>
				</div>
				<div><Button main type="submit" disabled={busy}>Create account</Button></div>
			</form>
			{@render errorAt('create')}
		</section>

		<section>
			<h2 class="border-b border-ink pb-2 text-xl font-semibold tracking-tight">
				Open your account
			</h2>
			<form class="mt-5 flex flex-col gap-5" onsubmit={handleOpen}>
				<div>
					<Field label="API key">
						<input
							class="control"
							type="password"
							bind:value={apiKey}
							autocomplete="off"
							aria-describedby="key-hint"
							required
						/>
					</Field>
					<p id="key-hint" class="mt-1.5 text-sm text-muted">
						The key you got when you created your account. We only store a hash of it, so we can't
						send it to you again.
					</p>
				</div>
				<div><Button type="submit" disabled={busy}>Open account</Button></div>
			</form>
			{@render errorAt('open')}
			{#if providers.length > 0}
				<h3 class="mt-10 font-semibold">Lost your key?</h3>
				<p class="mt-1 text-muted">
					If you linked an account, you can sign in there to get a new key.
				</p>
				<div class="mt-4 flex flex-wrap gap-3">
					{#each providers as provider}
						<Button disabled={busy} onclick={() => recover(provider)}>
							Sign in with {provider.name}
						</Button>
					{/each}
				</div>
			{/if}
		</section>
	</div>
{/if}
