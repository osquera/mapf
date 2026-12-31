//! The kinds of solvers that authors can choose from when submitting, with the papers
//! that introduced them.

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Method {
    /// Stored with submissions, so never change or remove one
    pub id: &'static str,
    pub name: &'static str,
    pub paper: Paper,
}

#[derive(Debug, Serialize)]
pub struct Paper {
    pub title: &'static str,
    pub authors: &'static str,
    pub year: u16,
    pub url: &'static str,
}

const fn method(
    id: &'static str,
    name: &'static str,
    (authors, year): (&'static str, u16),
    title: &'static str,
    url: &'static str,
) -> Method {
    Method {
        id,
        name,
        paper: Paper {
            title,
            authors,
            year,
            url,
        },
    }
}

pub const METHODS: &[Method] = &[
    method(
        "prioritized",
        "Prioritized planning",
        ("Erdmann and Lozano-Pérez", 1987),
        "On Multiple Moving Objects",
        "https://doi.org/10.1007/BF01840371",
    ),
    method(
        "cooperative-astar",
        "Cooperative A* (CA*, HCA*, WHCA*)",
        ("Silver", 2005),
        "Cooperative Pathfinding",
        "https://doi.org/10.1609/aiide.v1i1.18726",
    ),
    method(
        "od-id",
        "A* with operator decomposition (OD, ID)",
        ("Standley", 2010),
        "Finding Optimal Solutions to Cooperative Pathfinding Problems",
        "https://doi.org/10.1609/aaai.v24i1.7564",
    ),
    method(
        "m-star",
        "M*",
        ("Wagner and Choset", 2011),
        "M*: A Complete Multirobot Path Planning Algorithm with Performance Bounds",
        "https://doi.org/10.1109/IROS.2011.6095022",
    ),
    method(
        "cbs",
        "Conflict-based search (CBS)",
        ("Sharon et al.", 2012),
        "Conflict-Based Search for Optimal Multi-Agent Path Finding",
        "https://doi.org/10.1609/aaai.v26i1.8140",
    ),
    method(
        "icts",
        "Increasing cost tree search (ICTS)",
        ("Sharon et al.", 2013),
        "The Increasing Cost Tree Search for Optimal Multi-Agent Pathfinding",
        "https://doi.org/10.1016/j.artint.2012.11.006",
    ),
    method(
        "ecbs",
        "Bounded-suboptimal CBS (ECBS)",
        ("Barer et al.", 2014),
        "Suboptimal Variants of the Conflict-Based Search Algorithm for the Multi-Agent Pathfinding Problem",
        "https://doi.org/10.1609/socs.v5i1.18315",
    ),
    method(
        "push-and-rotate",
        "Push and Rotate",
        ("de Wilde et al.", 2014),
        "Push and Rotate: a Complete Multi-agent Pathfinding Algorithm",
        "https://doi.org/10.1613/jair.4447",
    ),
    method(
        "sat",
        "Reduction to SAT",
        ("Surynek et al.", 2016),
        "Efficient SAT Approach to Multi-Agent Path Finding Under the Sum of Costs Objective",
        "https://doi.org/10.3233/978-1-61499-672-9-810",
    ),
    method(
        "pbs",
        "Priority-based search (PBS)",
        ("Ma et al.", 2019),
        "Searching with Consistent Prioritization for Multi-Agent Path Finding",
        "https://doi.org/10.1609/aaai.v33i01.33017643",
    ),
    method(
        "pibt",
        "Priority inheritance with backtracking (PIBT)",
        ("Okumura et al.", 2019),
        "Priority Inheritance with Backtracking for Iterative Multi-agent Path Finding",
        "https://doi.org/10.24963/ijcai.2019/76",
    ),
    method(
        "bcp",
        "Branch-and-cut-and-price (BCP)",
        ("Lam et al.", 2019),
        "Branch-and-Cut-and-Price for Multi-Agent Pathfinding",
        "https://doi.org/10.24963/ijcai.2019/179",
    ),
    method(
        "lns",
        "Large neighborhood search (LNS)",
        ("Li et al.", 2021),
        "Anytime Multi-Agent Path Finding via Large Neighborhood Search",
        "https://doi.org/10.24963/ijcai.2021/568",
    ),
    method(
        "lacam",
        "LaCAM",
        ("Okumura", 2023),
        "LaCAM: Search-Based Algorithm for Quick Multi-Agent Pathfinding",
        "https://doi.org/10.1609/aaai.v37i10.26377",
    ),
];

pub fn exists(id: &str) -> bool {
    METHODS.iter().any(|method| method.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn methods_are_distinct() {
        for key in [
            |m: &Method| m.id,
            |m: &Method| m.name,
            |m: &Method| m.paper.url,
        ] {
            let keys: HashSet<_> = METHODS.iter().map(key).collect();
            assert_eq!(keys.len(), METHODS.len());
        }
        assert!(exists("cbs") && !exists("CBS"));
    }
}
