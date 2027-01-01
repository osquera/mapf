// API client for backend server verification
import type { Coordinate, Path } from '../types';

/** A ranked level, or a problem of your own */
export type VerifyRequest = { wasmBytes: Uint8Array } & (
	| { scenario_id: string; num_agents: number }
	| {
			map: { width: number; height: number; tiles: number[] };
			starts: Coordinate[];
			goals: Coordinate[];
	  }
);

export interface VerifyResponse {
	valid: boolean;
	solution: { paths: Path[] } | null;
	/** At most one, since the server stops at the first */
	validation_errors: { agent_index: number; timestep: number | null; details: string }[];
	stats: {
		instruction_count: number | null;
		execution_time_ms: number;
		cost: number | null;
		makespan: number | null;
	};
	/** What the run would get on the leaderboard, if it is valid */
	score: { score: number } | null;
	error: string | null;
}

/** A solution from the leaderboard */
export interface StoredSolution {
	solver_name: string;
	username: string;
	cost: number;
	makespan: number;
	instruction_count: number;
	score: number;
	/** Of each agent, see `decodeMoves` */
	moves: string[];
}

export interface SubmitRequest {
	solver_name: string;
	/** Name of a suite from `getSuites` */
	suite: string;
	/** Id of a method from `getMethods` */
	method?: string;
	wasmBytes: Uint8Array;
}

export interface SubmitResponse {
	submission_id: string;
	/** Number of levels the solver will be run on */
	levels: number;
}

/** One scenario at increasing agent counts; each count is a level */
export interface Ladder {
	map_name: string;
	scenario_id: string;
	agent_counts: number[];
}

/** A service whose accounts can be linked */
export interface Provider {
	id: string;
	name: string;
	authorize_url: string;
	/** Whether it supports `code_challenge` */
	pkce: boolean;
}

/** What is left of signing in to a provider, see sign-in.ts */
export interface SignInProof {
	provider: string;
	code: string;
	verifier: string;
}

export interface Account {
	username: string;
	/** Shown on the leaderboard */
	linked: { provider: string; handle: string }[];
}

export interface Paper {
	title: string;
	authors: string;
	year: number;
	url: string;
}

/** A kind of solver, with the paper that introduced it */
export interface Method {
	id: string;
	name: string;
	paper: Paper;
}

/** A group of levels that solvers are submitted to and ranked on */
export interface Suite {
	name: string;
	ladders: Ladder[];
}

export interface LevelResult {
	map_name: string;
	scenario_id: string;
	num_agents: number;
	valid: boolean;
	cost: number | null;
	makespan: number | null;
	instruction_count: number | null;
	execution_time_ms: number;
	error_message: string | null;
	/** 0-100, and 0 if not solved */
	score: number;
	cost_score: number;
	speed_score: number;
	/** Null if the best possible cost isn't known */
	optimal: boolean | null;
}

export interface SubmissionStatus {
	solver_name: string;
	suite: string;
	completed: boolean;
	/** Kept off the leaderboard until an admin has looked at it */
	under_review: boolean;
	levels: number;
	levels_done: number;
	levels_solved: number;
	results: LevelResult[];
}

/** Rank by overall score, fewest actions or fewest instructions */
export type SortBy = 'score' | 'cost' | 'speed';

export interface JobStatus {
	status: 'queued' | 'running' | 'done';
	/** Jobs that will run before this one */
	jobs_ahead: number;
	result: VerifyResponse | null;
}

export interface SuiteEntry {
	submission_id: string;
	username: string;
	/** Names of linked accounts */
	github: string | null;
	orcid: string | null;
	solver_name: string;
	method: string | null;
	solved: number;
	/** Levels solved with a cost known to be the lowest possible */
	optimal: number;
	/** Averages over all levels, 0-100 */
	score: number;
	cost_score: number;
	speed_score: number;
	submitted_at: string;
}

/** A solver that was last ranked in an earlier version of the levels */
export interface EarlierEntry extends SuiteEntry {
	version: number;
	/** Position in the ranking of that version */
	rank: number;
	levels: number;
}

export interface SuiteLeaderboard {
	version: number;
	levels: number;
	entries: SuiteEntry[];
	earlier: EarlierEntry[];
}

/** Versions of the ranked levels. Scores of different versions can't be compared */
export interface Versions {
	/** Oldest first */
	versions: number[];
	/** The one shown on the leaderboard */
	ranked: number;
	/** The one solvers are submitted to */
	open: number;
}

