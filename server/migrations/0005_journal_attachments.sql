-- Journal attachments (screenshots). The bytes live on the local data volume
-- (`$CANDELA_DATA_DIR/attachments/<id>`); this table holds their metadata.
--
-- Files are written to a temporary file and renamed into place before the row
-- commits, and removed after the row is deleted. A crash in between leaves at
-- most an orphan file, which the server's periodic sweep removes.

CREATE TABLE journal_attachments (
    -- Also the file name on disk; never derived from user input.
    id           uuid        PRIMARY KEY,
    entry_id     uuid        NOT NULL REFERENCES journal_entries (id) ON DELETE CASCADE,
    -- Owner; equals the entry's `user_id`. Kept here for quota sums and
    -- isolation checks without a join.
    user_id      uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The uploader's file name, sanitised; only echoed back in responses.
    file_name    text        NOT NULL CHECK (char_length(file_name) BETWEEN 1 AND 255),
    -- Detected from the file's magic bytes, not from the client.
    content_type text        NOT NULL
                             CHECK (content_type IN ('image/png', 'image/jpeg', 'image/webp', 'image/gif')),
    size_bytes   bigint      NOT NULL CHECK (size_bytes > 0),
    sha256       bytea       NOT NULL CHECK (octet_length(sha256) = 32),
    created_at   timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX journal_attachments_entry ON journal_attachments (entry_id, created_at, id);
CREATE INDEX journal_attachments_user ON journal_attachments (user_id);
