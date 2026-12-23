-- Watchlists and chart layouts, synced across a user's devices
-- (docs/api-workspace.md).
--
-- One table for both: they are versioned JSON documents with a name, and only
-- `content` differs. A watchlist is an array of entries (symbols and section
-- headers, in order), a layout an object with the grid and its charts. The
-- client chooses the id. Today's apps use one of each, `default`; more of them
-- need no change here.
--
-- `version` starts at 1 and grows by one on every write (clients send it back
-- in `If-Match`). Deleting keeps the row as a tombstone (`deleted_at`, content
-- cleared, next version), as for `pine_scripts`: devices keep copies and learn
-- about the deletion from the list.
--
-- The table is new, so nothing here locks existing data.

CREATE TABLE workspace_documents (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind       text        NOT NULL,
    id         text        NOT NULL CHECK (id ~ '^[A-Za-z0-9_-]{1,64}$'),
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    version    bigint      NOT NULL CHECK (version >= 1),
    content    jsonb       NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    PRIMARY KEY (user_id, kind, id),
    CONSTRAINT workspace_documents_content CHECK (
        (kind = 'watchlist' AND jsonb_typeof(content) = 'array')
        OR (kind = 'layout' AND jsonb_typeof(content) = 'object')
    )
);
