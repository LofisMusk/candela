-- Accounts, login sessions (rotating refresh tokens) and one-time email tokens.

CREATE TABLE users (
    id                uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    -- Stored trimmed and lower-cased by the server.
    email             text        NOT NULL,
    -- Stored as typed; uniqueness is case-insensitive.
    username          text        NOT NULL,
    -- argon2id PHC string.
    password_hash     text        NOT NULL,
    email_verified_at timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT users_email_lowercase CHECK (email = lower(email))
);

CREATE UNIQUE INDEX users_email_key ON users (email);
CREATE UNIQUE INDEX users_username_key ON users (lower(username));

-- One row per login (device). The refresh token is `<id>.<secret>`; only the
-- SHA-256 of the secret is stored. Each refresh rotates the secret and keeps
-- the previous hash so that a replayed old token revokes the whole session.
CREATE TABLE sessions (
    id                  uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id             uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash          bytea       NOT NULL,
    previous_token_hash bytea,
    user_agent          text,
    created_at          timestamptz NOT NULL DEFAULT now(),
    last_used_at        timestamptz NOT NULL DEFAULT now(),
    expires_at          timestamptz NOT NULL,
    revoked_at          timestamptz
);

CREATE INDEX sessions_user_id_idx ON sessions (user_id);

-- One-time tokens sent by email. The token is `<id>.<secret>`; only the
-- SHA-256 of the secret is stored.
CREATE TABLE email_tokens (
    id         uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    purpose    text        NOT NULL CHECK (purpose IN ('verify_email', 'reset_password')),
    token_hash bytea       NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    used_at    timestamptz
);

CREATE INDEX email_tokens_user_purpose_idx ON email_tokens (user_id, purpose);
