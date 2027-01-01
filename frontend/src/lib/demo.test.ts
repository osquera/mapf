import { expect, it } from 'vitest';
import { sumOfCosts } from './cost';
import { demo, DEMO_COST } from './demo';
import { validateSolution } from './validation';

it('shows a valid plan with the cost it claims', () => {
	const cost = sumOfCosts(demo.paths);
	const [starts, goals] = [demo.agents.map((a) => a.start), demo.agents.map((a) => a.goal)];
	expect(validateSolution({ paths: demo.paths, cost }, demo, starts, goals).errors).toEqual([]);
	expect(cost).toBe(DEMO_COST);
	expect(demo.agents).toHaveLength(26);
});
