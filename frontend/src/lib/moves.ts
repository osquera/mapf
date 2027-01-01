import type { Coordinate, Path } from './types';

const MOVES: Record<string, Coordinate> = {
	U: { x: 0, y: -1 },
	D: { x: 0, y: 1 },
	L: { x: -1, y: 0 },
	R: { x: 1, y: 0 },
	W: { x: 0, y: 0 }
};

/** Path from a start cell and a letter per timestep: up, down, left, right or wait */
export function decodeMoves({ x, y }: Coordinate, moves: string): Path {
	const steps = [{ x, y }];
	for (const move of moves) {
		const last = steps[steps.length - 1];
		steps.push({ x: last.x + MOVES[move].x, y: last.y + MOVES[move].y });
	}
	return { steps };
}
