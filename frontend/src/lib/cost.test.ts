import { describe, expect, it } from 'vitest';
import { makespan, sumOfCosts } from './cost';
import type { Path } from './types';

const path = (...cells: [number, number][]): Path => ({
	steps: cells.map(([x, y]) => ({ x, y }))
});

// Same cases as `scores_paths` in backend/src/validation.rs
describe('solution cost', () => {
	it.each<[string, Path[], number, number]>([
		['no agents', [], 0, 0],
		['already at goal', [path([0, 0])], 0, 0],
		['staying at goal is free', [path([0, 0], [1, 0], [1, 0], [1, 0])], 1, 1],
		['waiting on the way counts', [path([0, 0], [0, 0], [1, 0])], 2, 2],
		['leaving the goal and returning counts', [path([0, 0], [1, 0], [0, 0])], 2, 2],
		['sums agents', [path([0, 0], [1, 0]), path([0, 2], [1, 2], [2, 2])], 3, 2]
	])('%s', (_name, paths, cost, span) => {
		expect(sumOfCosts(paths)).toBe(cost);
		expect(makespan(paths)).toBe(span);
	});
});
