import { test, expect } from '@playwright/test';

test.describe('Home page', () => {
	test('has title', async ({ page }) => {
		await page.goto('/');
		await expect(page).toHaveTitle(/mapf\.dev/);
	});

	test('shows agents that can be paused', async ({ page }) => {
		await page.goto('/');
		await expect(page.getByRole('img', { name: '26 agents' })).toBeVisible();
		await page.getByRole('button', { name: 'Pause' }).click();
		await expect(page.getByRole('button', { name: 'Play' })).toBeVisible();
	});

	test('does not move for visitors who prefer that', async ({ page }) => {
		await page.emulateMedia({ reducedMotion: 'reduce' });
		await page.goto('/');
		await expect(page.getByRole('button', { name: 'Play' })).toBeVisible();
	});

	test('shows the best solvers only if the backend answers', async ({ page }) => {
		const heading = page.getByRole('heading', { name: 'Best solvers' });
		await page.route('http://localhost:3000/**', (route) => route.abort());
		await page.goto('/');
		await expect(page.getByRole('link', { name: 'Submit a solver' })).toBeVisible();
		await expect(heading).toHaveCount(0);

		const entry = { username: 'ann', score: 71.23 };
		const entries = [1, 2, 3, 4, 5, 6].map((i) => ({ ...entry, solver_name: `solver-${i}` }));
		await page.route('http://localhost:3000/**', (route) => {
			const versions = { versions: [1], ranked: 1, open: 1 };
			const isRanking = route.request().url().includes('/api/leaderboard');
			return route.fulfill({
				json: isRanking ? { version: 1, levels: 3, entries, earlier: [] } : versions
			});
		});
		await page.reload();
		await expect(heading).toBeVisible();
		await expect(page.getByRole('listitem').filter({ hasText: 'solver-' })).toHaveCount(5);
	});

	test('has navigation links', async ({ page }) => {
		await page.goto('/');
		await expect(page.locator('nav a[href="/"]')).toBeVisible();
		await expect(page.locator('nav a[href="/playground"]')).toBeVisible();
		await expect(page.locator('nav a[href="/leaderboard"]')).toBeVisible();
		await expect(page.locator('nav a[href="/upload"]')).toBeVisible();
	});
});

test.describe('Upload page', () => {
	test('shows the steps', async ({ page }) => {
		await page.goto('/upload');
		await expect(page.getByRole('heading', { level: 1 })).toHaveText('Submit a solver');
		await expect(page.getByRole('heading', { level: 2 })).toHaveCount(3);
		await expect(page.getByLabel('Solver (.wasm)')).toBeVisible();
	});

	test('links to the rules', async ({ page }) => {
		await page.goto('/upload');
		await page.getByRole('link', { name: 'the rules' }).click();
		await expect(page.getByRole('heading', { name: 'Paths' })).toBeInViewport();
	});
});

test.describe('Leaderboard page', () => {
	test('shows rankings table', async ({ page }) => {
		await page.goto('/leaderboard');
		await expect(page.locator('table')).toBeVisible();
		await expect(page.locator('th:has-text("Score")').first()).toBeVisible();
	});
});

test('the icons are images', async ({ page, request }) => {
	await page.goto('/');
	for (const rel of ['icon', 'apple-touch-icon']) {
		const href = await page.locator(`link[rel="${rel}"]`).getAttribute('href');
		const response = await request.get(new URL(href!, page.url()).href);
		expect(response.headers()['content-type']).toMatch(/^image\//);
	}
});

test('switches between light and dark mode', async ({ page }) => {
	await page.emulateMedia({ colorScheme: 'light' });
	await page.goto('/');
	const root = page.locator('html');
	const button = page.getByRole('button', { name: 'Switch between light and dark mode' });
	await expect(root).toHaveAttribute('data-theme', 'light');
	await expect(page.locator('body')).toHaveCSS('background-color', 'rgb(251, 250, 247)');

	await button.click();
	await expect(page.locator('body')).toHaveCSS('background-color', 'rgb(20, 20, 18)');
	await page.reload();
	await expect(root).toHaveAttribute('data-theme', 'dark');

	// Follows the system again once they agree
	await button.click();
	await expect(root).toHaveAttribute('data-theme', 'light');
	await page.emulateMedia({ colorScheme: 'dark' });
	await expect(root).toHaveAttribute('data-theme', 'dark');
});
