<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		error?: boolean;
		children: Snippet;
	}

	let { error = false, children }: Props = $props();
</script>

<div
	role={error ? 'alert' : 'status'}
	class={['border-l-2 py-1 pl-4', error ? 'border-danger text-danger' : 'border-accent']}
>
	{@render children()}
</div>
