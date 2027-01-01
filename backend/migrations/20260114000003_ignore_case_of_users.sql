-- "Ann" and "ann" are the same user
ALTER TABLE users
    DROP CONSTRAINT users_username_key,
    DROP CONSTRAINT users_email_key;
DROP INDEX idx_users_username;
DROP INDEX idx_users_email;

CREATE UNIQUE INDEX users_username_unique ON users (LOWER(username));
CREATE UNIQUE INDEX users_email_unique ON users (LOWER(email));
