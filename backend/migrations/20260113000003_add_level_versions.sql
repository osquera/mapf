-- Sets of ranked levels (see src/suites.rs) that solvers can be submitted to. The
-- highest one is open for submissions.
CREATE TABLE level_versions (
    version INTEGER PRIMARY KEY,
    released_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO level_versions (version) VALUES (1);

ALTER TABLE solver_submissions
    ADD COLUMN version INTEGER NOT NULL DEFAULT 1 REFERENCES level_versions(version),
    -- Set if we ran a stored solver on new levels
    ADD COLUMN rerun_of UUID REFERENCES solver_submissions(id) ON DELETE SET NULL;

ALTER TABLE solver_submissions ALTER COLUMN version DROP DEFAULT;

CREATE INDEX idx_solver_submissions_version ON solver_submissions(version);
