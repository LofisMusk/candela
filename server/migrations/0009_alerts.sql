-- Alerts: price and Pine alerts evaluated by the server, and their trigger
-- log (docs/api-alerts.md).

-- One alert. `condition` is the tagged JSON of `alerts::AlertCondition`
-- (a price condition, or a Pine script with its inputs and trigger).
-- `revision` grows with every change made through the API; the engine's
-- writes name the revision they were evaluated under, so a task that is
-- still running an older version of the alert cannot write anything.
CREATE TABLE alerts (
    id                uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id           uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name              text        NOT NULL DEFAULT '' CHECK (char_length(name) <= 100),
    symbol            text        NOT NULL CHECK (char_length(symbol) BETWEEN 1 AND 100),
    timeframe         text        NOT NULL CHECK (char_length(timeframe) BETWEEN 1 AND 16),
    condition         jsonb       NOT NULL CHECK (jsonb_typeof(condition) = 'object'),
    frequency         text        NOT NULL
        CHECK (frequency IN ('once', 'once_per_bar', 'once_per_bar_close', 'once_per_minute')),
    message           text        NOT NULL DEFAULT '' CHECK (char_length(message) <= 2000),
    channels          text[]      NOT NULL DEFAULT '{}'
        CHECK (channels <@ ARRAY['ntfy', 'web_push', 'unified_push', 'email']),
    state             text        NOT NULL DEFAULT 'active'
        CHECK (state IN ('active', 'paused', 'triggered', 'expired')),
    -- Why the engine paused the alert (e.g. a runaway Pine script); cleared on resume.
    error             text        CHECK (char_length(error) <= 1000),
    expires_at        timestamptz,
    revision          bigint      NOT NULL DEFAULT 1,
    trigger_count     bigint      NOT NULL DEFAULT 0,
    last_triggered_at timestamptz,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX alerts_user_id_idx ON alerts (user_id, created_at);
-- The engine loads the active alerts at startup.
CREATE INDEX alerts_active_idx ON alerts (created_at) WHERE state = 'active';

-- The trigger log. `delivery` is the push report (`push::Report` as JSON)
-- once the notification was sent; `null` while it is being sent or when the
-- alert has no channels.
CREATE TABLE alert_triggers (
    id        bigint           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    alert_id  uuid             NOT NULL REFERENCES alerts (id) ON DELETE CASCADE,
    user_id   uuid             NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    fired_at  timestamptz      NOT NULL,
    -- Open time (UTC ms) of the bar the alert fired on.
    bar_time  bigint           NOT NULL,
    price     double precision NOT NULL,
    message   text             NOT NULL,
    delivery  jsonb
);

CREATE INDEX alert_triggers_alert_id_idx ON alert_triggers (alert_id, id);
CREATE INDEX alert_triggers_user_id_idx ON alert_triggers (user_id, id);
