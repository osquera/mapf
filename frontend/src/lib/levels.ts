import { parseMap, parseScenario } from './parser';
import type { Agent, Coordinate, GridMap, Problem, Scenario } from './types';

/** The lowest cost of a solution */
export interface Bound {
	lowestCost: number;
	/** Whether there is a solution with that cost, or only none below it */
	reachable: boolean;
}

/** A scenario of the benchmark and its levels, from `scripts/prepare-maps.js` */
export interface Ladder {
	map: string;
	scenario: string;
	levels: ({ agents: number } & Bound)[];
}

async function get(path: string): Promise<Response> {
	const response = await fetch(`/maps/${path}`);
	if (!response.ok) throw new Error(`Failed to load ${path}`);
	return response;
}

export async function loadLadders(): Promise<Ladder[]> {
	return (await get('levels.json')).json();
}

export async function loadLevel({ map, scenario }: Ladder, numAgents: number): Promise<Problem> {
	const files = [map, scenario].map(async (file) => (await get(file)).text());
	const [mapFile, scenarioFile] = await Promise.all(files);
	return { map: parseMap(mapFile), agents: firstAgents(parseScenario(scenarioFile), numAgents) };
}

export function firstAgents({ entries }: Scenario, count: number): Agent[] {
	return entries.slice(0, count).map((e) => ({
		start: { x: e.startX, y: e.startY },
		goal: { x: e.goalX, y: e.goalY }
	}));
}

/** Sum of the agents' shortest paths without the others, which is a bound for any problem */
export function simpleBound({ map, agents }: Problem): Bound {
	const costs = agents.map(({ start, goal }) => distance(map, start, goal));
	return { lowestCost: costs.reduce((sum, cost) => sum + cost, 0), reachable: false };
}

function distance({ width, tiles }: GridMap, start: Coordinate, goal: Coordinate): number {
	const target = goal.y * width + goal.x;
	let cells = [start.y * width + start.x];
	const seen = new Uint8Array(tiles.length);
	seen[cells[0]] = 1;
	for (let steps = 0; cells.length > 0; steps++) {
		const next: number[] = [];
		for (const cell of cells) {
			if (cell === target) return steps;
			const x = cell % width;
			const around = [cell - width, cell + width];
			if (x > 0) around.push(cell - 1);
			if (x + 1 < width) around.push(cell + 1);
			for (const n of around) {
				if (tiles[n] !== 1 || seen[n]) continue;
				seen[n] = 1;
				next.push(n);
			}
		}
		cells = next;
	}
	return Infinity;
}

/** How a cost compares with the lowest one, in words */
export function compareCost(cost: number, { lowestCost, reachable }: Bound): string {
	if (cost <= lowestCost) return 'the lowest possible';
	// Agents that start at their goals cost nothing
	const percent = (100 * (cost - lowestCost)) / Math.max(1, lowestCost);
	const text = `${percent < 10 ? percent.toFixed(1) : Math.round(percent)}%`;
	return `${reachable ? '' : 'at most '}${text} above the lowest possible`;
}
