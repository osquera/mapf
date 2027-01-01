// @vitest-environment jsdom
import { beforeEach, expect, it } from 'vitest';
import { finishSignIn, startSignIn } from './sign-in';

const github = {
	id: 'github',
	name: 'GitHub',
	authorize_url: 'https://github.com/login/oauth/authorize?client_id=id',
	pkce: true
};

beforeEach(() => sessionStorage.clear());

const back = (params: Record<string, string>) => finishSignIn(new URLSearchParams(params));

it('returns what the backend needs, once', async () => {
	const { searchParams } = new URL(await startSignIn(github, 'key'));
	const state = searchParams.get('state')!;
	const result = back({ code: 'abc', state })!;
	expect(result).toMatchObject({ provider: 'github', code: 'abc', apiKey: 'key' });

	const verifier = new TextEncoder().encode(result.verifier);
	const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', verifier));
	const challenge = searchParams.get('code_challenge')!.replaceAll('-', '+').replaceAll('_', '/');
	expect(atob(challenge)).toBe(String.fromCharCode(...hash));
	expect(searchParams.get('client_id')).toBe('id');
	expect(() => back({ code: 'abc', state })).toThrow('not started here');
});

it('knows when the key was lost', async () => {
	const { searchParams } = new URL(await startSignIn(github, null));
	expect(back({ code: 'abc', state: searchParams.get('state')! })?.apiKey).toBeNull();
});

it('rejects sign-ins from elsewhere', async () => {
	expect(() => back({ code: 'abc', state: 'x' })).toThrow('not started here');
	await startSignIn(github, 'key');
	expect(() => back({ code: 'abc', state: 'x' })).toThrow('not started here');
	await startSignIn(github, 'key');
	expect(() => back({ code: 'abc' })).toThrow('not started here');
});

it('handles visits without a sign-in and cancelled ones', async () => {
	expect(back({})).toBeNull();
	const url = new URL(await startSignIn({ ...github, pkce: false }, 'key'));
	expect(url.searchParams.has('code_challenge')).toBe(false);
	const state = url.searchParams.get('state')!;
	expect(() => back({ error: 'access_denied', state })).toThrow('cancelled');
});
