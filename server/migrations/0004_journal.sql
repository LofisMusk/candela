-- Trading journal entries.
--
-- Attachments (screenshots) are not stored yet: their storage is open
-- decision #4 in docs/roadmap.md.

CREATE TABLE journal_entries (
    id         uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- Optional paper account. Deleting the account keeps the entry; the
    -- server clears `fill_ids` first (fill ids only mean something together
    -- with their account).
    account_id uuid        REFERENCES paper_accounts (id) ON DELETE SET NULL,
    -- `candela_paper::FillId`s of `account_id`; never reused by the engine.
    fill_ids   bigint[]    NOT NULL DEFAULT '{}',
    -- `PROVIDER:TICKER`.
    symbol     text,
    side       text        CHECK (side IN ('long', 'short')),
    title      text        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    -- Markdown.
    notes      text        NOT NULL DEFAULT '',
    tags       text[]      NOT NULL DEFAULT '{}',
    rating     smallint    CHECK (rating BETWEEN 1 AND 5),
    setup      text,
    mistakes   text[]      NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX journal_entries_user_created ON journal_entries (user_id, created_at DESC, id DESC);
CREATE INDEX journal_entries_account ON journal_entries (account_id) WHERE account_id IS NOT NULL;
CREATE INDEX journal_entries_tags ON journal_entries USING gin (tags);
