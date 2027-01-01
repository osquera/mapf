-- Signing in proves who someone is, either with an email address or with an account
-- elsewhere. Until the sign-in is finished, this is what has been proven. Tokens are
-- only stored as hashes.
CREATE TABLE sign_ins (
    token_hash VARCHAR(64) PRIMARY KEY,
    email VARCHAR(255),
    provider VARCHAR(16),
    external_id VARCHAR(64),
    handle VARCHAR(255),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK ((email IS NULL) <> (provider IS NULL)),
    CHECK ((provider IS NULL) = (external_id IS NULL) AND (provider IS NULL) = (handle IS NULL))
);

CREATE TABLE sessions (
    token_hash VARCHAR(64) PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

-- Users who signed up with GitHub or ORCID have none
ALTER TABLE users ALTER COLUMN email DROP NOT NULL;
