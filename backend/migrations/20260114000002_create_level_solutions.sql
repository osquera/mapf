-- The best solution of each level, to replay on the site. Others are not kept
CREATE TABLE level_solutions (
    submission_id UUID NOT NULL REFERENCES solver_submissions(id) ON DELETE CASCADE,
    scenario_id VARCHAR(255) NOT NULL,
    num_agents INTEGER NOT NULL,
    -- One line per agent with its moves: up, down, left, right or wait
    moves TEXT NOT NULL,
    PRIMARY KEY (scenario_id, num_agents, submission_id)
);
