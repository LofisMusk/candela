-- Drawing templates: named styles for one kind of drawing, on the user's account
-- (docs/api-templates.md).
--
-- `settings` is a JSON object `{ style, position? }` as the client wrote it.
-- `version` starts at 1 and grows by one on every write (clients send it back
-- in `If-Match`). Deleting removes the row, as for indicator templates.
--
-- The table is new, so nothing here locks existing data.

CREATE TABLE drawing_templates (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Chosen by the client, so a create can be retried.
    id         text        NOT NULL CHECK (id ~ '^[A-Za-z0-9_-]{1,64}$'),
    -- The kind of drawing it is for. Not a fixed list: apps may be newer.
    kind       text        NOT NULL CHECK (kind ~ '^[a-z0-9_]{1,64}$'),
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    version    bigint      NOT NULL CHECK (version >= 1),
    settings   jsonb       NOT NULL CHECK (jsonb_typeof(settings) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, id)
);
