-- Paper orders whose fills belong to a journal entry: the order a note was
-- written on (`journal` of POST …/orders) and the bracket legs it creates. The
-- server appends each of their fills to `fill_ids`. Like `fill_ids`, the ids
-- only mean something with `account_id`, so deleting the account clears both.
ALTER TABLE journal_entries ADD COLUMN order_ids bigint[] NOT NULL DEFAULT '{}';
