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
	const { searchParams } = new URL(await startSignIn(github, 'sign-in'));
	const state = searchParams.get('state')!;
	const result = back({ code: 'abc', state })!;
	expect(result).toMatchObject({
		purpose: 'sign-in',
		proof: { provider: 'github', code: 'abc' }
	});

	const verifier = new TextEncoder().encode(result.proof.code_verifier);
	const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', verifier));
	const challenge = searchParams.get('code_challenge')!.replaceAll('-', '+').replaceAll('_', '/');
	expect(atob(challenge)).toBe(String.fromCharCode(...hash));
	expect(searchParams.get('client_id')).toBe('id');
	expect(() => back({ code: 'abc', state })).toThrow('not started here');
});

it('remembers what the sign-in was for', async () => {
	const { searchParams } = new URL(await startSignIn(github, 'link'));
	expect(back({ code: 'abc', state: searchParams.get('state')! })?.purpose).toBe('link');
});

it('rejects sign-ins from elsewhere', async () => {
	expect(() => back({ code: 'abc', state: 'x' })).toThrow('not started here');
	await startSignIn(github, 'sign-in');
	expect(() => back({ code: 'abc', state: 'x' })).toThrow('not started here');
	await startSignIn(github, 'sign-in');
	expect(() => back({ code: 'abc' })).toThrow('not started here');
});

it('handles visits without a sign-in and cancelled ones', async () => {
	expect(back({})).toBeNull();
	const url = new URL(await startSignIn({ ...github, pkce: false }, 'sign-in'));
	expect(url.searchParams.has('code_challenge')).toBe(false);
	const state = url.searchParams.get('state')!;
	expect(() => back({ error: 'access_denied', state })).toThrow('cancelled');
});
