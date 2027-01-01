-- Outcome of the memorisation check (see src/secret.rs). NULL if it wasn't run.
-- Flagged submissions are not ranked until an admin approves them.
ALTER TABLE solver_submissions
    ADD COLUMN review VARCHAR(16) CHECK (review IN ('passed', 'flagged', 'approved')),
    ADD COLUMN review_note TEXT;

-- Sum of the agents' shortest path lengths, ignoring each other
ALTER TABLE verification_results ADD COLUMN lower_bound BIGINT;

-- Runs on secret maps. Never expose these through the API.
CREATE TABLE secret_results (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    submission_id UUID NOT NULL REFERENCES solver_submissions(id) ON DELETE CASCADE,
    twin_map VARCHAR(255) NOT NULL,
    num_agents INTEGER NOT NULL,
    valid BOOLEAN NOT NULL,
    cost BIGINT,
    lower_bound BIGINT,
    instruction_count BIGINT
);

CREATE INDEX idx_secret_results_submission ON secret_results(submission_id);
