import { test, expect, type Page } from '@playwright/test';

const github = 'https://github.com/login/oauth/authorize';
const newKey = 'abcdefghijklmnopqrstuvwxyz012345';
const ann = { username: 'ann', email: 'ann@example.com', has_api_key: false, linked: [] };

type Linked = { provider: string; handle: string }[];
type Account = Omit<typeof ann, 'linked'> & { linked: Linked };

/** A backend that believes everyone. Nobody is signed in unless `account` is given */
async function mockBackend(page: Page, account: Account | null = null) {
	const state = { account, known: true, requests: [] as [string, unknown][] };
	const provider = { id: 'github', name: 'GitHub', authorize_url: github, pkce: true };
	await page.route('http://localhost:3000/**', (route) => {
		const request = route.request();
		const call = `${request.method()} ${new URL(request.url()).pathname}`;
		const body = request.postDataJSON();
		if (request.method() !== 'GET') state.requests.push([call, body]);
		const fail = (status: number, error: string) => route.fulfill({ status, json: { error } });

		switch (call) {
			case 'GET /api/auth/providers':
				return route.fulfill({ json: { providers: [provider], email: true } });
			case 'POST /api/auth/email':
				return route.fulfill({ status: 204 });
			case 'POST /api/auth/oauth':
			case 'POST /api/auth/finish': {
				if (body.token === 'old') return fail(400, 'This sign-in has expired');
				if (body.username === 'taken') return fail(400, 'This username is taken');
				if (!state.known && !body.username) {
					const suggested_username = body.provider ? 'octocat' : null;
					return route.fulfill({ json: { signed_in: false, token: 'new', suggested_username } });
				}
				state.account = { ...ann, username: body.username ?? 'ann' };
				return route.fulfill({ json: { signed_in: true } });
			}
		}
		if (!state.account) return fail(401, 'You are not signed in');
		switch (call) {
			case 'DELETE /api/auth/session':
				state.account = null;
				return route.fulfill({ status: 204 });
			case 'POST /api/account/key':
				state.account.has_api_key = true;
				return route.fulfill({ json: { api_key: newKey } });
			case 'POST /api/account/links':
				state.account = { ...state.account, linked: [{ provider: 'github', handle: 'octocat' }] };
				break;
			case 'DELETE /api/account/links/github':
				state.account = { ...state.account, linked: [] };
				return route.fulfill({ status: 204 });
		}
		return route.fulfill({ json: state.account });
	});
	return state;
}

/** Come back from GitHub right away */
async function mockGitHub(page: Page, result: string) {
	await page.route(`${github}**`, (route) => {
		const state = new URL(route.request().url()).searchParams.get('state');
		const back = `${new URL(page.url()).origin}/account?${result}&state=${state}`;
		const body = `<script>location.href = ${JSON.stringify(back)}</script>`;
		return route.fulfill({ contentType: 'text/html', body });
	});
}

const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });
const proof = {
	provider: 'github',
	code: 'abc',
	code_verifier: expect.stringMatching(/^[\w-]{43}$/)
};

test('signs in with GitHub and out again', async ({ page }) => {
	const backend = await mockBackend(page);
	await mockGitHub(page, 'code=abc');
	await page.goto('/account');
	await button(page, 'Continue with GitHub').click();

	await expect(page.getByRole('heading', { name: 'ann' })).toBeFocused();
	expect(backend.requests).toEqual([['POST /api/auth/oauth', proof]]);
	expect(new URL(page.url()).search).toBe('');
	expect(await page.evaluate(() => sessionStorage.getItem('sign-in'))).toBeNull();

	// Still signed in later
	await page.reload();
	await expect(page.getByText('ann@example.com')).toBeVisible();
	await button(page, 'Sign out').click();
	await expect(button(page, 'Continue with GitHub')).toBeVisible();
	await expect(page.getByTestId('account')).toHaveCount(0);
});

test('lets new users pick a username', async ({ page }) => {
	const backend = await mockBackend(page);
	backend.known = false;
	await mockGitHub(page, 'code=abc');
	await page.goto('/account');
	await button(page, 'Continue with GitHub').click();

	const username = page.getByLabel('Username');
	await expect(username).toHaveValue('octocat');
	await username.fill('taken');
	await page.keyboard.press('Enter');
	await expect(page.getByRole('alert')).toHaveText('This username is taken');
	await username.fill(' bob ');
	await button(page, 'Create account').click();
	await expect(page.getByRole('heading', { name: 'bob' })).toBeFocused();
	await expect(page.getByRole('alert')).toHaveCount(0);
	expect(backend.requests.at(-1)).toEqual([
		'POST /api/auth/finish',
		{ token: 'new', username: 'bob' }
	]);
});

