-- Community scripts: indicators and strategies published to every user of this
-- server, always with their source (docs/api-scripts.md "Community scripts").
--
-- One row per published script, keyed by its author and the author's script
-- id. It holds its own copy of the source, so editing or deleting the script
-- changes nothing for others until the author publishes again. `version`
-- starts at 1 and only ever grows: charts remember the version they were added
-- with and offer newer ones. Unpublishing keeps the row (its version, title
-- and description) but clears the source.
--
-- The table is new, so nothing here locks existing data.

CREATE TABLE pine_publications (
    id          uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    author_id   uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The author's script it was published from; may be deleted since.
    script_id   text        NOT NULL CHECK (script_id ~ '^[A-Za-z0-9_-]{1,64}$'),
    title       text        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 100),
    description text        NOT NULL DEFAULT '' CHECK (char_length(description) <= 2000),
    kind        text        NOT NULL CHECK (kind IN ('indicator', 'strategy')),
    source      text        NOT NULL,
    version     integer     NOT NULL DEFAULT 1 CHECK (version >= 1),
    published   boolean     NOT NULL DEFAULT true,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (author_id, script_id),
    CHECK (published = (source <> ''))
);

-- The community list, newest first.
CREATE INDEX pine_publications_recent_idx ON pine_publications (updated_at DESC, id)
    WHERE published;
