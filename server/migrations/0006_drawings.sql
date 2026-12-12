-- Chart drawings, synced across a user's devices (docs/api-drawings.md).
--
-- One document per (user, symbol): the symbol's drawings on the price pane as
-- a JSON array of candela-wasm drawing objects (crates/AGENTS.md, "TypeScript
-- contract: drawings"), stored as the client sent them. `version` starts at 1
-- and grows by one on every write; clients send it back in `If-Match`, so two
-- devices never silently overwrite each other. Clearing a symbol keeps the row
-- (empty array, next version) so versions never go back and a stale device
-- cannot match an old version again.

CREATE TABLE chart_drawings (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Canonical `PROVIDER:TICKER`.
    symbol     text        NOT NULL CHECK (char_length(symbol) BETWEEN 3 AND 100),
    version    bigint      NOT NULL CHECK (version >= 1),
    drawings   jsonb       NOT NULL CHECK (jsonb_typeof(drawings) = 'array'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, symbol)
);
