-- What kind of solver it is according to its author (see src/methods.rs)
ALTER TABLE solver_submissions ADD COLUMN method VARCHAR(32);
