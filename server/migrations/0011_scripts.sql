-- Pine scripts synced across a user's devices, and Pine libraries
-- (docs/api-scripts.md).
--
-- `pine_scripts`: one row per (user, script id). The id is chosen by the
-- client (the web app keeps the ids of its localStorage scripts), so creating
-- is a write at version 0 and a migration can be retried without duplicates.
-- `version` starts at 1 and grows by one on every write (clients send it back
-- in `If-Match`). Deleting keeps the row as a tombstone (`deleted_at`, source
-- cleared, next version), so a stale device cannot resurrect a deleted script
-- by writing at version 0, and other devices learn about the deletion from
-- the list.

CREATE TABLE pine_scripts (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    id         text        NOT NULL CHECK (id ~ '^[A-Za-z0-9_-]{1,64}$'),
    name       text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    -- From the declaration statement; 'indicator' when there is none.
    kind       text        NOT NULL CHECK (kind IN ('indicator', 'strategy', 'library')),
    source     text        NOT NULL,
    version    bigint      NOT NULL CHECK (version >= 1),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    PRIMARY KEY (user_id, id)
);

-- A library: `owner/name`, its title. `published` makes every version
-- importable by the other users of this server; the owner can always import
-- their own libraries.
CREATE TABLE pine_libraries (
    owner_id   uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name       text        NOT NULL CHECK (name ~ '^[A-Za-z_][A-Za-z0-9_]{0,63}$'),
    published  boolean     NOT NULL DEFAULT false,
    latest     integer     NOT NULL CHECK (latest >= 1),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, name)
);

-- Library versions are immutable: `import owner/name/3` always means the same
-- source. Publishing a new version adds a row with the next number.
CREATE TABLE pine_library_versions (
    owner_id   uuid        NOT NULL,
    name       text        NOT NULL,
    version    integer     NOT NULL CHECK (version >= 1),
    source     text        NOT NULL,
    -- The script it was published from (informational; may be deleted since).
    script_id  text,
    -- `[{kind, name, signature, doc}]` as compiled at publish time.
    exports    jsonb       NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(exports) = 'array'),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (owner_id, name, version),
    FOREIGN KEY (owner_id, name) REFERENCES pine_libraries (owner_id, name) ON DELETE CASCADE
);

CREATE FUNCTION pine_library_versions_immutable() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'library versions are immutable';
END;
$$;

CREATE TRIGGER pine_library_versions_no_update
    BEFORE UPDATE ON pine_library_versions
    FOR EACH ROW EXECUTE FUNCTION pine_library_versions_immutable();

-- Pine alerts keep the library sources they were created with (`path` ->
-- source), so an alert never changes behind the user's back and keeps
-- working if a library is unpublished later.
ALTER TABLE alerts ADD COLUMN libraries jsonb NOT NULL DEFAULT '{}'
    CHECK (jsonb_typeof(libraries) = 'object');
