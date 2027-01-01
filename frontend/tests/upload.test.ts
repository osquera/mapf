import { test, expect } from '@playwright/test';

test('sends visitors without an API key to the account page', async ({ page }) => {
	await page.route('http://localhost:3000/**', (route) => route.fulfill({ json: [] }));
	await page.goto('/upload');
	await expect(page.getByLabel('Email')).toHaveCount(0);
	await page.getByRole('link', { name: 'Create an account' }).click();
	await expect(page).toHaveURL('/account');
});
