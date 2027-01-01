import { expect, it } from 'vitest';
import { blocked, emptyProblem, paint } from './editor';
import { compareCost, simpleBound, type Ladder } from './levels';
import { parsePaths } from './solver/runner';
import levels from '../../static/maps/levels.json';

it('has every level with its best possible cost', () => {
	const ladders: Ladder[] = levels;
	expect(ladders).toHaveLength(74);
	expect(ladders.flatMap((l) => l.levels)).toHaveLength(302);
	const room = ladders.find((l) => l.scenario === 'scen-even/room-32-32-4-even-1.scen');
	expect(room?.map).toBe('room-32-32-4.map');
	expect(room?.levels.map((l) => l.agents)).toEqual([10, 30, 90]);
});

it('compares costs with the lowest possible', () => {
	const optimal = { lowestCost: 100, reachable: true };
	expect(compareCost(100, optimal)).toBe('the lowest possible');
	expect(compareCost(103, optimal)).toBe('3.0% above the lowest possible');
	expect(compareCost(150, { lowestCost: 100, reachable: false })).toBe(
		'at most 50% above the lowest possible'
	);
});

it('draws walls and agents', () => {
	const agents = [{ start: { x: 0, y: 0 }, goal: { x: 2, y: 0 } }];
	let problem = { ...emptyProblem(3), agents };
	expect(simpleBound(problem).lowestCost).toBe(2);
	problem = paint(problem, 'wall', { x: 1, y: 0 });
	expect(simpleBound(problem).lowestCost).toBe(4);

	expect(blocked(problem, 'start', { x: 1, y: 0 })).toContain('wall');
	expect(blocked(problem, 'start', { x: 0, y: 0 })).toContain('Another agent');
	expect(blocked(problem, 'goal', { x: 0, y: 0 })).toBeNull();

	expect(paint(problem, 'wall', { x: 2, y: 0 }).agents).toEqual([]);
	expect(paint(problem, 'erase', { x: 1, y: 0 }).map.tiles[1]).toBe(1);
});

it('reads the paths of the built-in solver', () => {
	expect(parsePaths(new Uint32Array([2, 0, 3, 1, 5]), 3)).toEqual([
		{
			steps: [
				{ x: 0, y: 0 },
				{ x: 0, y: 1 }
			]
		},
		{ steps: [{ x: 2, y: 1 }] }
	]);
});
