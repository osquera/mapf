<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { backendClient, type Account, type Provider, type SignInResult } from '$lib/api';
	import AccountLink from '$lib/components/AccountLink.svelte';
	import Button from '$lib/components/Button.svelte';
	import Field from '$lib/components/Field.svelte';
	import Notice from '$lib/components/Notice.svelte';
	import { finishSignIn, startSignIn, type Purpose } from '$lib/sign-in';

	type View =
		| 'loading'
		| 'signed-out'
		/** A link has been sent */
		| 'sent'
		/** The visitor has opened such a link */
		| 'confirm'
		/** New users pick a username */
		| 'username'
		| 'account';

	let view: View = $state('loading');
	let account = $state<Account | null>(null);
	let providers: Provider[] = $state([]);
	let canEmail = $state(false);
	let email = $state('');
	let username = $state('');
	/** Of an unfinished sign-in */
	let token = '';
	/** Only set right after it was created */
	let newKey: string | null = $state(null);
	/** Null until the user tries to copy the new key */
	let copied: boolean | null = $state(null);
	let busy = $state(true);
	let error: string | null = $state(null);

	onMount(load);

	async function load() {
		const params = new URLSearchParams(location.search);
		const emailed = new URLSearchParams(location.hash.slice(1)).get('token');
		if (params.size > 0 || emailed) {
			// They only work once, so keep them out of the history
			history.replaceState(history.state, '', location.pathname);
		}
		await attempt(async () => {
			const [options, current] = await Promise.all([
				backendClient.getSignInOptions(),
				backendClient.getAccount()
			]);
			({ providers, email: canEmail } = options);
			account = current;
			if (emailed) {
				// Not by itself: email scanners open links too, and someone may have sent a
				// link to their own account
				token = emailed;
				view = 'confirm';
				return;
			}
			view = account ? 'account' : 'signed-out';
			const result = finishSignIn(params);
			if (result?.purpose === 'link') {
				account = await backendClient.linkAccount(result.proof);
			} else if (result) {
				await handleResult(await backendClient.signInWith(result.proof));
			}
		});
	}

	/** Run an action, showing its error if it fails */
	async function attempt(action: () => Promise<void>) {
		busy = true;
		error = null;
		try {
			await action();
		} catch (e) {
			// What fetch throws if there is no answer
			const offline = e instanceof TypeError;
			const message = e instanceof Error ? e.message : String(e);
			error = offline ? 'The server could not be reached.' : message;
		} finally {
			busy = false;
		}
	}

	async function handleResult(result: SignInResult) {
		if (result.signed_in) {
			account = await backendClient.getAccount();
			if (!account) throw new Error('Your browser blocked the cookie that keeps you signed in.');
			await show('account');
		} else {
			token = result.token;
			username = result.suggested_username ?? '';
			await show('username');
		}
	}

	/** Move on to another view, and make screen readers read it */
	async function show(next: View) {
		view = next;
		await tick();
		document.getElementById('view-title')?.focus();
	}

	const goTo = (provider: Provider, purpose: Purpose) =>
		attempt(async () => location.assign(await startSignIn(provider, purpose)));

	function handleEmail(event: SubmitEvent) {
		event.preventDefault();
		return attempt(async () => {
			await backendClient.sendSignInLink(email);
			await show('sent');
		});
	}

	const confirmEmail = () =>
		attempt(async () => {
			try {
				await handleResult(await backendClient.finishSignIn(token));
			} catch (e) {
				view = account ? 'account' : 'signed-out';
				throw e;
			}
		});

	function handleUsername(event: SubmitEvent) {
		event.preventDefault();
		return attempt(async () =>
			handleResult(await backendClient.finishSignIn(token, username.trim()))
		);
	}

	const signOut = () =>
		attempt(async () => {
			await backendClient.signOut();
			account = newKey = null;
			await show('signed-out');
		});

	const unlink = (provider: Provider) =>
		attempt(async () => {
			await backendClient.unlinkAccount(provider.id);
			account = await backendClient.getAccount();
			if (!account) view = 'signed-out';
		});

	const createKey = () =>
		attempt(async () => {
			const question = 'Replace your API key? The current one will stop working.';
			if (account!.has_api_key && !confirm(question)) return;
			newKey = await backendClient.createKey();
			copied = null;
			account!.has_api_key = true;
		});

	async function copyKey() {
		try {
			await navigator.clipboard.writeText(newKey!);
			copied = true;
		} catch {
			copied = false;
		}
	}
</script>

<svelte:head>
	<title>Account · mapf.dev</title>
</svelte:head>

<!-- A link from an email may be pasted while this page is open -->
<svelte:window onhashchange={() => location.hash && load()} />

