<script lang="ts">
	interface Props {
		provider: string;
		handle: string;
		/** Show the whole address of ORCID iDs, as ORCID prefers if there is space */
		full?: boolean;
	}

	let { provider, handle, full = false }: Props = $props();

	const orcid = $derived(provider === 'orcid');
	const url = $derived(
		(orcid ? 'https://orcid.org/' : 'https://github.com/') + encodeURIComponent(handle)
	);
</script>

<a class:full href={url} target="_blank" rel="noopener">
	{#if orcid}
		<!-- ORCID's own icon, which may not be changed and has to be next to every iD -->
		<img src="/orcid.svg" alt="ORCID iD" width="16" height="16" />
		{full ? url : handle}
	{:else}
		{full ? handle : `GitHub: ${handle}`}
	{/if}
</a>

<style>
	a:not(.full) {
		white-space: nowrap;
	}

	.full {
		overflow-wrap: anywhere;
	}

	img {
		vertical-align: -2px;
	}
</style>
