-- Market gateway: users' provider credentials and the shared bar cache.

-- One key pair per user and provider. The secret material (key id + secret)
-- is a JSON document encrypted with XChaCha20-Poly1305 under
-- CANDELA_SECRET_KEY; the associated data binds it to (user_id, provider), so
-- a ciphertext copied to another row does not decrypt.
CREATE TABLE provider_credentials (
    user_id     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Provider id as used in symbols, e.g. `ALPACA`.
    provider    text        NOT NULL CHECK (provider IN ('ALPACA', 'BINANCE', 'COINBASE')),
    -- Alpaca key type: decides the trading API host used for asset metadata.
    environment text        NOT NULL DEFAULT 'live' CHECK (environment IN ('live', 'paper')),
    -- 24-byte random nonce.
    nonce       bytea       NOT NULL,
    ciphertext  bytea       NOT NULL,
    -- Masked key id shown to the user (e.g. `PKAB…7Q2X`). Never the secret.
    key_hint    text        NOT NULL,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, provider)
);

-- Closed bars fetched from providers, shared by all users who may read the
-- source. `symbol` is the provider symbol the data came from
-- (`PROVIDER:TICKER`), `timeframe` uses Pine notation (`1`, `60`, `1D`).
-- Forming bars are never stored.
CREATE TABLE bars_cache (
    symbol    text             NOT NULL,
    timeframe text             NOT NULL,
    -- Bar open time, UTC milliseconds.
    time      bigint           NOT NULL,
    open      double precision NOT NULL,
    high      double precision NOT NULL,
    low       double precision NOT NULL,
    close     double precision NOT NULL,
    volume    double precision NOT NULL,
    PRIMARY KEY (symbol, timeframe, time)
);

-- Time ranges `[from_ms, to_ms)` for which `bars_cache` holds every bar the
-- provider has. Bars can legitimately be missing (holidays, no trades), so the
-- cache needs this to tell "no bar" from "not fetched yet". Ranges of one
-- (symbol, timeframe) never overlap or touch; the server merges them.
CREATE TABLE bars_cache_ranges (
    symbol     text        NOT NULL,
    timeframe  text        NOT NULL,
    from_ms    bigint      NOT NULL,
    to_ms      bigint      NOT NULL,
    fetched_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (symbol, timeframe, from_ms),
    CONSTRAINT bars_cache_ranges_ordered CHECK (from_ms < to_ms)
);
