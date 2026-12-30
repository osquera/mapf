// Solution cost metrics. Must match `sum_of_costs` and `makespan` in
// backend/src/validation.rs.

import type { Path } from './types';

/**
 * Timestep at which an agent reaches its final cell for good. Waiting along the
 * way counts; staying at the goal afterwards doesn't.
 */
export function arrivalTime(path: Path): number {
	const last = path.steps.length - 1;
	if (last < 0) return 0;

	const goal = path.steps[last];
	let t = last;
	while (t > 0 && path.steps[t - 1].x === goal.x && path.steps[t - 1].y === goal.y) t--;
	return t;
}

/** Sum of all agents' arrival times. */
export function sumOfCosts(paths: Path[]): number {
	return paths.reduce((sum, path) => sum + arrivalTime(path), 0);
}

/** Arrival time of the last agent. */
export function makespan(paths: Path[]): number {
	return paths.reduce((max, path) => Math.max(max, arrivalTime(path)), 0);
}
