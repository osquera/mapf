import type { Coordinate, Path } from './types';

/** The first 26 agents of room-32-32-4-even-1. No plan has a lower total cost */
export const DEMO_COST = 645;

const MAP = [
	'@@@.@.@@@.@@@.@@@.@@@.@@@.@@@.@@',
	'@...@.......@...@.......@...@...',
	'@...@...@...@.......@...@.......',
	'....@...@.......@...@.......@...',
	'@@@.@@.@@@@.@@.@@@@@@@@@@@@.@@.@',
	'@.......@...........@...@...@...',
	'....@.......@...@...@...@.......',
	'@...@...@...@...@.......@...@...',
	'@@@@@@.@@@@@@@.@@@.@@@@.@.@@@@@.',
	'....@.......@.......@.......@...',
	'@.......@...@...@...@...@.......',
	'@...@...@.......@.......@...@...',
	'@@@@@.@@@.@@@@@@@@.@@@.@@@@.@@@.',
	'@...@.......@...@.......@...@...',
	'@...@...@...........@...@.......',
	'....@...@...@...@...@...@...@...',
	'@@.@@@.@@@@.@@@@@@.@@@.@@@@.@@@.',
	'....@...@...@...@.......@...@...',
	'@...@.......@.......@...........',
	'@.......@...@...@...@...@...@...',
	'@@.@@@@@@.@@@@@@@@@@@@.@@@@.@@@.',
	'@...@.......@...@.......@...@...',
	'@.......@...@.......@...@...@...',
	'....@...@.......@...@...@.......',
	'@.@@@@@@@@@.@@@.@.@@@@@.@@@.@@.@',
	'@...@...@...@...@...@.......@...',
	'........@...@...@.......@...@...',
	'@...@...@...........@...@...@...',
	'@@@.@@@@@@.@@@@@@@.@@@@.@@@.@@@.',
	'....@...@...@...@...@...@...@...',
	'@...........@...@...@...@...@...',
	'@...@...@...@...................'
];

/** Start cell and moves of each agent: up, down, left, right or wait */
const PLANS: [x: number, y: number, moves: string][] = [
	[9, 1, 'RRDDRRRDDRRRRDDDDDDDDDDDDRRRRDDDDRDDDDRRDRRUUURRUU'],
	[31, 22, 'LLDLLDDLDLULLLLDLLLLUUUULLLLDLLLLUULLLLDD'],
	[17, 6, 'ULLLUURURRU'],
	[15, 13, 'DRRRDDDRRRRRDRRRRUUUURRR'],
	[24, 3, 'RRRDDLLDDDDLLLLDDLLLDDDDLULLLLLLDDDLLDDDDRR'],
	[11, 9, 'DDRRRRUURRRDDDDDDDDRRRDDRDDRDDDDRRDRRDDDDDRRUU'],
	[26, 14, 'DWRDDLLDD'],
	[18, 26, 'RRRRRURRR'],
	[15, 6, 'ULUURURRRRURRRRDDRRRRURRRDDDR'],
	[25, 1, 'RRDRRU'],
	[29, 11, 'RR'],
	[25, 23, 'RRUUUUUUUUUUUULLUULLUULLLLLLUULLLLLLLLDLLLLULLUULLUU'],
	[19, 15, 'LDDRRRRRDRRRRDD'],
	[21, 13, 'RDDDDRDRRRRRRRRDD'],
	[6, 5, 'DRRRRRURRRRRRRDDDDRDDRRRDDDDDDDDDDRDDDDDDDDDD'],
	[23, 10, 'LLDLLLDDLDLLLLLLDLRDDLLDLLLLDLLLDDLDDL'],
	[11, 13, 'LLLLLDDD'],
	[2, 5, 'RRRRDDDDRRRDDDDRRDRRRRRRRDDDRRRRDDDDRDDDDRRDR'],
	[0, 17, 'RD'],
	[18, 8, 'URRRRRDDRRRRDWDDDLL'],
	[10, 15, 'RURRRRU'],
	[2, 21, 'UUUUUU'],
	[13, 30, 'RRDRRRRRRRRUUUUUUUULUUUUURRRRRUUUUUUUURRRRUUULUUUU'],
	[1, 6, 'RRURRRRDRRRRURRRRRRRDDDDDDDD'],
	[1, 15, 'RDDRDDRRRRURRRRUUUURRRRRRU'],
	[27, 17, 'UUUUUUURRRRUUULLU']
];

const MOVES: Record<string, Coordinate> = {
	U: { x: 0, y: -1 },
	D: { x: 0, y: 1 },
	L: { x: -1, y: 0 },
	R: { x: 1, y: 0 },
	W: { x: 0, y: 0 }
};

const paths: Path[] = PLANS.map(([x, y, moves]) => {
	const steps = [{ x, y }];
	for (const move of moves) {
		const { x, y } = steps[steps.length - 1];
		steps.push({ x: x + MOVES[move].x, y: y + MOVES[move].y });
	}
	return { steps };
});

/** An optimal plan to show on the home page */
export const demo = {
	width: MAP[0].length,
	height: MAP.length,
	tiles: Uint8Array.from(MAP.join(''), (tile) => (tile === '.' ? 1 : 0)),
	paths,
	agents: paths.map(({ steps }) => ({ start: steps[0], goal: steps[steps.length - 1] }))
};
