import { validateSolution } from '../validation';
import type { Coordinate, Path, Problem } from '../types';
import type { SolveRequest, SolveResponse } from './solver.worker';

/** Agents times cells. The solver stores 4 bytes for each */
const MAX_SIZE = 90_000_000;
const TIMEOUT_MS = 60_000;

/** Whether the built-in solver has enough memory for a problem */
export function fitsInBrowser({ map, agents }: Problem): boolean {
	return map.width * map.height * agents.length <= MAX_SIZE;
}

/** Run the built-in solver, which fails with an explanation. Aborting stops it */
export async function solveInBrowser(problem: Problem, signal: AbortSignal): Promise<Path[]> {
	const { map, agents } = problem;
	const [starts, goals] = [agents.map((a) => a.start), agents.map((a) => a.goal)];
	const cells = (list: Coordinate[]) => Uint32Array.from(list, ({ x, y }) => y * map.width + x);

	const worker = new Worker(new URL('./solver.worker.ts', import.meta.url), { type: 'module' });
	try {
		const cellPaths = await new Promise<Uint32Array>((resolve, reject) => {
			const stop = (reason: string) => () => reject(new Error(reason));
			signal.addEventListener('abort', stop('Stopped'));
			setTimeout(stop('Gave up after a minute'), TIMEOUT_MS);
			worker.onerror = stop('The built-in solver failed to start');
			worker.onmessage = ({ data }: MessageEvent<SolveResponse>) =>
				'paths' in data ? resolve(data.paths) : reject(new Error(data.error));
			const request: SolveRequest = {
				// Not reactive state, which can't be sent
				tiles: new Uint8Array(map.tiles),
				width: map.width,
				starts: cells(starts),
				goals: cells(goals)
			};
			worker.postMessage(request);
		});
		const paths = parsePaths(cellPaths, map.width);
		const { errors } = validateSolution({ paths, cost: 0 }, map, starts, goals);
		if (errors.length > 0) throw new Error(errors[0].details);
		return paths;
	} finally {
		worker.terminate();
	}
}

/** Paths after each other, each as its length followed by its cells */
export function parsePaths(data: Uint32Array, width: number): Path[] {
	const paths: Path[] = [];
	for (let i = 0; i < data.length; i += data[i] + 1) {
		const cells = Array.from(data.subarray(i + 1, i + 1 + data[i]));
		paths.push({ steps: cells.map((c) => ({ x: c % width, y: Math.floor(c / width) })) });
	}
	return paths;
}
