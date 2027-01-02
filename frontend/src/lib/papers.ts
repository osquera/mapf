import type { Paper } from '$lib/api';

/** Short reference to a paper, like "Li et al., 2021" */
export function cite({ authors, year }: Paper): string {
	return year ? `${authors}, ${year}` : authors;
}
