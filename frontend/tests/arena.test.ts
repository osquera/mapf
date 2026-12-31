import { test, expect } from '@playwright/test';

test.describe('Arena Page', () => {
	test('loads with sample map visible', async ({ page }) => {
		await page.goto('/arena');

		await expect(page.locator('h1')).toContainText('Arena');
		await expect(page.locator('canvas')).toBeVisible();
		await expect(page.getByText(/Size:/)).toBeVisible();
		await expect(page.getByText('Agents: 2')).toBeVisible();
	});

	test('can run the built-in solver and see results', async ({ page }) => {
		await page.goto('/arena');

		const runButton = page.getByRole('button', { name: /Run/ });
		await expect(runButton).toBeEnabled({ timeout: 15000 }); // solver loaded
		await runButton.click();

		await expect(page.getByText('Browser Smoke Test')).toBeVisible({ timeout: 15000 });
		await expect(page.getByText(/Solution found/)).toBeVisible();
		await expect(page.getByText(/Time:/)).toBeVisible();
		await expect(page.getByText(/Paths: 2/)).toBeVisible();
	});

	test('file upload for map works', async ({ page }) => {
		await page.goto('/arena');
		await page.getByRole('button', { name: 'Upload File' }).click();

		// The map file input should exist
		const mapInput = page.locator('input[type="file"][accept=".map"]');
		await expect(mapInput).toBeVisible();
	});

	test('file upload for scenario works', async ({ page }) => {
		await page.goto('/arena');
		await page.getByRole('button', { name: 'Upload File' }).click();

		// The scenario file input should exist
		const scenInput = page.locator('input[type="file"][accept=".scen"]');
		await expect(scenInput).toBeVisible();
	});

	test('Load Sample Map button resets state', async ({ page }) => {
		await page.goto('/arena');

		// Click Load Sample Map
		await page.locator('button', { hasText: 'Load Sample Map' }).click();

		// Should show the sample map info
		await expect(page.getByText(/Size: 16/)).toBeVisible();
		await expect(page.getByText('Agents: 2')).toBeVisible();
	});
});
