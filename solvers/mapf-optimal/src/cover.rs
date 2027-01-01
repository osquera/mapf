//! How much a set of conflicts must add to the cost, given what each adds by itself.

use crate::hash::{FastMap, FastSet};

/// Two agents, and how much their paths must get longer together
pub type Edge = (usize, usize, u32);

const MAX_STEPS: usize = 20_000;

/// Smallest total increase that is enough for every edge, or less if that would
/// take too long to find.
pub fn min_increase(mut edges: Vec<Edge>) -> u32 {
    let mut total = 0;
    while let Some(edge) = edges.pop() {
        // Agents that aren't connected can be looked at separately
        let mut agents = FastSet::from_iter([edge.0, edge.1]);
        let mut group = vec![edge];
        while let Some(i) = edges
            .iter()
            .position(|e| agents.contains(&e.0) || agents.contains(&e.1))
        {
            let edge = edges.swap_remove(i);
            agents.extend([edge.0, edge.1]);
            group.push(edge);
        }
        total += increase_of_group(group);
    }
    total
}

fn increase_of_group(mut edges: Vec<Edge>) -> u32 {
    if let [edge] = edges[..] {
        return edge.2;
    }
    edges.sort_by_key(|e| std::cmp::Reverse(e.2));
    let degree = |agent| {
        edges
            .iter()
            .filter(|e| e.0 == agent || e.1 == agent)
            .count()
    };
    let mut agents: Vec<usize> = edges.iter().flat_map(|e| [e.0, e.1]).collect();
    agents.sort_unstable();
    agents.dedup();
    agents.sort_by_key(|&agent| std::cmp::Reverse(degree(agent)));

    let mut search = Search {
        best: edges.iter().map(|e| e.2).sum(),
        edges: &edges,
        agents: &agents,
        increase: FastMap::default(),
        steps: 0,
    };
    let simple = search.at_least();
    search.run(0, 0);
    if search.steps > MAX_STEPS {
        simple
    } else {
        search.best
    }
}

/// Tries every increase for one agent after the other
struct Search<'a> {
    edges: &'a [Edge],
    agents: &'a [usize],
    increase: FastMap<usize, u32>,
    best: u32,
    steps: usize,
}

impl Search<'_> {
    /// What the agents without an increase must add: edges that share no agent
    fn at_least(&self) -> u32 {
        let mut used = FastSet::default();
        let mut sum = 0;
        for &(a, b, weight) in self.edges {
            let taken = |agent| used.contains(&agent) || self.increase.contains_key(&agent);
            if !taken(a) && !taken(b) {
                used.extend([a, b]);
                sum += weight;
            }
        }
        sum
    }

    fn run(&mut self, index: usize, sum: u32) {
        self.steps += 1;
        if self.steps > MAX_STEPS || sum + self.at_least() >= self.best {
            return;
        }
        let Some(&agent) = self.agents.get(index) else {
            self.best = sum;
            return;
        };
        let (mut least, mut most) = (0, 0);
        for &(a, b, weight) in self.edges {
            let other = if a == agent {
                b
            } else if b == agent {
                a
            } else {
                continue;
            };
            most = most.max(weight);
            if let Some(increase) = self.increase.get(&other) {
                least = least.max(weight.saturating_sub(*increase));
            }
        }
        for increase in least..=most {
            self.increase.insert(agent, increase);
            self.run(index + 1, sum + increase);
            if self.steps > MAX_STEPS {
                break;
            }
        }
        self.increase.remove(&agent);
    }
}

#[cfg(test)]
mod tests {
    use super::min_increase;

    #[test]
    fn shares_increases_between_conflicts() {
        assert_eq!(min_increase(vec![]), 0);
        // Agent 1 can take care of both
        assert_eq!(min_increase(vec![(0, 1, 2), (1, 2, 2)]), 2);
        assert_eq!(min_increase(vec![(0, 1, 2), (2, 3, 3)]), 5);
        // A triangle takes one step from two agents
        assert_eq!(min_increase(vec![(0, 1, 1), (1, 2, 1), (0, 2, 1)]), 2);
    }
}
