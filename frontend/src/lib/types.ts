// Core MAPF types matching the Rust/WIT definitions

/** A 2D coordinate on the grid */
export interface Coordinate {
	x: number;
	y: number;
}

/** A path from start to goal */
export interface Path {
	steps: Coordinate[];
}

/** Result of solving a MAPF instance */
export interface Solution {
	paths: Path[];
	/** Sum of costs, see cost.ts */
	cost: number;
}

/** A parsed MovingAI map */
export interface GridMap {
	width: number;
	height: number;
	/** Row-major tiles: 1 = passable, 0 = blocked */
	tiles: Uint8Array;
}

/** A scenario entry (agent task) */
export interface ScenarioEntry {
	bucket: number;
	mapName: string;
	mapWidth: number;
	mapHeight: number;
	startX: number;
	startY: number;
	goalX: number;
	goalY: number;
	optimalLength: number;
}

/** A parsed MovingAI scenario */
export interface Scenario {
	version: number;
	entries: ScenarioEntry[];
}

export interface Agent {
	start: Coordinate;
	goal: Coordinate;
}

/** What a solver has to solve */
export interface Problem {
	map: GridMap;
	agents: Agent[];
}
