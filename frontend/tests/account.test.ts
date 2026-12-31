import { test, expect, type Page } from '@playwright/test';

const github = 'https://github.com/login/oauth/authorize';

/** A backend that links whatever it is asked to */
async function mockBackend(page: Page) {
	const linked: { provider: string; handle: string }[] = [];
	const requests: unknown[] = [];
	const provider = { id: 'github', name: 'GitHub', authorize_url: github, pkce: true };
	await page.route('http://localhost:3000/**', (route) => {
		const request = route.request();
		const path = new URL(request.url()).pathname;
		if (path === '/api/auth/providers') return route.fulfill({ json: [provider] });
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

async function open(page: Page) {
	await page.goto('/account');
	await expect(page.getByRole('button', { name: 'Open' })).toBeEnabled(); // loaded
	await page.getByLabel('API key').fill('key');
	await page.getByRole('button', { name: 'Open' }).click();
}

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
	await expect(page.locator('.error')).toContainText('cancelled');

	await page.goto('/account?code=abc&state=x');
	await expect(page.locator('.error')).toContainText('not started here');
	expect(requests).toEqual([]);
});
