// API client for backend server verification
import type { Coordinate, Solution } from '../types';
import type { ValidationError } from '../validation';

export interface VerifyRequest {
	wasmBytes: Uint8Array;
	map: {
		width: number;
		height: number;
		tiles: number[];
	};
	starts: Coordinate[];
	goals: Coordinate[];
}

export interface VerifyResponse {
	valid: boolean;
	solution: Solution | null;
	validation_errors: ValidationError[];
	stats: {
		instruction_count: number | null;
		execution_time_ms: number;
		cost: number | null;
		makespan: number | null;
	};
	error: string | null;
}

export interface SubmitRequest {
	solver_name: string;
	/** For example `empty-8-8.map`, as in `maps/index.json` */
	map_name: string;
	/** For example `scen-even/empty-8-8-even-1.scen` */
	scenario_id: string;
	/** The solver gets the first this many agents of the scenario */
	num_agents: number;
	wasmBytes: Uint8Array;
}

export interface SubmitResponse {
	submission_id: string;
	/** Pass to `waitForJob` for the result */
	job_id: string;
}

export interface JobStatus {
	status: 'queued' | 'running' | 'done';
	/** Jobs that will run before this one */
	jobs_ahead: number;
	result: VerifyResponse | null;
}

export interface LeaderboardEntry {
	username: string;
	solver_name: string;
	map_name: string;
	scenario_id: string;
	num_agents: number;
	cost: number | null;
	makespan: number | null;
	instruction_count: number | null;
	execution_time_ms: number;
	verified_at: string;
}

export interface RegisterRequest {
	username: string;
	email: string;
	key_name: string;
}

export interface RegisterResponse {
	user_id: string;
	api_key: string;
	message: string;
}

/** Largest solver the backend accepts by default (MAX_WASM_SIZE_MB) */
export const MAX_WASM_BYTES = 10 * 1024 * 1024;

/**
 * Build a solver upload: the WASM as a binary file part, everything else as JSON.
 * The Content-Type header must be left to fetch, which adds the part boundary.
 */
function buildUpload({ wasmBytes, ...request }: VerifyRequest | SubmitRequest): FormData {
	if (wasmBytes.byteLength > MAX_WASM_BYTES) {
		const sizeMb = (wasmBytes.byteLength / 1024 / 1024).toFixed(1);
		throw new Error(`WASM file too large: ${sizeMb} MB (max: 10 MB)`);
	}

	const form = new FormData();
	form.append('request', JSON.stringify(request));
	form.append('wasm', new Blob([wasmBytes as BlobPart]), 'solver.wasm');
	return form;
}

export class BackendClient {
	private baseUrl: string;
	private apiKey: string | null;

	constructor(baseUrl: string = 'http://localhost:3000', apiKey: string | null = null) {
		this.baseUrl = baseUrl;
		this.apiKey = apiKey;
	}

	setApiKey(apiKey: string) {
		this.apiKey = apiKey;
	}

	/**
	 * Verify a WASM solver on the backend (no authentication required).
	 * The run is queued; this resolves once it has finished.
	 */
	async verify(request: VerifyRequest): Promise<VerifyResponse> {
		const response = await fetch(`${this.baseUrl}/api/verify`, {
			method: 'POST',
			body: buildUpload(request)
		});

		if (!response.ok) {
			const error = await response.json();
			throw new Error(error.error || 'Verification failed');
		}

		const { job_id } = await response.json();
		return this.waitForJob(job_id);
	}

	/**
	 * Poll a queued job until it has finished
	 */
	async waitForJob(
		jobId: string,
		{ pollMs = 500, timeoutMs = 10 * 60 * 1000 } = {}
	): Promise<VerifyResponse> {
		const deadline = Date.now() + timeoutMs;
		while (Date.now() < deadline) {
			const job = await this.get<JobStatus>(`/api/jobs/${jobId}`);
			if (job.status === 'done' && job.result) return job.result;
			await new Promise((resolve) => setTimeout(resolve, pollMs));
		}
		throw new Error('Timed out waiting for the solver to run');
	}

	/**
	 * Queue a solver to run on a ranked level (requires authentication)
	 */
	async submit(request: SubmitRequest): Promise<SubmitResponse> {
		if (!this.apiKey) {
			throw new Error('API key required for submissions');
		}

		const response = await fetch(`${this.baseUrl}/api/submit`, {
			method: 'POST',
			headers: {
				Authorization: `Bearer ${this.apiKey}`
			},
			body: buildUpload(request)
		});

		if (!response.ok) {
			const error = await response.json();
			throw new Error(error.error || 'Submission failed');
		}

		return response.json();
	}

	/**
	 * Get leaderboard entries
	 */
	async getLeaderboard(mapName?: string, limit: number = 100): Promise<LeaderboardEntry[]> {
		const params = new URLSearchParams();
		if (mapName) params.set('map_name', mapName);
		params.set('limit', limit.toString());

		const response = await fetch(`${this.baseUrl}/api/leaderboard?${params}`);

		if (!response.ok) {
			const error = await response.json();
			throw new Error(error.error || 'Failed to fetch leaderboard');
		}

		const data = await response.json();
		return data.entries;
	}

	private async get<T>(path: string): Promise<T> {
		const response = await fetch(`${this.baseUrl}${path}`);
		if (!response.ok) {
			const error = await response.json();
			throw new Error(error.error || 'Request failed');
		}
		return response.json();
	}

	/**
	 * Register a new user and get an API key
	 */
	async register(request: RegisterRequest): Promise<RegisterResponse> {
		const response = await fetch(`${this.baseUrl}/api/auth/register`, {
			method: 'POST',
			headers: {
				'Content-Type': 'application/json'
			},
			body: JSON.stringify(request)
		});

		if (!response.ok) {
			const error = await response.json();
			throw new Error(error.error || 'Registration failed');
		}

		return response.json();
	}

	/**
	 * Check if backend is available
	 */
	async healthCheck(): Promise<boolean> {
		try {
			const response = await fetch(`${this.baseUrl}/health`, {
				method: 'GET',
				signal: AbortSignal.timeout(5000)
			});
			return response.ok;
		} catch {
			return false;
		}
	}
}

// Singleton instance with environment-based URL
export const backendClient = new BackendClient(
	import.meta.env.VITE_BACKEND_URL || 'http://localhost:3000'
);
