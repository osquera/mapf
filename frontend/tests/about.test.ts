import { test, expect } from '@playwright/test';

test('the footer links to the about page, which fits on a phone', async ({ page }) => {
	await page.setViewportSize({ width: 390, height: 800 });
	await page.goto('/');
	await page.getByRole('link', { name: 'Privacy' }).click();
	await expect(page.getByRole('heading', { name: 'Your data' })).toBeInViewport();
	await expect(page.getByText('@misc{mapfdev,')).toBeVisible();
	expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
});
