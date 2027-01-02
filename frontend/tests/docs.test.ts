import { test, expect } from '@playwright/test';

test('docs have a table of contents and fit on a phone', async ({ page }) => {
	await page.setViewportSize({ width: 390, height: 800 });
	await page.goto('/docs');
	const links = page.getByRole('navigation', { name: 'On this page' }).getByRole('link');
	expect(await links.count()).toBeGreaterThan(5);
	for (const link of await links.all()) {
		const title = await link.innerText();
		await link.click();
		await expect(page.getByRole('heading', { name: title, exact: true })).toBeInViewport();
	}
	// Long lines of code scroll by themselves
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
});

test('the leaderboard links to how scores are calculated', async ({ page }) => {
	await page.goto('/leaderboard');
	await page.getByRole('link', { name: 'How the score is calculated' }).click();
	await expect(page.getByRole('heading', { name: 'Score', exact: true })).toBeInViewport();
	await expect(page.getByRole('cell', { name: '100 million' })).toBeVisible();
});
