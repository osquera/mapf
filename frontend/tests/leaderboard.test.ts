import { test, expect, type Page } from '@playwright/test';

const ladder = (map: string, agent_counts: number[]) => ({
	map_name: `${map}.map`,
	scenario_id: `scen-even/${map}-even-1.scen`,
	agent_counts
});
const maze = ladder('maze-32-32-2', [2, 10]);
const suites = [
	{ name: 'all', ladders: [ladder('empty-8-8', [2]), maze] },
	{ name: 'maze', ladders: [maze] }
];

const methods = [
	{
		id: 'cbs',
		name: 'Conflict-based search',
		paper: { title: 'CBS paper', authors: 'Sharon', year: 2012, url: 'https://doi.org/cbs' }
	}
];

/** Serve fake backend responses, keyed by path */
async function mockBackend(page: Page, responses: Record<string, (url: URL) => unknown>) {
	await page.route('http://localhost:3000/**', (route) => {
		const url = new URL(route.request().url());
		const respond = responses[url.pathname];
		return respond ? route.fulfill({ json: respond(url) }) : route.abort();
	});
}

const versions = (ranked: number, open: number) => ({
	versions: Array.from({ length: open }, (_, i) => i + 1),
	ranked,
	open
});

const paper = {
	title: 'A New Solver',
	authors: 'Li et al.',
	year: 2026,
	url: 'https://doi.org/10.48550/arXiv.2601.00001'
};

const entry = (username: string, solver_name: string) => ({
	username,
	solver_name,
	github: username === 'ann' ? 'octocat' : null,
	orcid: username === 'ann' ? '0000-0001' : null,
	method: username === 'ann' ? 'cbs' : null,
	paper: username === 'bob' ? paper : null,
	score: 71.23,
	optimal: 1,
	solved: 2,
	cost_score: 66.66,
	speed_score: 50
});

test('leaderboard ranks suites and single levels', async ({ page }) => {
	await mockBackend(page, {
		'/api/versions': () => versions(1, 1),
		'/api/suites': () => suites,
		'/api/methods': () => methods,
		'/api/leaderboard': ({ searchParams: q }) => ({
			version: 1,
			levels: 3,
			entries: [entry('ann', `${q.get('suite')}-${q.get('sort')}`)],
			earlier: []
		}),
		'/api/leaderboard/level': ({ searchParams: q }) => ({
			version: 1,
			entries: [
				{
					...entry('bob', `level-${q.get('num_agents')}`),
					optimal: q.get('num_agents') === '2' ? true : null,
					cost: 12,
					makespan: 9,
					instruction_count: 5
				}
			]
		})
	});
	await page.goto('/leaderboard');
	const cells = page.locator('tbody td');
	await expect(cells).toHaveText([
		'1',
		/^all-score\s+submitted by\s+ann\s+GitHub: octocat\s+0000-0001\s*$/,
		'Conflict-based search',
		'71.2',
		'2/3',
		'1',
		'66.7',
		'50.0'
	]);
	const paper = page.getByRole('link', { name: 'Conflict-based search' });
	await expect(paper).toHaveAttribute('href', 'https://doi.org/cbs');
	// Linked accounts only show after clicking the name
	const orcid = page.getByRole('link', { name: '0000-0001' });
	await expect(orcid).toBeHidden();
	await page.getByText('submitted by ann').click();
	await expect(page.getByRole('link', { name: 'GitHub: octocat' })).toBeVisible();
	await expect(orcid).toHaveAttribute('href', 'https://orcid.org/0000-0001');
	await expect(orcid.locator('img')).toBeVisible();
	const mapPapers = page.getByTestId('map-papers').getByRole('link');
	await expect(mapPapers).toHaveCount(2);
	// Nothing about versions while there is only one
	await expect(page.getByLabel('Version')).toHaveCount(0);
	await expect(page.getByTestId('earlier')).toHaveCount(0);

	await page.getByLabel('Rank by').selectOption('speed');
	await expect(cells).toContainText(['all-speed']);
	await expect(orcid).toBeHidden();
	await page.getByLabel('Maps').selectOption('maze');
	await expect(cells).toContainText(['maze-speed']);
	await expect(mapPapers).toHaveText([
		'Multi-Agent Pathfinding: Definitions, Variants, and Benchmarks'
	]);

	await page.getByLabel('Level').selectOption({ label: 'maze-32-32-2-even-1' });
	await expect(cells).toHaveText([
		'1',
		/^level-2\s+submitted by bob\s*$/,
		'Li et al., 2026',
		'71.2',
		'12 ✓',
		'9',
		'5'
	]);
	await page.getByLabel('Agents').selectOption('10');
	await expect(cells).toHaveText([
		'1',
		/^level-10\s+submitted by bob\s*$/,
		'Li et al., 2026',
		'71.2',
		'12',
		'9',
		'5'
	]);
});

