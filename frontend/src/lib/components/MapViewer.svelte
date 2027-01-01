<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
	import type { Agent, Coordinate, Path } from '$lib/types';
	import Button from './Button.svelte';

	interface Props {
		width: number;
		height: number;
		tiles: Uint8Array;
		cellSize?: number;
		paths?: Path[];
		agents?: Agent[];
		/** Play the paths back and forth from the start, unless the visitor prefers no motion */
		loop?: boolean;
		/** Show new paths at this timestep instead of playing them */
		at?: number | null;
		/** Agent whose path is highlighted. Clicking on an agent changes it */
		selected?: number | null;
		/** Makes the map editable: called for every cell the visitor draws over, with
		 * `first` for the first one */
		oncell?: (cell: Coordinate, first: boolean) => void;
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
		at = null,
		selected = $bindable(null),
		oncell,
		label = 'Map'
	}: Props = $props();

	/** Browsers can't show a canvas of more than about 16,000 pixels, and it takes a lot of memory */
	const MAX_CANVAS = 4096;
	const cell = $derived(
		Math.max(1, Math.min(cellSize, Math.floor(MAX_CANVAS / Math.max(width, height))))
	);
	/** Size of agents and goals, which have to stay visible on large maps */
	const marker = $derived(Math.max(cell, agents.length > 50 ? 12 : 24));
	/** More would hide the map */
	const MAX_SHOWN_PATHS = 40;

	let canvas: HTMLCanvasElement;
	let background: HTMLCanvasElement;
	let currentStep = $state(0);
	let isPlaying = $state(false);
	let animationFrame: number;
	let lastTime: number;
	let speed = $state(1);
	const maxSteps = $derived(Math.max(0, ...paths.map((p) => p.steps.length - 1)));
	/** Timesteps per second. Long solutions play faster */
	const pace = $derived(speed * (loop ? 2 : Math.max(3, maxSteps / 30)));
	/** Cell that the keyboard draws in */
	let cursor = $state<Coordinate | null>(null);
	let lastDrawn = -1;
	/** -1 while a loop plays backwards */
	let direction = 1;
	/** Like `currentStep`, but goes past both ends while a loop rests there */
	let position = 0;
	/** Changes when the visitor switches between light and dark */
	let theme = $state(0);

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

	function stop() {
		isPlaying = false;
		cancelAnimationFrame(animationFrame);
	}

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
		// The first frame can be from just before the start
		const dt = Math.max(0, time - lastTime) / 1000;
		lastTime = time;

		if (loop) {
			position += direction * dt * pace;
			const rest = REST * pace;
			if (position > maxSteps + rest) direction = -1;
			if (position < -rest) direction = 1;
			currentStep = Math.max(0, Math.min(position, maxSteps));
		} else {
			currentStep += dt * pace;
			if (currentStep >= maxSteps) {
				currentStep = maxSteps;
				isPlaying = false;
				return;
			}
		}
		animationFrame = requestAnimationFrame(animate);
	}

	/** Cell under the pointer */
	function cellAt(event: PointerEvent): Coordinate {
		const box = canvas.getBoundingClientRect();
		const part = (at: number, size: number, count: number) =>
			Math.max(0, Math.min(count - 1, Math.floor((at / size) * count)));
		return {
			x: part(event.clientX - box.left, box.width, width),
			y: part(event.clientY - box.top, box.height, height)
		};
	}

	function drawAt(cell: Coordinate, first: boolean) {
		const index = cell.y * width + cell.x;
		if (!first && index === lastDrawn) return;
		lastDrawn = index;
		oncell?.(cell, first);
	}

	function handlePointerDown(event: PointerEvent) {
		const cell = cellAt(event);
		if (oncell) {
			cursor = null;
			canvas.setPointerCapture(event.pointerId);
			drawAt(cell, true);
			return;
		}
		const reach = Math.max(1, marker / 2 / (canvas.width / width));
		let nearest: number | null = null;
		let best = reach;
		positions().forEach(({ x, y }, i) => {
			const distance = Math.hypot(x - cell.x, y - cell.y);
			if (distance <= best) [nearest, best] = [i, distance];
		});
		selected = nearest === selected ? null : nearest;
	}

	function handlePointerMove(event: PointerEvent) {
		if (oncell && event.buttons > 0) drawAt(cellAt(event), false);
	}

	function handleKey(event: KeyboardEvent) {
		if (!oncell) return;
		const moves: Record<string, [number, number]> = {
			ArrowUp: [0, -1],
			ArrowDown: [0, 1],
			ArrowLeft: [-1, 0],
			ArrowRight: [1, 0]
		};
		const move = moves[event.key];
		const now = cursor ?? { x: 0, y: 0 };
		if (move) {
			const clamp = (n: number, size: number) => Math.max(0, Math.min(size - 1, n));
			cursor = { x: clamp(now.x + move[0], width), y: clamp(now.y + move[1], height) };
		} else if (event.key === 'Enter' || event.key === ' ') {
			cursor = now;
			drawAt(now, true);
		} else {
			return;
		}
		event.preventDefault();
	}

	function handleSliderChange(e: Event) {
		const target = e.target as HTMLInputElement;
		currentStep = parseFloat(target.value);
		stop();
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

		const isFaint = (agent: number) => selected !== null && agent !== selected;

		// Paths, as thin lines
		ctx.lineJoin = 'round';
		paths.forEach((path, i) => {
			if (selected === null ? paths.length > MAX_SHOWN_PATHS : i !== selected) return;
			ctx.globalAlpha = selected === null ? 0.35 : 1;
			ctx.lineWidth = Math.max(selected === null ? 1.5 : 3, cell / 10);
			ctx.strokeStyle = colors[i % colors.length];
			ctx.beginPath();
			for (const step of path.steps) ctx.lineTo(...center(step));
			ctx.stroke();
		});

		// Goals, as rings in the colour of their agent
		ctx.lineWidth = Math.max(1.5, marker / 10);
		agents.forEach(({ goal }, i) => {
			ctx.globalAlpha = isFaint(i) ? 0.15 : 1;
			ctx.strokeStyle = colors[i % colors.length];
			ctx.beginPath();
			ctx.arc(...center(goal), marker * 0.36, 0, Math.PI * 2);
			ctx.stroke();
		});

		ctx.textAlign = 'center';
		ctx.textBaseline = 'middle';
		ctx.font = `600 ${marker * 0.42}px 'Inter Variable', sans-serif`;
		positions().forEach((position, i) => {
			ctx.globalAlpha = isFaint(i) ? 0.3 : 1;
			ctx.fillStyle = colors[i % colors.length];
			ctx.beginPath();
			ctx.arc(...center(position), marker * 0.36, 0, Math.PI * 2);
			ctx.fill();
			if (loop || marker < 20) return;
			ctx.fillStyle = color('map-free');
			ctx.fillText(String(i), ...center(position));
		});
		ctx.globalAlpha = 1;

		if (oncell && cursor) {
			ctx.lineWidth = 3;
			ctx.strokeStyle = color('color-ink');
			ctx.strokeRect(cursor.x * cell, cursor.y * cell, cell, cell);
		}
	}

	/** Agents where they are now, or at the start if there are no paths yet */
	function positions(): Coordinate[] {
		return paths.length > 0 ? paths.map(positionNow) : agents.map((a) => a.start);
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
		void [tiles, cell, paths, agents, currentStep, theme, selected, cursor, oncell];
		draw();
	});

	// Show a new solution from the start, or at the requested time
	$effect(() => {
		const isNew = paths.length > 0;
		const time = at;
		if (loop) return;
		untrack(() => {
			stop();
			currentStep = Math.min(time ?? 0, maxSteps);
			const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
			if (isNew && time === null && !still) togglePlay();
		});
	});
</script>

<div class="flex flex-col gap-3">
	<!-- A canvas that can be drawn on with the pointer or arrow keys -->
	<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
	<div
		role={oncell ? 'application' : 'img'}
		aria-label={label}
		tabindex={oncell ? 0 : undefined}
		onkeydown={handleKey}
		class="self-start rounded-sm border border-line"
	>
		<canvas
			bind:this={canvas}
			width={width * cell}
			height={height * cell}
			class={['h-auto max-w-full', oncell && 'cursor-crosshair touch-none']}
			onpointerdown={handlePointerDown}
			onpointermove={handlePointerMove}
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
				Speed
				<select class="control" bind:value={speed}>
					{#each [0.25, 0.5, 1, 2, 4] as factor}
						<option value={factor}>{factor}×</option>
					{/each}
				</select>
			</label>
		</div>
	{/if}
</div>
