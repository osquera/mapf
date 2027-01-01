import type { Provider, SignInProof } from './api';

const STORAGE_KEY = 'sign-in';

/** What we need again once the browser is back. Only kept in this tab */
interface Pending {
	provider: string;
	state: string;
	verifier: string;
	apiKey: string | null;
}

export interface SignIn extends SignInProof {
	/** Null if the user signed in because they lost it */
	apiKey: string | null;
}

function base64Url(bytes: Uint8Array): string {
	return btoa(String.fromCharCode(...bytes))
		.replaceAll('+', '-')
		.replaceAll('/', '_')
		.replaceAll('=', '');
}

const randomText = () => base64Url(crypto.getRandomValues(new Uint8Array(32)));

/** Remember a new sign-in, and return the address where the user can do it */
export async function startSignIn(provider: Provider, apiKey: string | null): Promise<string> {
	const pending = { provider: provider.id, state: randomText(), verifier: randomText(), apiKey };
	const url = new URL(provider.authorize_url);
	url.searchParams.set('state', pending.state);
	if (provider.pkce) {
		const verifier = new TextEncoder().encode(pending.verifier);
		const hash = await crypto.subtle.digest('SHA-256', verifier);
		url.searchParams.set('code_challenge', base64Url(new Uint8Array(hash)));
		url.searchParams.set('code_challenge_method', 'S256');
	}
	sessionStorage.setItem(STORAGE_KEY, JSON.stringify(pending));
	return url.href;
}

/**
 * Get the result of a sign-in from the address the user came back to, or null if there
 * is none. Throws if it wasn't started in this tab: someone may have sent the user a
 * link in order to connect the wrong accounts.
 */
export function finishSignIn(params: URLSearchParams): SignIn | null {
	const code = params.get('code');
	if (!code && !params.has('error')) return null;

	const stored = sessionStorage.getItem(STORAGE_KEY);
	sessionStorage.removeItem(STORAGE_KEY);
	const pending: Pending | null = stored && JSON.parse(stored);
	if (!pending || params.get('state') !== pending.state) {
		throw new Error('This sign-in was not started here. Please try again.');
	}
	if (!code) throw new Error('The sign-in was cancelled.');
	const { provider, verifier, apiKey } = pending;
	return { provider, code, verifier, apiKey };
}
