import { test, expect, type Page } from '@playwright/test';

const SCENARIO = 'scen-even/empty-8-8-even-1.scen';
const stats = { instruction_count: 1234, execution_time_ms: 5, cost: 7, makespan: 4 };

const result = (page: Page) => page.getByTestId('result');

/** Run the example solver on a server that answers with `answer`, and return what it was sent */
async function runOwnSolver(page: Page, answer: object) {
	let request = '';
	await page.route('http://localhost:3000/**', (route) => {
		const path = new URL(route.request().url()).pathname;
		if (path === '/api/verify') {
			request = route.request().postDataBuffer()?.toString('latin1') ?? '';
			return route.fulfill({ status: 202, json: { job_id: 'j' } });
		}
		if (path === '/api/jobs/j')
			return route.fulfill({ json: { status: 'done', jobs_ahead: 0, result: answer } });
		return route.fulfill({ json: {} });
	});
	await page.goto(`/playground?scenario=${SCENARIO}&agents=10`);
	await expect(result(page)).toBeVisible();
	await page.getByLabel('Your own', { exact: true }).check();
	await page.getByLabel('Solver (.wasm)').setInputFiles('static/test-solver.wasm');
	await page.getByRole('button', { name: 'Run' }).click();
	await expect(result(page)).toContainText('1,234');
	return request;
}

test('opens with a solved level', async ({ page }) => {
	await page.goto('/playground');
	await expect(page.getByRole('img', { name: 'random-32-32-20-even-1' })).toBeVisible();
	await expect(result(page)).toContainText('above the lowest possible');
	await expect(page.getByRole('button', { name: 'Pause' })).toBeVisible();
});

test('the former address still works', async ({ page }) => {
	await page.goto('/arena');
	await expect(page).toHaveURL(/\/playground$/);
});

test('solves the levels that are chosen', async ({ page }) => {
	await page.goto('/playground');
	await expect(result(page)).toBeVisible();
	// The same size as the first map, but other walls
	for (const [map, agents] of [
		['room-32-32-4-even-2', '90'],
		['maze-32-32-2-even-1', '90']
	]) {
		await page.getByLabel('Map and scenario').selectOption(map);
		await page.getByRole('combobox', { name: 'Agents' }).selectOption(agents);
		await expect(page.getByRole('img', { name: `${map} with ${agents} agents` })).toBeVisible();
		await expect(result(page)).toHaveCount(0);
		await page.getByRole('button', { name: 'Run' }).click();
		await expect(result(page)).toContainText('above the lowest possible');
	}
});

test('highlights an agent', async ({ page }) => {
	await page.emulateMedia({ reducedMotion: 'reduce' });
	await page.goto(`/playground?scenario=${SCENARIO}&agents=10`);
	await expect(result(page)).toBeVisible();
	// The first agent starts in the corner, and doesn't move yet
	await page.locator('canvas').click({ position: { x: 8, y: 8 } });
	await expect(page.getByText('Showing agent 0.')).toBeVisible();
	await page.getByRole('button', { name: 'Show all' }).click();
	await expect(page.getByText('Click an agent')).toBeVisible();
});

test('solves a map drawn by the visitor', async ({ page }) => {
	await page.goto('/playground');
	await expect(result(page)).toBeVisible();
	await page.getByLabel('Draw your own').check();
	await page.getByRole('button', { name: '8 × 8' }).click();
	const canvas = page.locator('canvas');
	await canvas.scrollIntoViewIfNeeded();
	const box = (await canvas.boundingBox())!;
	const at = (x: number, y: number) => ({
		x: ((x + 0.5) * box.width) / 8,
		y: ((y + 0.5) * box.height) / 8
	});

	// Two agents that have to pass each other, in a row that is walled off except for its ends
	await canvas.click({ position: at(0, 0) });
	await expect(page.getByText('Now choose its goal')).toBeVisible();
	await canvas.click({ position: at(7, 0) });
	await canvas.click({ position: at(7, 0) });
	await canvas.click({ position: at(0, 0) });
	await page.getByLabel('Wall').check();
	await page.mouse.move(box.x + at(1, 1).x, box.y + at(1, 1).y);
	await page.mouse.down();
	await page.mouse.move(box.x + at(6, 1).x, box.y + at(6, 1).y, { steps: 20 });
	await page.mouse.up();
	await page.getByRole('button', { name: 'Run' }).click();
	await expect(result(page)).toContainText('above the lowest possible');

	// Close the ends: now they can't pass
	await canvas.click({ position: at(0, 1) });
	await canvas.click({ position: at(7, 1) });
	await expect(result(page)).toHaveCount(0);
	await page.getByRole('button', { name: 'Run' }).click();
	await expect(page.getByRole('alert')).toContainText('There is no solution');
});

