import { afterEach, describe, expect, it, vi } from 'vitest';
import { BackendClient, MAX_WASM_BYTES } from './client';

const problem = {
	map: { width: 1, height: 1, tiles: [1] },
	starts: [{ x: 0, y: 0 }],
	goals: [{ x: 0, y: 0 }]
};

function mockFetch() {
	const fetchMock = vi.fn<(url: string, init: RequestInit) => Promise<object>>(async () => ({
		ok: true,
		json: async () => ({ job_id: 'j', status: 'done', result: { valid: true } })
	}));
	vi.stubGlobal('fetch', fetchMock);
	return fetchMock;
}

afterEach(() => vi.unstubAllGlobals());

describe('solver uploads', () => {
	it('sends the WASM as a binary part and the rest as JSON', async () => {
		const fetchMock = mockFetch();
		const wasmBytes = new Uint8Array([0, 0x61, 0x73, 0x6d, 0xff]);

		await new BackendClient('http://backend').verify({ wasmBytes, ...problem });

		const [url, init] = fetchMock.mock.calls[0];
		expect(url).toBe('http://backend/api/verify');
		expect(init.headers).toBeUndefined(); // fetch must set the boundary itself
		const form = init.body as FormData;
		expect((form.get('wasm') as File).size).toBe(wasmBytes.length);
		expect(JSON.parse(form.get('request') as string)).toEqual(problem);
	});

	it('includes the API key and metadata when submitting', async () => {
		const fetchMock = mockFetch();
		const metadata = { solver_name: 's', suite: 'all' };

		await new BackendClient('http://backend', 'key').submit({
			wasmBytes: new Uint8Array(1),
			...metadata
		});

		const [, init] = fetchMock.mock.calls[0];
		expect(init.headers).toEqual({ Authorization: 'Bearer key' });
		const form = init.body as FormData;
		expect(JSON.parse(form.get('request') as string)).toEqual(metadata);
	});

	it('waits for a queued job to finish', async () => {
		const statuses = ['queued', 'running', 'done'];
		const fetchMock = vi.fn<(url: string) => Promise<object>>(async () => {
			const status = statuses.shift();
			const result = status === 'done' ? { valid: true } : null;
			return { ok: true, json: async () => ({ status, jobs_ahead: 0, result }) };
		});
		vi.stubGlobal('fetch', fetchMock);

		const result = await new BackendClient('http://backend').waitForJob('j', { pollMs: 1 });
		expect(result).toEqual({ valid: true });
		expect(fetchMock.mock.calls.map(([url]) => url)).toEqual(
			Array(3).fill('http://backend/api/jobs/j')
		);
	});

	it('rejects an oversized solver without uploading it', async () => {
		const fetchMock = mockFetch();
		const wasmBytes = new Uint8Array(MAX_WASM_BYTES + 1);

		await expect(new BackendClient().verify({ wasmBytes, ...problem })).rejects.toThrow(
			'WASM file too large'
		);
		expect(fetchMock).not.toHaveBeenCalled();
	});
});
