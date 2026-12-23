-- Indicator templates: named sets of chart indicators, on the user's account
-- (docs/api-templates.md).
--
-- `indicators` is a JSON array as the client wrote it. Scripts are in it with
-- their source, so a template keeps working after its script was deleted.
-- `version` starts at 1 and grows by one on every write (clients send it back
-- in `If-Match`). Deleting removes the row: clients keep no copy of a template
-- that they would have to be told about.
--
-- The table is new, so nothing here locks existing data.

CREATE TABLE indicator_templates (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Chosen by the client, so a create can be retried.
    id         text        NOT NULL CHECK (id ~ '^[A-Za-z0-9_-]{1,64}$'),
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    version    bigint      NOT NULL CHECK (version >= 1),
    indicators jsonb       NOT NULL CHECK (jsonb_typeof(indicators) = 'array'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, id)
);