export interface LevelEntry {
	submission_id: string;
	username: string;
	/** Names of linked accounts */
	github: string | null;
	orcid: string | null;
	solver_name: string;
	method: string | null;
	score: number;
	optimal: boolean | null;
	cost: number;
	makespan: number;
	instruction_count: number;
	/** Whether `getSolution` has it */
	has_solution: boolean;
	submitted_at: string;
}

export interface RegisterRequest {
	username: string;
	email: string;
	key_name: string;
}

export interface NewKey {
	username: string;
	api_key: string;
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
	 * Queue a solver to run on a whole suite (requires authentication)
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

	/** Get the versions of the ranked levels */
	async getVersions(): Promise<Versions> {
		return this.get('/api/versions');
	}

	/** Get the suites of a version, by default the one solvers can be submitted to */
	async getSuites(version?: number): Promise<Suite[]> {
		return this.get(version ? `/api/suites?version=${version}` : '/api/suites');
	}

	/** Get the kinds of solvers to choose from when submitting */
	async getMethods(): Promise<Method[]> {
		return this.get('/api/methods');
	}

	/** Get the progress and per-level results of a submission */
	async getSubmission(id: string): Promise<SubmissionStatus> {
		return this.get(`/api/submissions/${id}`);
	}

	/** Get how a submission solved a level. Only stored for the best one of each level */
	async getSolution(id: string, scenario_id: string, numAgents: number): Promise<StoredSolution> {
		const params = new URLSearchParams({ scenario_id, num_agents: String(numAgents) });
		return this.get(`/api/submissions/${encodeURIComponent(id)}/solution?${params}`);
	}

	/** Rank solvers over all levels of a suite */
	async getLeaderboard(version: number, suite: string, sort: SortBy): Promise<SuiteLeaderboard> {
		const params = { version: String(version), suite, sort };
		return this.get(`/api/leaderboard?${new URLSearchParams(params)}`);
	}

	/** Rank solvers on a single level */
	async getLevelLeaderboard(
		version: number,
		{ map_name, scenario_id }: Ladder,
		numAgents: number,
		sort: SortBy
	): Promise<LevelEntry[]> {
		const params = {
			version: String(version),
			map_name,
			scenario_id,
			num_agents: String(numAgents),
			sort
		};
		const data = await this.get<{ entries: LevelEntry[] }>(
			`/api/leaderboard/level?${new URLSearchParams(params)}`
		);
		return data.entries;
	}

	/** Get the services whose accounts can be linked */
	async getProviders(): Promise<Provider[]> {
		return this.get('/api/auth/providers');
	}

	/** Get the user that the API key belongs to */
	async getAccount(): Promise<Account> {
		return this.get('/api/account', this.authorized());
	}

	/** Link the account that the user has just signed in to */
	async linkAccount({ provider, code, verifier }: SignInProof): Promise<Account> {
		const request = { provider, code, code_verifier: verifier };
		return this.post('/api/account/links', request, this.authorized().headers);
	}

	async unlinkAccount(provider: string): Promise<void> {
		const response = await fetch(`${this.baseUrl}/api/account/links/${provider}`, {
			method: 'DELETE',
			...this.authorized()
		});
		if (!response.ok) throw new Error('Failed to unlink the account');
	}

	private authorized() {
		return { headers: { Authorization: `Bearer ${this.apiKey}` } };
	}

	private post<T>(path: string, body: object, headers = {}): Promise<T> {
		return this.get(path, {
			method: 'POST',
			headers: { ...headers, 'Content-Type': 'application/json' },
			body: JSON.stringify(body)
		});
	}

	private async get<T>(path: string, init?: RequestInit): Promise<T> {
		const response = await fetch(`${this.baseUrl}${path}`, init);
		if (!response.ok) {
			const error = await response.json();
			throw new Error(error.error || 'Request failed');
		}
		return response.json();
	}

	/** Register a new user and get an API key */
	async register(request: RegisterRequest): Promise<NewKey> {
		return this.post('/api/auth/register', request);
	}

	/** Replace a lost API key, with the linked account that the user has just signed in to */
	async recoverKey({ provider, code, verifier }: SignInProof): Promise<NewKey> {
		return this.post('/api/auth/recover', { provider, code, code_verifier: verifier });
	}

	/** Replace the API key, after which the old one doesn't work any more */
	async replaceKey(): Promise<NewKey> {
		return this.post('/api/account/key', {}, this.authorized().headers);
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