test('can be drawn on with the keyboard', async ({ page }) => {
	await page.goto('/playground');
	await expect(result(page)).toBeVisible();
	await page.getByLabel('Draw your own').check();
	await page.getByRole('button', { name: '8 × 8' }).click();
	await page.getByRole('application').focus();
	await page.keyboard.press('Enter');
	await page.keyboard.press('ArrowRight');
	await page.keyboard.press('ArrowRight');
	await page.keyboard.press('Enter');
	await page.getByRole('button', { name: 'Run' }).click();
	await expect(result(page)).toContainText('the lowest possible');
});

test('opens MovingAI files', async ({ page }) => {
	await page.goto('/playground');
	await expect(result(page)).toBeVisible();
	await page.getByLabel('Draw your own').check();
	await page.getByText('Open a file').click();
	const files = page.getByLabel('MovingAI map and scenario');
	await files.setInputFiles('static/maps/scen-even/empty-8-8-even-1.scen');
	await expect(page.getByRole('alert')).toContainText('another map');
	await files.setInputFiles([
		'static/maps/scen-even/empty-8-8-even-1.scen',
		'static/maps/empty-8-8.map'
	]);
	await page.getByLabel('Agents from the scenario').fill('20');
	await page.getByLabel('Agents from the scenario').blur();
	await page.getByRole('button', { name: 'Run' }).click();
	await expect(result(page)).toContainText('the lowest possible');
});

test('runs your own solver on the server', async ({ page }) => {
	const solution = { paths: [{ steps: [{ x: 0, y: 0 }] }] };
	const score = { score: 81.25 };
	const answer = { valid: true, solution, validation_errors: [], stats, score, error: null };
	const request = await runOwnSolver(page, answer);
	expect(request).toContain(JSON.stringify({ scenario_id: SCENARIO, num_agents: 10 }));
	await expect(result(page)).toContainText('81.3 / 100');
});

test('shows where a solution goes wrong', async ({ page }) => {
	const steps = [0, 1, 2, 3].map((x) => ({ x, y: 0 }));
	const details = 'Agents 0 and 1 collide at (2,0) at timestep 2';
	await runOwnSolver(page, {
		valid: false,
		solution: { paths: [{ steps }, { steps: steps.toReversed() }] },
		validation_errors: [{ type: 'vertex_collision', agent_index: 1, timestep: 2, details }],
		stats: { ...stats, cost: null, makespan: null },
		score: null,
		error: null
	});
	await expect(page.getByRole('alert')).toContainText(details);
	await expect(page.getByText('2 / 3')).toBeVisible();
	await expect(page.getByText('Showing agent 1.')).toBeVisible();
});

test('explains that the server is needed', async ({ page }) => {
	await page.route('http://localhost:3000/**', (route) => route.abort());
	await page.goto('/playground');
	await expect(result(page)).toBeVisible();
	await page.getByLabel('Your own', { exact: true }).check();
	await page.getByLabel('Solver (.wasm)').setInputFiles('static/test-solver.wasm');
	await page.getByRole('button', { name: 'Run' }).click();
	await expect(page.getByRole('alert')).toContainText('can’t be reached');
});

test('replays a solution from the leaderboard', async ({ page }) => {
	const ladder = { map_name: 'empty-8-8.map', scenario_id: SCENARIO, agent_counts: [10] };
	const entry = { username: 'ann', solver_name: 'fast', score: 90, cost: 9, makespan: 1 };
	const entries = [
		{ ...entry, submission_id: 'a', instruction_count: 5, has_solution: true },
		{ ...entry, submission_id: 'b', instruction_count: 6, has_solution: false }
	];
	const answers: Record<string, unknown> = {
		'/api/versions': { versions: [1], ranked: 1, open: 1 },
		'/api/suites': [{ name: 'all', ladders: [ladder] }],
		'/api/methods': [],
		'/api/leaderboard': { version: 1, levels: 1, entries: [], earlier: [] },
		'/api/leaderboard/level': { entries },
		'/api/submissions/a/solution': { ...entries[0], moves: ['R', ...Array(9).fill('')] }
	};
	await page.route('http://localhost:3000/**', (route) =>
		route.fulfill({ json: answers[new URL(route.request().url()).pathname] })
	);
	await page.goto('/leaderboard');
	await page.getByLabel('Level').selectOption(SCENARIO);
	await page.getByRole('link', { name: 'Replay' }).click(); // only one
	await expect(result(page)).toContainText('90.0 / 100');
	// Names the solver it is from, and not one that could run instead
	const solver = page.getByRole('region', { name: 'Solver' });
	await expect(solver).toContainText('fast by ann');
	await expect(solver).not.toContainText('LaCAM');

	await solver.getByRole('button', { name: 'Try another solver' }).click();
	await expect(result(page)).toHaveCount(0);
	await expect(solver).toContainText('LaCAM');
	await expect(solver).not.toContainText('fast by ann');
	await solver.getByRole('button', { name: 'Run' }).click();
	await expect(result(page)).toContainText('Cost');
});