test('sends a link by email', async ({ page }) => {
	const backend = await mockBackend(page);
	await page.goto('/account');
	await page.getByLabel('email address').fill('ann@example.com');
	await page.keyboard.press('Enter');
	await expect(page.getByRole('heading', { name: 'Check your inbox' })).toBeFocused();
	await expect(page.getByText('ann@example.com')).toBeVisible();
	expect(backend.requests).toEqual([['POST /api/auth/email', { email: 'ann@example.com' }]]);
});

test('signs in with a link from an email, but only when asked to', async ({ page }) => {
	const backend = await mockBackend(page);
	await page.goto('/account#token=secret');
	await expect(button(page, 'Sign in')).toBeEnabled();
	expect(new URL(page.url()).hash).toBe('');
	expect(backend.requests).toEqual([]);
	await button(page, 'Sign in').click();
	await expect(page.getByRole('heading', { name: 'ann' })).toBeFocused();
	expect(backend.requests).toEqual([['POST /api/auth/finish', { token: 'secret' }]]);

	// Pasted while the page is open
	await page.evaluate(() => (location.hash = 'token=old'));
	await expect(page.getByText('You are now signed in as ann.')).toBeVisible();
	await button(page, 'Sign in').click();
	await expect(page.getByRole('alert')).toHaveText('This sign-in has expired');
	await expect(page.getByRole('heading', { name: 'ann' })).toBeVisible();
});

test('links and unlinks an account', async ({ page }) => {
	const backend = await mockBackend(page, ann);
	await mockGitHub(page, 'code=abc');
	await page.goto('/account');
	await button(page, 'Link GitHub').click();

	const link = page.getByRole('link', { name: 'octocat' });
	await expect(link).toHaveAttribute('href', 'https://github.com/octocat');
	expect(backend.requests).toEqual([['POST /api/account/links', proof]]);
	await button(page, 'Unlink GitHub').click();
	await expect(button(page, 'Link GitHub')).toBeEnabled();
	await expect(link).toHaveCount(0);
});

test('creates and replaces an API key', async ({ page, context }) => {
	await context.grantPermissions(['clipboard-read', 'clipboard-write']);
	const backend = await mockBackend(page, { ...ann });
	await page.goto('/account');
	await button(page, 'Create API key').click();
	await expect(page.getByLabel('New API key')).toHaveValue(newKey);
	await button(page, 'Copy key').click();
	await expect(page.getByRole('status')).toHaveText('Copied.');
	expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(newKey);

	// The old one stops working, so ask first
	page.once('dialog', (dialog) => dialog.dismiss());
	await button(page, 'Replace API key').click();
	await expect(button(page, 'Replace API key')).toBeEnabled();
	expect(backend.requests).toHaveLength(1);
	page.once('dialog', (dialog) => dialog.accept());
	await button(page, 'Replace API key').click();
	await expect.poll(() => backend.requests.length).toBe(2);

	await page.reload();
	await expect(button(page, 'Replace API key')).toBeVisible();
	await expect(page.getByLabel('New API key')).toHaveCount(0);
});

test('says what to do if the key cannot be copied', async ({ page }) => {
	await page.addInitScript(() => {
		navigator.clipboard.writeText = () => Promise.reject(new Error('Not allowed'));
	});
	await mockBackend(page, { ...ann });
	await page.goto('/account');
	await button(page, 'Create API key').click();
	await button(page, 'Copy key').click();
	await expect(page.getByRole('status')).toContainText('copy it yourself');
});

test('explains cancelled sign-ins and ignores ones from elsewhere', async ({ page }) => {
	const backend = await mockBackend(page);
	await mockGitHub(page, 'error=access_denied');
	await page.goto('/account');
	await button(page, 'Continue with GitHub').click();
	await expect(page.getByRole('alert')).toContainText('cancelled');

	await page.goto('/account?code=abc&state=x');
	await expect(page.getByRole('alert')).toContainText('not started here');
	await expect(button(page, 'Continue with GitHub')).toBeEnabled();
	expect(backend.requests).toEqual([]);
});

test('says when the server cannot be reached', async ({ page }) => {
	await page.route('http://localhost:3000/**', (route) => route.abort());
	await page.goto('/account');
	await expect(page.getByRole('alert')).toHaveText('The server could not be reached.');
});
