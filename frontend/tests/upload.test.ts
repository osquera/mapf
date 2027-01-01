import { test, expect } from '@playwright/test';

test('asks visitors to sign in before submitting', async ({ page }) => {
	await page.route('http://localhost:3000/**', (route) =>
		route.request().url().endsWith('/api/account')
			? route.fulfill({ status: 401, json: { error: 'You are not signed in' } })
			: route.fulfill({ json: [] })
	);
	await page.goto('/upload');
	await page.locator('input[type="file"]').setInputFiles('static/test-solver.wasm');
	await expect(page.getByRole('button', { name: 'Submit solver' })).toBeDisabled();
	await page.getByRole('link', { name: 'Sign in' }).click();
	await expect(page).toHaveURL('/account');
});
