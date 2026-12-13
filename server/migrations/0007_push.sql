-- Push notifications: per-user channel settings, Web Push / UnifiedPush
-- subscriptions and the server's VAPID key pair (docs/api-notifications.md).

-- One row per user, created on first use. `ntfy_topic` is a server-generated
-- secret: anyone who knows it can read the user's notifications on the ntfy
-- server, so it is long and random and the user can rotate it.
CREATE TABLE notification_settings (
    user_id              uuid        PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    ntfy_topic           text        NOT NULL UNIQUE CHECK (ntfy_topic ~ '^[A-Za-z0-9_-]{16,64}$'),
    ntfy_enabled         boolean     NOT NULL DEFAULT true,
    web_push_enabled     boolean     NOT NULL DEFAULT true,
    unified_push_enabled boolean     NOT NULL DEFAULT true,
    -- Opt-in only; never used as an automatic fallback.
    email_enabled        boolean     NOT NULL DEFAULT false,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now()
);

-- A device's push subscription (RFC 8030 endpoint + RFC 8291 keys). An
-- endpoint belongs to one user: registering it again (e.g. after signing in
-- with another account on the same browser) moves it.
CREATE TABLE push_subscriptions (
    id              uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id         uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind            text        NOT NULL CHECK (kind IN ('web_push', 'unified_push')),
    endpoint        text        NOT NULL UNIQUE CHECK (char_length(endpoint) BETWEEN 1 AND 2048),
    -- Uncompressed P-256 point and the 16-byte authentication secret.
    p256dh          bytea       NOT NULL CHECK (length(p256dh) = 65),
    auth            bytea       NOT NULL CHECK (length(auth) = 16),
    -- Optional device name shown in settings.
    label           text        CHECK (char_length(label) <= 100),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    last_success_at timestamptz
);

CREATE INDEX push_subscriptions_user_id_idx ON push_subscriptions (user_id);

-- The VAPID key pair when it is not set in the environment: generated once,
-- the private key encrypted with CANDELA_SECRET_KEY (XChaCha20-Poly1305,
-- associated data `candela/vapid/v1`). At most one row.
CREATE TABLE push_vapid_keys (
    id                     boolean     PRIMARY KEY DEFAULT true CHECK (id),
    public_key             bytea       NOT NULL CHECK (length(public_key) = 65),
    private_key_nonce      bytea       NOT NULL,
    private_key_ciphertext bytea       NOT NULL,
    created_at             timestamptz NOT NULL DEFAULT now()
);
