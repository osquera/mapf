<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		label: string;
		/** The input, usually with the class `control` */
		children: Snippet;
	}

	let { label, children }: Props = $props();
</script>

<label class="flex min-w-0 flex-col gap-1.5 text-sm text-muted">
	{label}
	{@render children()}
</label>
