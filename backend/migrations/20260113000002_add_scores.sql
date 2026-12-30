-- Scores of a solved level, see src/scoring.rs. All 0-100, and 0 if not solved
ALTER TABLE verification_results
    ADD COLUMN score DOUBLE PRECISION NOT NULL DEFAULT 0,
    ADD COLUMN cost_score DOUBLE PRECISION NOT NULL DEFAULT 0,
    ADD COLUMN speed_score DOUBLE PRECISION NOT NULL DEFAULT 0,
    -- NULL if the best possible cost isn't known
    ADD COLUMN optimal BOOLEAN;
