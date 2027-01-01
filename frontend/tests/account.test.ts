import { test, expect, type Page } from '@playwright/test';

const github = 'https://github.com/login/oauth/authorize';
const newKey = 'abcdefghijklmnopqrstuvwxyz012345';

/** A backend that links whatever it is asked to */
async function mockBackend(page: Page) {
	const linked: { provider: string; handle: string }[] = [];
	const requests: unknown[] = [];
	const provider = { id: 'github', name: 'GitHub', authorize_url: github, pkce: true };
	await page.route('http://localhost:3000/**', (route) => {
		const request = route.request();
		const path = new URL(request.url()).pathname;
		if (path === '/api/auth/providers') return route.fulfill({ json: [provider] });
		if (path === '/api/auth/register') {
			const { username } = request.postDataJSON();
			if (username === 'taken')
				return route.fulfill({ status: 400, json: { error: 'Username already exists' } });
			requests.push(request.postDataJSON());
			return route.fulfill({ json: { user_id: 'id', api_key: newKey, message: '' } });
		}
		if (![`Bearer ${newKey}`, 'Bearer key'].includes(request.headers()['authorization']))
			return route.fulfill({ status: 401, json: { error: 'Invalid API key' } });
		if (request.method() === 'POST') {
			requests.push(request.postDataJSON());
			linked.push({ provider: 'github', handle: 'octocat' });
		}
		if (request.method() === 'DELETE') linked.pop();
		return route.fulfill({ json: { username: 'ann', linked } });
	});
	return requests;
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

async function open(page: Page, key = 'key') {
	await page.goto('/account');
	await expect(page.getByRole('button', { name: 'Open account' })).toBeEnabled(); // loaded
	await page.getByLabel('API key').fill(key);
	await page.getByRole('button', { name: 'Open account' }).click();
}

async function create(page: Page, username: string) {
	await page.goto('/account');
	await expect(page.getByRole('button', { name: 'Create account' })).toBeEnabled(); // loaded
	await page.getByLabel('Username').fill(username);
	await page.getByLabel('Email').fill('ann@example.com');
	await page.keyboard.press('Enter');
}

test('creates an account and shows its key once', async ({ page, context }) => {
	await context.grantPermissions(['clipboard-read', 'clipboard-write']);
	const requests = await mockBackend(page);
	await mockGitHub(page, 'code=abc');
	await create(page, ' ann ');

	const key = page.getByLabel('API key');
	await expect(key).toHaveValue(newKey);
	await expect(key).toBeFocused();
	await expect(page.getByText("it can't be shown again")).toBeVisible();
	expect(requests).toEqual([{ username: 'ann', email: 'ann@example.com', key_name: 'web' }]);

	await page.getByRole('button', { name: 'Copy key' }).click();
	await expect(page.getByRole('status')).toHaveText('Copied.');
	expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(newKey);

	// The account is already open with the new key
	const account = page.getByTestId('account');
	await expect(account.getByRole('heading', { name: 'ann' })).toBeVisible();
	await expect(account.getByRole('link', { name: 'Submit a solver' })).toHaveAttribute(
		'href',
		'/upload'
	);
	const linking = page.waitForRequest('**/api/account/links');
	await account.getByRole('button', { name: 'Link GitHub' }).click();
	expect((await linking).headers()['authorization']).toBe(`Bearer ${newKey}`);
	await expect(account.getByRole('link', { name: 'octocat' })).toBeVisible();
	await expect(page.getByText(newKey)).toHaveCount(0);
	await expect(page.getByLabel('API key')).toHaveCount(0);
});

test('asks before leaving without the new key', async ({ page }) => {
	await mockBackend(page);
	await create(page, 'ann');
	const submit = page.getByRole('link', { name: 'Submit a solver' });

	page.once('dialog', (dialog) => dialog.dismiss());
	await submit.click();
	await expect(page.getByLabel('API key')).toHaveValue(newKey);

	// The browser asks if another site is opened
	const asked = page.waitForEvent('dialog').then(async (dialog) => {
		await dialog.dismiss();
		return dialog.type();
	});
	await page.getByRole('button', { name: 'Link GitHub' }).click();
	expect(await asked).toBe('beforeunload');

	// Copying it by hand is fine too
	await page.getByLabel('API key').focus();
	await page.keyboard.press('ControlOrMeta+c');
	await expect(page.getByRole('status')).toHaveText('Copied.');
	await submit.click();
	await expect(page).toHaveURL('/upload');
});

test('says what to do if the key cannot be copied', async ({ page }) => {
	await page.addInitScript(() => {
		navigator.clipboard.writeText = () => Promise.reject(new Error('Not allowed'));
	});
	await mockBackend(page);
	await create(page, 'ann');
	await page.getByRole('button', { name: 'Copy key' }).click();
	await expect(page.getByRole('status')).toContainText('copy it yourself');
});

test('explains why an account could not be created', async ({ page }) => {
	await mockBackend(page);
	await create(page, 'taken');
	await expect(page.getByRole('alert')).toHaveText('Username already exists');
	await expect(page.getByLabel('Username')).toHaveValue('taken');
	await expect(page.getByTestId('account')).toHaveCount(0);

	await page.getByLabel('Username').fill('ann');
	await page.getByRole('button', { name: 'Create account' }).click();
	await expect(page.getByLabel('API key')).toHaveValue(newKey);
	await expect(page.getByRole('alert')).toHaveCount(0);
});

test('opens an account with its key only', async ({ page }) => {
	await mockBackend(page);
	await open(page, 'wrong');
	await expect(page.getByRole('alert')).toHaveText('Invalid API key');

	await page.getByLabel('API key').fill(' key ');
	await page.getByRole('button', { name: 'Open account' }).click();
	await expect(page.getByRole('heading', { name: 'ann' })).toBeFocused();
	expect(await page.evaluate(() => localStorage.length + sessionStorage.length)).toBe(0);
});

test('says when the server cannot be reached', async ({ page }) => {
	await page.route('http://localhost:3000/**', (route) => route.abort());
	await page.goto('/account');
	await expect(page.getByRole('alert')).toHaveText('The server could not be reached.');
});

test('links and unlinks an account', async ({ page }) => {
	const requests = await mockBackend(page);
	await mockGitHub(page, 'code=abc');
	await open(page);
	await page.getByRole('button', { name: 'Link GitHub' }).click();

	const account = page.getByTestId('account');
	const link = account.getByRole('link', { name: 'octocat' });
	await expect(link).toHaveAttribute('href', 'https://github.com/octocat');
	expect(requests).toEqual([
		{ provider: 'github', code: 'abc', code_verifier: expect.stringMatching(/^[\w-]{43}$/) }
	]);
	expect(new URL(page.url()).search).toBe('');
	expect(await page.evaluate(() => sessionStorage.getItem('sign-in'))).toBeNull();

	await account.getByRole('button', { name: 'Unlink' }).click();
	await expect(account.getByRole('button', { name: 'Link GitHub' })).toBeEnabled();
});

test('explains cancelled sign-ins and ignores ones from elsewhere', async ({ page }) => {
	const requests = await mockBackend(page);
	await mockGitHub(page, 'error=access_denied');
	await open(page);
	await page.getByRole('button', { name: 'Link GitHub' }).click();
	await expect(page.getByRole('alert')).toContainText('cancelled');

	await page.goto('/account?code=abc&state=x');
	await expect(page.getByRole('alert')).toContainText('not started here');
	expect(requests).toEqual([]);
});
