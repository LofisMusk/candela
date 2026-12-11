-- Paper trading: accounts and their event logs.
--
-- The event log is the source of truth. The server rebuilds each account with
-- `candela_paper::Engine::restore` from its events; nothing else about the
-- ledger (balance, positions, orders, config) is stored.

CREATE TABLE paper_accounts (
    id         uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Trimmed by the server; unique per user, case-insensitively.
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 64),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX paper_accounts_user_name_key ON paper_accounts (user_id, lower(name));

-- One row per `candela_paper::EventRecord`. `event` is the serialised
-- `candela_paper::Event` (`{"type": "filled", "fill": {...}}`, decimals as
-- strings). `seq` starts at 1 per account and has no gaps.
CREATE TABLE paper_events (
    account_id uuid   NOT NULL REFERENCES paper_accounts (id) ON DELETE CASCADE,
    seq        bigint NOT NULL CHECK (seq > 0),
    -- Event time, UTC ms.
    time       bigint NOT NULL,
    event      jsonb  NOT NULL,
    PRIMARY KEY (account_id, seq)
);

-- Fill history pages (`GET /paper/accounts/{id}/fills`) and journal fill checks.
CREATE INDEX paper_events_fills ON paper_events (account_id, seq)
    WHERE event ->> 'type' = 'filled';