{#snippet title(text: string)}
	<h2
		id="view-title"
		class="border-b border-ink pb-2 text-xl font-semibold tracking-tight wrap-anywhere outline-none"
		tabindex="-1"
	>
		{text}
	</h2>
{/snippet}

<h1 class="text-3xl font-semibold tracking-tight">Account</h1>
{#if view === 'signed-out'}
	<p class="mt-3 max-w-2xl text-muted">
		You need an account to submit solvers to the <a href="/leaderboard">leaderboard</a>. If you
		don't have one yet, it is created when you sign in.
	</p>
{/if}

{#if error}
	<div class="mt-6 max-w-2xl"><Notice error>{error}</Notice></div>
{/if}

{#if view === 'signed-out'}
	<section class="mt-10 max-w-md">
		{@render title('Sign in')}
		{#if providers.length > 0}
			<div class="mt-5 flex flex-col gap-3">
				{#each providers as provider}
					<Button disabled={busy} onclick={() => goTo(provider, 'sign-in')}>
						Continue with {provider.name}
					</Button>
				{/each}
			</div>
			<p class="mt-3 text-sm text-muted">Shown next to your solvers on the leaderboard.</p>
		{/if}
		{#if canEmail}
			<form class="mt-8 flex flex-col gap-4" onsubmit={handleEmail}>
				<div>
					<Field label={providers.length > 0 ? 'Or use your email address' : 'Email address'}>
						<input
							class="control"
							type="email"
							bind:value={email}
							autocomplete="email"
							maxlength="254"
							aria-describedby="email-hint"
							required
						/>
					</Field>
					<p id="email-hint" class="mt-1.5 text-sm text-muted">
						We'll send you a link to sign in with. Your address is not shown publicly.
					</p>
				</div>
				<Button main type="submit" disabled={busy}>Email me a link</Button>
			</form>
		{/if}
		{#if !canEmail && providers.length === 0}
			<p class="mt-5 text-muted">Signing in is not available right now.</p>
		{/if}
	</section>
{:else if view === 'sent'}
	<section class="mt-10 max-w-md">
		{@render title('Check your inbox')}
		<p class="mt-4">
			We sent a link to <strong class="font-semibold wrap-anywhere">{email}</strong>. Open it within
			15 minutes to sign in.
		</p>
		<p class="mt-2 mb-5 text-muted">Nothing there? Have a look in your spam folder.</p>
		<Button onclick={() => show('signed-out')}>Use another address</Button>
	</section>
{:else if view === 'confirm'}
	<section class="mt-10 max-w-md">
		{@render title('Sign in to mapf.dev')}
		<p class="mt-4 mb-5 text-muted">
			Only continue if you asked for this email yourself.
			{#if account}You are now signed in as {account.username}.{/if}
		</p>
		<Button main disabled={busy} onclick={confirmEmail}>Sign in</Button>
	</section>
{:else if view === 'username'}
	<section class="mt-10 max-w-md">
		{@render title('Choose a username')}
		<p class="mt-4 text-muted">
			You are new here. If you already have an account, sign in the way you did before.
		</p>
		<form class="mt-5 flex flex-col gap-4" onsubmit={handleUsername}>
			<div>
				<Field label="Username">
					<input
						class="control"
						bind:value={username}
						autocomplete="username"
						maxlength="40"
						aria-describedby="username-hint"
						required
					/>
				</Field>
				<p id="username-hint" class="mt-1.5 text-sm text-muted">
					Shown on the leaderboard. You can use a-z, 0-9, dots, - and _
				</p>
			</div>
			<div class="flex flex-wrap gap-3">
				<Button main type="submit" disabled={busy}>Create account</Button>
				<Button disabled={busy} onclick={() => show('signed-out')}>Cancel</Button>
			</div>
		</form>
	</section>
{:else if view === 'account' && account}
	<section class="mt-10 max-w-2xl" data-testid="account">
		{@render title(account.username)}
		<div class="mt-4 flex flex-wrap items-center justify-between gap-4">
			<p>
				<a href="/upload">Submit a solver</a>
				{#if account.email}
					<span class="block text-sm wrap-anywhere text-muted">
						{account.email} (not shown publicly)
					</span>
				{/if}
			</p>
			<Button disabled={busy} onclick={signOut}>Sign out</Button>
		</div>

		<h3 class="mt-10 font-semibold">Linked accounts</h3>
		<p class="mt-1 text-muted">
			Shown on the leaderboard, so that people can see who is behind your solvers. You can sign in
			here with each of them.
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
						onclick={() => (linked ? unlink(provider) : goTo(provider, 'link'))}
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
			Only needed to submit solvers from a script. It can't be used for anything else.
		</p>
		{#if newKey}
			<div class="mb-4">
				<div class="flex flex-col gap-3 sm:flex-row sm:items-end">
					<div class="sm:w-96">
						<Field label="New API key">
							<input
								class="control font-mono"
								value={newKey}
								readonly
								aria-describedby="key-hint"
								onfocus={(e) => e.currentTarget.select()}
							/>
						</Field>
					</div>
					<Button main onclick={copyKey}>Copy key</Button>
				</div>
				<p id="key-hint" class="mt-1.5 text-sm text-muted">
					Copy it now, since it can't be shown again.
				</p>
				<p role="status" class="min-h-5 text-sm text-muted">
					{#if copied}
						Copied.
					{:else if copied === false}
						Your browser didn't allow copying. Select the key and copy it yourself.
					{/if}
				</p>
			</div>
		{/if}
		<Button disabled={busy} onclick={createKey}>
			{account.has_api_key ? 'Replace API key' : 'Create API key'}
		</Button>
	</section>
{/if}
