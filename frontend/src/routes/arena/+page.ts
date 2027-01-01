import { redirect } from '@sveltejs/kit';

// The playground's former address
export function load() {
	redirect(308, '/playground');
}
