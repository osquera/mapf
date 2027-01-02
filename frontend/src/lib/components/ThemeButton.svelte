<script lang="ts">
	function toggle() {
		const root = document.documentElement;
		const theme = root.dataset.theme === 'dark' ? 'light' : 'dark';
		root.dataset.theme = theme;
		const system = matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
		try {
			// Go back to following the system if that looks the same
			if (theme === system) localStorage.removeItem('theme');
			else localStorage.setItem('theme', theme);
		} catch {
			// Storage can be blocked. Then it lasts until the page is reloaded
		}
	}
</script>

<button
	type="button"
	onclick={toggle}
	aria-label="Switch between light and dark mode"
	title="Switch between light and dark mode"
	class="-my-1 block rounded-md p-1 text-muted hover:text-ink"
>
	<svg
		viewBox="0 0 24 24"
		width="18"
		height="18"
		fill="none"
		stroke="currentColor"
		stroke-width="2"
		stroke-linecap="round"
		stroke-linejoin="round"
		aria-hidden="true"
	>
		<path class="dark:hidden" d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5Z" />
		<g class="hidden dark:inline">
			<circle cx="12" cy="12" r="4" />
			<path
				d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"
			/>
		</g>
	</svg>
</button>
