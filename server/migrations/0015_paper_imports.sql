-- Paper trading history brought in from files (docs/api-paper.md "Import").
--
-- One row per imported order. It only exists to recognise an order that is
-- imported again: the trade itself is in the account's event log. Deleting the
-- account deletes the rows, so its file can be imported again.
--
-- The table is new, so nothing here locks existing data.

CREATE TABLE paper_imported_orders (
    user_id       uuid   NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- `candela_paper::import::HistoryOrder::key`: the order id of the other
    -- platform with symbol, side and quantity, or the whole row without an id.
    external_id   text   NOT NULL CHECK (char_length(external_id) BETWEEN 1 AND 400),
    account_id    uuid   NOT NULL REFERENCES paper_accounts (id) ON DELETE CASCADE,
    -- The symbol in the file and the one it got here; later files of the same
    -- account keep the pairing.
    source_symbol text   NOT NULL,
    symbol        text   NOT NULL,
    -- `candela_paper::OrderId` in the account.
    order_id      bigint NOT NULL,
    PRIMARY KEY (user_id, external_id)
);

CREATE INDEX paper_imported_orders_account_idx ON paper_imported_orders (account_id);