test('leaderboard shows other versions and solvers from earlier ones', async ({ page }) => {
	await mockBackend(page, {
		'/api/versions': () => versions(2, 3),
		'/api/suites': (url) => (url.searchParams.get('version') === '1' ? [suites[0]] : suites),
		'/api/leaderboard': ({ searchParams: q }) => {
			const version = Number(q.get('version'));
			return {
				version,
				levels: 3,
				entries: [entry('ann', `v${version}-${q.get('suite')}`)],
				earlier: version > 1 ? [{ ...entry('bob', 'old'), version: 1, rank: 34, levels: 2 }] : []
			};
		}
	});
	await page.goto('/leaderboard');
	const ranking = page.getByTestId('ranking');
	const earlier = page.getByTestId('earlier');
	await expect(ranking).toContainText('v2-all');
	await expect(earlier.locator('tbody td')).toHaveText([
		/^old\s+submitted by bob\s*$/,
		'Li et al., 2026',
		'34 in version 1',
		'71.2',
		'2/2'
	]);
	await expect(page.getByText('Version 3 of the levels is being run')).toBeVisible();

	await page.getByLabel('Maps').selectOption('maze');
	await expect(ranking).toContainText('v2-maze');
	const picker = page.getByLabel('Version');
	await expect(picker.locator('option')).toHaveText([
		'Version 3 (being run)',
		'Version 2 (current)',
		'Version 1'
	]);
	// Version 1 has no maze group
	await picker.selectOption('1');
	await expect(ranking).toContainText('v1-all');
	await expect(earlier).toHaveCount(0);
});

const ann = { username: 'ann', email: null, has_api_key: false, linked: [] };

test('upload page submits to a suite and shows progress', async ({ page }) => {
	let polls = 0;
	await mockBackend(page, {
		'/api/suites': () => suites,
		'/api/methods': () => methods,
		'/api/account': () => ann,
		'/api/submit': () => ({ submission_id: 'abc', levels: 2 }),
		'/api/submissions/abc': () => {
			const completed = ++polls > 1;
			return {
				solver_name: 'mine',
				suite: 'maze',
				completed,
				under_review: false,
				levels: 2,
				levels_done: completed ? 2 : 0,
				levels_solved: completed ? 1 : 0,
				results: completed
					? [{ ...maze, num_agents: 10, valid: false, error_message: 'Solver timeout' }]
					: []
			};
		}
	});
	await page.goto('/upload');
	await page.getByLabel('Levels').selectOption('maze');
	await page.getByLabel('Method').selectOption('cbs');
	await expect(page.getByRole('link', { name: 'CBS paper' })).toBeVisible();
	await page.locator('input[type="file"]').setInputFiles('static/test-solver.wasm');
	await expect(page.getByLabel('Solver name')).toHaveValue('test-solver');

	const request = page.waitForRequest('**/api/submit');
	await page.getByRole('button', { name: 'Submit solver' }).click();
	const sent = await request;
	expect(sent.postData()).toContain('"method":"cbs"');

	const progress = page.getByTestId('progress');
	await expect(progress).toContainText('0 of 2 levels run');
	await expect(progress).toContainText('2 of 2 levels run, 1 solved');
	await progress.locator('summary').click();
	await expect(progress).toContainText('10 agents: Solver timeout');
});

test('upload page says when a solver is held for review', async ({ page }) => {
	await mockBackend(page, {
		'/api/suites': () => suites,
		'/api/methods': () => methods,
		'/api/account': () => ann,
		'/api/submit': () => ({ submission_id: 'abc', levels: 2 }),
		'/api/submissions/abc': () => ({
			solver_name: 'mine',
			suite: 'all',
			completed: true,
			under_review: true,
			levels: 2,
			levels_done: 2,
			levels_solved: 2,
			results: []
		})
	});
	await page.goto('/upload');
	await expect(page.getByLabel('Levels')).toBeEnabled(); // loaded
	await page.locator('input[type="file"]').setInputFiles('static/test-solver.wasm');
	await page.getByRole('button', { name: 'Submit solver' }).click();
	await expect(page.getByTestId('progress')).toContainText('Held for review');
	await expect(page.getByTestId('progress')).not.toContainText('Done');
});

test('pages explain when the backend is unavailable', async ({ page }) => {
	await mockBackend(page, {});
	await page.goto('/leaderboard');
	await expect(page.getByRole('alert')).toContainText('Failed to load the leaderboard');
	await page.goto('/upload');
	await expect(page.getByRole('alert')).toContainText('could not be reached');
});

test('upload page links a paper of your own', async ({ page }) => {
	await mockBackend(page, {
		'/api/suites': () => suites,
		'/api/methods': () => methods,
		'/api/account': () => ann,
		'/api/papers': () => paper,
		'/api/submit': () => ({ submission_id: 'abc', levels: 2 })
	});
	await page.goto('/upload');
	await page.getByLabel('Method or paper').selectOption('own-paper');
	const link = page.getByLabel('DOI or arXiv link');
	const lookup = page.waitForRequest('**/api/papers?*');
	await link.fill(' https://arxiv.org/abs/2601.00001 ');
	await link.blur();
	expect(new URL((await lookup).url()).searchParams.get('reference')).toBe(
		'https://arxiv.org/abs/2601.00001'
	);
	await expect(page.getByRole('link', { name: 'A New Solver' })).toHaveAttribute('href', paper.url);

	await page.locator('input[type="file"]').setInputFiles('static/test-solver.wasm');
	const request = page.waitForRequest('**/api/submit');
	await page.getByRole('button', { name: 'Submit solver' }).click();
	const sent = (await request).postData();
	expect(sent).toContain('"paper":"https://arxiv.org/abs/2601.00001"');
	expect(sent).not.toContain('"method"');
});
