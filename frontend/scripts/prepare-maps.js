import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

// Paths
const PROJECT_ROOT = path.resolve(__dirname, '../..');
const MAPS_SRC = path.join(PROJECT_ROOT, 'maps/mapf-map');
const STATIC_DEST = path.join(PROJECT_ROOT, 'frontend/static/maps');

// Ensure destination exists
if (fs.existsSync(STATIC_DEST)) {
	fs.rmSync(STATIC_DEST, { recursive: true, force: true });
}
fs.mkdirSync(STATIC_DEST, { recursive: true });

for (const file of fs.readdirSync(MAPS_SRC).filter((f) => f.endsWith('.map'))) {
	fs.copyFileSync(path.join(MAPS_SRC, file), path.join(STATIC_DEST, file));
}
fs.cpSync(path.join(MAPS_SRC, 'scen-even'), path.join(STATIC_DEST, 'scen-even'), {
	recursive: true
});

// The ranked levels with their best possible costs, grouped by scenario. See `Ladder` in levels.ts
const bounds = fs.readFileSync(path.join(PROJECT_ROOT, 'backend/src/bounds.tsv'), 'utf-8');
const scenarios = new Map();
for (const line of bounds.trim().split('\n')) {
	const [scenario, agents, cost, kind] = line.split('\t');
	if (!scenarios.has(scenario)) {
		const map = scenario.replace(/-even-\d+$/, '.map');
		scenarios.set(scenario, { map, scenario: `scen-even/${scenario}.scen`, levels: [] });
	}
	const level = { agents: Number(agents), lowestCost: Number(cost), reachable: kind === 'optimal' };
	scenarios.get(scenario).levels.push(level);
}
fs.writeFileSync(path.join(STATIC_DEST, 'levels.json'), JSON.stringify([...scenarios.values()]));

console.log(`✅ ${scenarios.size} scenarios copied to ${STATIC_DEST}`);
