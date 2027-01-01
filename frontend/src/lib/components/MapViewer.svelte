<script lang="ts">
	import { onDestroy, onMount } from 'svelte';
	import type { Coordinate, Path } from '$lib/types';
	import Button from './Button.svelte';

	interface Props {
		width: number;
		height: number;
		tiles: Uint8Array;
		cellSize?: number;
		paths?: Path[];
		agents?: { start: Coordinate; goal: Coordinate }[];
		/** Play the paths back and forth from the start, unless the visitor prefers no motion */
		loop?: boolean;
		/** What the map shows, for screen readers */
		label?: string;
	}

	let {
		width,
		height,
		tiles,
		cellSize = 16,
		paths = [],
		agents = [],
		loop = false,
		label = 'Map'
	}: Props = $props();

	/** Browsers can't show a canvas of more than about 16,000 pixels, and it takes a lot of memory */
	const MAX_CANVAS = 4096;
	const cell = $derived(
		Math.max(1, Math.min(cellSize, Math.floor(MAX_CANVAS / Math.max(width, height))))
	);
	/** Size of agents and goals, which have to stay visible on large maps */
	const marker = $derived(cell < 16 ? 24 : cell);

	let canvas: HTMLCanvasElement;
	let background: HTMLCanvasElement;
	let currentStep = $state(0);
	let isPlaying = $state(false);
	let animationFrame: number;
	let lastTime: number;
	let speed = $state(2); // steps per second
	/** -1 while a loop plays backwards */
	let direction = 1;
	/** Like `currentStep`, but goes past both ends while a loop rests there */
	let position = 0;
	/** Changes when the visitor switches between light and dark */
	let theme = $state(0);

	const maxSteps = $derived(Math.max(0, ...paths.map((p) => p.steps.length - 1)));

	/** Seconds a loop rests at each end */
	const REST = 1.5;
	const AGENT_COLORS = 6;

	/** Colours are defined in app.css */
	function color(name: string) {
		return getComputedStyle(document.documentElement).getPropertyValue(`--${name}`);
	}

	onMount(() => {
		const dark = matchMedia('(prefers-color-scheme: dark)');
		const update = () => theme++;
		dark.addEventListener('change', update);
		if (loop) {
			if (matchMedia('(prefers-reduced-motion: reduce)').matches) currentStep = maxSteps / 3;
			else togglePlay();
		}
		return () => dark.removeEventListener('change', update);
	});

	function togglePlay() {
		isPlaying = !isPlaying;
		if (isPlaying) {
			if (!loop && currentStep >= maxSteps) {
				currentStep = 0;
			}
			lastTime = performance.now();
			animationFrame = requestAnimationFrame(animate);
		} else {
			cancelAnimationFrame(animationFrame);
		}
	}

	function animate(time: number) {
		if (!isPlaying) return;
		const dt = (time - lastTime) / 1000;
		lastTime = time;

		if (loop) {
			position += direction * dt * speed;
			const rest = REST * speed;
			if (position > maxSteps + rest) direction = -1;
			if (position < -rest) direction = 1;
			currentStep = Math.max(0, Math.min(position, maxSteps));
		} else {
			currentStep += dt * speed;
			if (currentStep >= maxSteps) {
				currentStep = maxSteps;
				isPlaying = false;
				return;
			}
		}
		animationFrame = requestAnimationFrame(animate);
	}

	function handleSliderChange(e: Event) {
		const target = e.target as HTMLInputElement;
		currentStep = parseFloat(target.value);
		if (isPlaying) {
			isPlaying = false;
			cancelAnimationFrame(animationFrame);
		}
	}

	/** Draw the map once, since large ones are too slow to draw for every frame */
	function drawTiles() {
		const image = document.createElement('canvas');
		image.width = width * cell;
		image.height = height * cell;
		const ctx = image.getContext('2d');
		if (!ctx) return image;

		ctx.fillStyle = color('map-wall');
		ctx.fillRect(0, 0, image.width, image.height);
		ctx.fillStyle = color('map-free');
		ctx.strokeStyle = color('map-grid');
		for (let y = 0; y < height; y++) {
			for (let x = 0; x < width; x++) {
				if (tiles[y * width + x] !== 1) continue;
				ctx.fillRect(x * cell, y * cell, cell, cell);
				if (cell >= 8) ctx.strokeRect(x * cell + 0.5, y * cell + 0.5, cell - 1, cell - 1);
			}
		}
		return image;
	}

	function draw() {
		const ctx = canvas?.getContext('2d');
		if (!ctx) return;

		ctx.drawImage(background, 0, 0);

		const colors = Array.from({ length: AGENT_COLORS }, (_, i) => color(`agent-${i + 1}`));
		const center = ({ x, y }: Coordinate): [number, number] => [(x + 0.5) * cell, (y + 0.5) * cell];

		// Paths, as thin lines
		ctx.lineWidth = Math.max(1.5, cell / 10);
		ctx.lineJoin = 'round';
		ctx.globalAlpha = 0.35;
		paths.forEach((path, i) => {
			ctx.strokeStyle = colors[i % colors.length];
			ctx.beginPath();
			for (const step of path.steps) ctx.lineTo(...center(step));
			ctx.stroke();
		});
		ctx.globalAlpha = 1;

		// Goals, as rings in the colour of their agent
		ctx.lineWidth = Math.max(1.5, marker / 10);
		agents.forEach(({ goal }, i) => {
			ctx.strokeStyle = colors[i % colors.length];
			ctx.beginPath();
			ctx.arc(...center(goal), marker * 0.36, 0, Math.PI * 2);
			ctx.stroke();
		});

		// Agents where they are now, or at the start if there are no paths yet
		const positions = paths.length > 0 ? paths.map(positionNow) : agents.map((a) => a.start);
		ctx.textAlign = 'center';
		ctx.textBaseline = 'middle';
		ctx.font = `600 ${marker * 0.42}px 'Inter Variable', sans-serif`;
		positions.forEach((position, i) => {
			ctx.fillStyle = colors[i % colors.length];
			ctx.beginPath();
			ctx.arc(...center(position), marker * 0.36, 0, Math.PI * 2);
			ctx.fill();
			if (loop) return;
			ctx.fillStyle = color('map-free');
			ctx.fillText(String(i + 1), ...center(position));
		});
	}

	/** Position between two cells at `currentStep` */
	function positionNow({ steps }: Path): Coordinate {
		const t = Math.min(currentStep, steps.length - 1);
		const from = steps[Math.floor(t)];
		const to = steps[Math.ceil(t)];
		const part = t % 1;
		return { x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part };
	}

	// Before the effect that draws it
	$effect(() => {
		void theme;
		background = drawTiles();
	});

	onDestroy(() => {
		if (typeof window !== 'undefined') {
			cancelAnimationFrame(animationFrame);
		}
	});

	$effect(() => {
		// Redraw when props or state change
		void [tiles, cell, paths, agents, currentStep, theme];
		draw();
	});

	// Reset currentStep when paths change significantly (e.g. new solution)
	$effect(() => {
		if (paths) {
			// If paths change, we might want to reset, but only if it's a new solve.
			// For now, let's just clamp currentStep.
			if (currentStep > maxSteps) currentStep = 0;
		}
	});
</script>

<div class="flex flex-col gap-3">
	<div role="img" aria-label={label} class="self-start rounded-sm border border-line">
		<canvas bind:this={canvas} width={width * cell} height={height * cell} class="h-auto max-w-full"
		></canvas>
	</div>

	{#if loop}
		<div>
			<button
				type="button"
				onclick={togglePlay}
				class="text-sm text-muted underline decoration-line underline-offset-3 hover:text-ink"
			>
				{isPlaying ? 'Pause' : 'Play'}
			</button>
		</div>
	{:else if paths.length > 0}
		<div class="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm text-muted">
			<Button onclick={togglePlay}>{isPlaying ? 'Pause' : 'Play'}</Button>
			<input
				type="range"
				aria-label="Timestep"
				class="min-w-32 flex-1 accent-accent"
				min="0"
				max={maxSteps}
				step="0.01"
				value={currentStep}
				oninput={handleSliderChange}
			/>
			<span class="font-mono">{Math.floor(currentStep)} / {maxSteps}</span>
			<label class="flex items-center gap-2">
				Steps per second
				<input
					type="number"
					class="control w-20"
					bind:value={speed}
					min="0.1"
					max="50"
					step="0.1"
				/>
			</label>
		</div>
	{/if}
</div>
