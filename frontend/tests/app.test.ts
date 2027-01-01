import { test, expect } from '@playwright/test';

test.describe('Home page', () => {
	test('has title', async ({ page }) => {
		await page.goto('/');
		await expect(page).toHaveTitle(/MAPF Arena/);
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
		await expect(page.locator('nav a[href="/arena"]')).toBeVisible();
		await expect(page.locator('nav a[href="/leaderboard"]')).toBeVisible();
		await expect(page.locator('nav a[href="/upload"]')).toBeVisible();
	});

	test('can navigate to arena', async ({ page }) => {
		await page.goto('/');
		await page.click('nav a[href="/arena"]');
		await expect(page.locator('h1')).toContainText('Arena');
	});
});

test.describe('Arena page', () => {
	test('shows map viewer', async ({ page }) => {
		await page.goto('/arena');
		await expect(page.locator('canvas')).toBeVisible();
	});

	test('shows map info', async ({ page }) => {
		await page.goto('/arena');
		await expect(page.locator('text=Map Info')).toBeVisible();
	});
});

test.describe('Upload page', () => {
	test('shows upload form', async ({ page }) => {
		await page.goto('/upload');
		await expect(page.locator('h1')).toContainText('Upload Solver');
		await expect(page.locator('input[type="file"]')).toBeVisible();
	});

	test('shows requirements', async ({ page }) => {
		await page.goto('/upload');
		await expect(page.locator('text=Solver Requirements')).toBeVisible();
	});
});

test.describe('Leaderboard page', () => {
	test('shows rankings table', async ({ page }) => {
		await page.goto('/leaderboard');
		await expect(page.locator('table')).toBeVisible();
		await expect(page.locator('th:has-text("Score")').first()).toBeVisible();
	});
});
