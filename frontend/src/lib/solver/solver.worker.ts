// Runs the built-in solver (solvers/mapf-lacam) without blocking the page

export interface SolveRequest {
	tiles: Uint8Array;
	width: number;
	/** Positions in `tiles` */
	starts: Uint32Array;
	goals: Uint32Array;
}

export type SolveResponse = { paths: Uint32Array } | { error: string };

self.onmessage = async ({ data }: MessageEvent<SolveRequest>) => {
	let response: SolveResponse;
	try {
		// Built by `task build:wasm`
		const url = '/wasm/mapf_lacam.js';
		const solver = await import(/* @vite-ignore */ url);
		await solver.default();
		response = { paths: solver.solve(data.tiles, data.width, data.starts, data.goals) };
	} catch (e) {
		response = { error: e instanceof Error ? e.message : String(e) };
	}
	self.postMessage(response);
};
