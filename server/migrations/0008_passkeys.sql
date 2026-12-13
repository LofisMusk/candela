-- Passkeys (WebAuthn credentials) and passwordless accounts.
--
-- A user signs in with a password, a passkey or both. Accounts created with a
-- passkey have no password until they set one through the reset-password email.

ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;

CREATE TABLE passkeys (
    id            uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id       uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The authenticator's credential ID (raw bytes); unique across all accounts.
    credential_id bytea       NOT NULL,
    -- webauthn-rs `Passkey` (public key, signature counter, backup flags) as JSON.
    passkey       jsonb       NOT NULL,
    name          text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 64),
    created_at    timestamptz NOT NULL DEFAULT now(),
    last_used_at  timestamptz
);

CREATE UNIQUE INDEX passkeys_credential_id_key ON passkeys (credential_id);
CREATE INDEX passkeys_user_id_idx ON passkeys (user_id);
