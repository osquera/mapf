import type { Suite } from './api';

/** Display name of a suite */
export function suiteLabel(name: string): string {
	return name === 'all' ? 'All maps' : name[0].toUpperCase() + name.slice(1);
}

export function levelCount(suite: Suite): number {
	return suite.ladders.reduce((sum, ladder) => sum + ladder.agent_counts.length, 0);
}
