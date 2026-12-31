-- Accounts elsewhere that users have proven to be theirs (see src/oauth.rs)
CREATE TABLE linked_accounts (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    provider VARCHAR(16) NOT NULL,
    -- Never changes
    external_id VARCHAR(64) NOT NULL,
    -- What the profile's address ends with
    handle VARCHAR(255) NOT NULL,
    linked_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, provider),
    UNIQUE (provider, external_id)
);

-- What everyone may see about users
CREATE VIEW profiles AS
    SELECT u.id, u.username, github.handle AS github, orcid.handle AS orcid
    FROM users u
    LEFT JOIN linked_accounts github ON github.user_id = u.id AND github.provider = 'github'
    LEFT JOIN linked_accounts orcid ON orcid.user_id = u.id AND orcid.provider = 'orcid';
