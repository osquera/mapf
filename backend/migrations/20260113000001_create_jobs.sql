-- A submission runs a solver on every level of a suite (see src/suites.rs)
ALTER TABLE solver_submissions
    ADD COLUMN suite VARCHAR(32) NOT NULL DEFAULT 'all',
    -- Cleared once all jobs are done
    ADD COLUMN wasm BYTEA,
    -- Submissions are ranked once this is set
    ADD COLUMN completed_at TIMESTAMPTZ;

CREATE UNIQUE INDEX idx_verification_results_level
    ON verification_results(map_name, scenario_id, num_agents, submission_id);

-- Queue of solver runs. The web server inserts jobs; worker processes run them.
CREATE TABLE jobs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    -- NULL for anonymous verify requests, which are never ranked
    submission_id UUID REFERENCES solver_submissions(id) ON DELETE CASCADE,
    -- Only for verify requests; submissions store it once for all their jobs
    wasm BYTEA,
    request TEXT NOT NULL,
    status VARCHAR(16) NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'done')),
    attempts INTEGER NOT NULL DEFAULT 0,
    result TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    heartbeat_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ
);

CREATE INDEX idx_jobs_pending ON jobs(created_at) WHERE status <> 'done';
CREATE INDEX idx_jobs_finished ON jobs(finished_at) WHERE status = 'done';
CREATE INDEX idx_jobs_submission ON jobs(submission_id);
