import type { Paper, Suite } from './api';

export const MAPF_BENCHMARKS: Paper = {
	title: 'Multi-Agent Pathfinding: Definitions, Variants, and Benchmarks',
	authors: 'Stern et al.',
	year: 2019,
	url: 'https://doi.org/10.1609/socs.v10i1.18510'
};
const GRID_BENCHMARKS: Paper = {
	title: 'Benchmarks for Grid-Based Pathfinding',
	authors: 'Sturtevant',
	year: 2012,
	url: 'https://doi.org/10.1109/TCIAIG.2012.2197681'
};

/** Papers that describe the maps of a suite */
export function mapPapers(suite: string): Paper[] {
	if (suite === 'large') return [GRID_BENCHMARKS];
	return suite === 'all' || suite === 'game'
		? [MAPF_BENCHMARKS, GRID_BENCHMARKS]
		: [MAPF_BENCHMARKS];
}

/** Display name of a suite */
export function suiteLabel(name: string): string {
	return name === 'all' ? 'All maps' : name[0].toUpperCase() + name.slice(1);
}

export function levelCount(suite: Suite): number {
	return suite.ladders.reduce((sum, ladder) => sum + ladder.agent_counts.length, 0);
}

export function scenarioLabel(id: string): string {
	return id.replace(/^.*\//, '').replace(/\.scen$/, '');
}
