-- Databento spend: one row per billable `timeseries.get_range` request.
--
-- Databento bills per byte, against one server-wide key. Before a request the
-- server asks `metadata.get_cost` (free) for the exact price, reserves it here
-- as `pending` (under an advisory lock, so concurrent requests cannot overrun
-- the monthly budget together), then marks the row `ok` or `failed`.
-- Amounts are integer micro-dollars (1 USD = 1 000 000), so sums are exact.
-- A new table: no locking concerns for existing data.
CREATE TABLE databento_requests (
    id               bigserial   PRIMARY KEY,
    created_at       timestamptz NOT NULL DEFAULT now(),
    -- Who opened the chart (or owns the alert) that needed the data.
    user_id          uuid        REFERENCES users (id) ON DELETE SET NULL,
    dataset          text        NOT NULL,
    -- Databento symbol, e.g. `ES.c.0` or `AAPL`.
    symbol           text        NOT NULL,
    -- Requested range `[from_ms, to_ms)`, UTC ms.
    from_ms          bigint      NOT NULL,
    to_ms            bigint      NOT NULL,
    -- `metadata.get_cost` for exactly this request.
    quoted_micros    bigint      NOT NULL CHECK (quoted_micros >= 0),
    -- What counts against the budget: the quote while pending and once
    -- delivered; 0 when Databento answered with an error status (not billed).
    cost_micros      bigint      NOT NULL CHECK (cost_micros >= 0),
    status           text        NOT NULL DEFAULT 'pending'
                                 CHECK (status IN ('pending', 'ok', 'failed')),
    -- Response size (uncompressed DBN, what Databento meters) and records.
    bytes            bigint,
    records          bigint,
    CONSTRAINT databento_requests_ordered CHECK (from_ms < to_ms)
);

-- Month-to-date sums scan by time.
CREATE INDEX databento_requests_created_at_idx ON databento_requests (created_at);
