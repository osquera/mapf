<script lang="ts">
	import type { HTMLButtonAttributes } from 'svelte/elements';

	interface Props extends HTMLButtonAttributes {
		/** Only one main button per form or page */
		main?: boolean;
	}

	// svelte-ignore custom_element_props_identifier
	let { main = false, type = 'button', children, ...rest }: Props = $props();
</script>

<button
	{type}
	{...rest}
	class={[
		'h-10 rounded-md border px-4 font-medium transition-colors disabled:opacity-50',
		main
			? 'border-accent bg-accent text-paper enabled:hover:border-accent-strong enabled:hover:bg-accent-strong'
			: 'border-line text-ink enabled:hover:border-muted'
	]}
>
	{@render children?.()}
</button>
