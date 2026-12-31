import { test, expect, type Page } from '@playwright/test';

/** Upload the example solver and run it on a backend that answers with `result` */
async function runUploadedSolver(page: Page, result: object) {
	await page.route('http://localhost:3000/**', (route) => {
		const path = new URL(route.request().url()).pathname;
		if (path === '/api/verify') return route.fulfill({ status: 202, json: { job_id: 'j' } });
		if (path === '/api/jobs/j')
			return route.fulfill({ json: { status: 'done', jobs_ahead: 0, result } });
		return route.fulfill({ json: {} });
	});
	await page.goto('/arena');
	const runButton = page.getByRole('button', { name: /Run/ });
	await expect(runButton).toBeEnabled({ timeout: 15000 }); // built-in solver loaded

	await expect(async () => {
		await page.locator('input[accept=".wasm"]').setInputFiles('static/test-solver.wasm');
		await expect(page.locator('.solver-status')).toContainText('test-solver', { timeout: 1000 });
	}).toPass({ timeout: 15000 }); // needs the backend's health check first
	await runButton.click();
}

const stats = { instruction_count: 1234, execution_time_ms: 5, cost: 7, makespan: 4 };

test('runs an uploaded solver on the backend', async ({ page }) => {
	const solution = { paths: [{ steps: [{ x: 0, y: 0 }] }], cost: 7 };
	await runUploadedSolver(page, {
		valid: true,
		solution,
		validation_errors: [],
		stats,
		error: null
	});
	await expect(page.getByText('Server verified')).toBeVisible();
	await expect(page.getByText('Cost: 7')).toBeVisible();
});

test('shows why an uploaded solver failed', async ({ page }) => {
	const details = 'Agent 0 path ends at (0,0)';
	const validation_errors = [{ type: 'wrong_goal', details }];
	await runUploadedSolver(page, {
		valid: false,
		solution: null,
		validation_errors,
		stats,
		error: null
	});
	await expect(page.getByText('Invalid solution')).toBeVisible();
	await page.getByText('Validation errors (1)').click();
	await expect(page.getByText(details)).toBeVisible();
});
