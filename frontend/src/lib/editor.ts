import type { Coordinate, Problem } from './types';

export type Tool = 'wall' | 'agent' | 'erase';

const same = (a: Coordinate, b: Coordinate) => a.x === b.x && a.y === b.y;

export function emptyProblem(size: number): Problem {
	return {
		map: { width: size, height: size, tiles: new Uint8Array(size * size).fill(1) },
		agents: []
	};
}

/** Draw a wall or remove what is in a cell, including agents that start or end there */
export function paint({ map, agents }: Problem, tool: 'wall' | 'erase', cell: Coordinate): Problem {
	const tiles = map.tiles.slice();
	tiles[cell.y * map.width + cell.x] = tool === 'wall' ? 0 : 1;
	return {
		map: { ...map, tiles },
		agents: agents.filter((a) => !same(a.start, cell) && !same(a.goal, cell))
	};
}

/** Why an agent can't start (or end) in a cell, or null if it can */
export function blocked(
	{ map, agents }: Problem,
	end: 'start' | 'goal',
	cell: Coordinate
): string | null {
	if (map.tiles[cell.y * map.width + cell.x] !== 1) return 'There is a wall.';
	if (agents.some((a) => same(a[end], cell))) return `Another agent has its ${end} there.`;
	return null;
}
