# Paper trading and journal API (client contract)

Paper accounts live on the server: orders fill there, against the same market data the chart shows, whether or not an app is open. REST endpoints are under `/api/v1`, need `Authorization: Bearer <access token>` and are described in the OpenAPI document (`GET /api/v1/openapi.json`, tags `paper` and `journal`; schema names start with `Paper` / `Journal`). Errors are problem documents as in [api-auth.md](api-auth.md#errors).

The engine behind it is `crates/paper`; its fill, margin and liquidation rules are in that crate's docs and summarised in [roadmap.md](roadmap.md#decided) ("Paper: …").

## Conventions

- **Decimals are strings** in every response: `"10000"`, `"97.25"`, `"0.001"`. They are exact (no float rounding); show them with the precision you like. Requests accept strings (recommended) or JSON numbers.
- Times are UTC milliseconds.
- Prices you send are rounded to the instrument's tick size (`90.004` → `90.00` for a 0.01 tick).
- Order and fill ids are small integers, **per account**, and never reused (not even after a reset). A journal entry references a fill as `(account_id, fill id)`.
- Every symbol is assumed to be quoted in the account currency (no FX conversion yet). Contract multipliers are 1 for now (the gateway has no multiplier data).

Error codes added for these endpoints: `name_taken` (409), `limit_reached` (422, 20 accounts per user; see `detail`), `insufficient_funds` (422, withdrawal above the balance or the free margin), `order_rejected` (422, see `detail`, e.g. a reduce-only order without a position, or not enough margin for the order: checked at its limit or stop price, or at the last trade for a market order). Engine validation errors are `validation_failed` with these `field`s: `config`, `config.currency`, `quantity`, `price`, `amount`, `bracket`, `order` (the change does not apply to this order type), `symbol`, `tag`, `note`, `orders`, `name`. Unknown or foreign accounts and orders are `not_found`; unknown symbols `unknown_symbol` (404).

## Accounts

| Request | Success |
|---|---|
| `GET /paper/accounts` | `200 [PaperAccount]`, oldest first |
| `POST /paper/accounts` `{ name, config }` | `201 PaperAccount` |
| `GET /paper/accounts/{id}` | `200 PaperAccount` |
| `PATCH /paper/accounts/{id}` `{ name?, config? }` | `200 PaperAccount` |
| `DELETE /paper/accounts/{id}` | `204` (history deleted; journal entries kept without the account and fill references) |
| `POST /paper/accounts/{id}/reset` `{ starting_balance? }` or no body | `200 PaperAccount` |
| `POST /paper/accounts/{id}/deposit` `{ amount, note? }` | `200 PaperAccount` |
| `POST /paper/accounts/{id}/withdraw` `{ amount, note? }` | `200 PaperAccount` |

```json
{
  "id": "0b8e…", "name": "Swing", "created_at": 1765400000000,
  "config": {
    "currency": "USD", "starting_balance": "10000",
    "commission": { "per_order": "1", "per_unit": "0", "percent": "0.1", "minimum": "0", "maximum": "10" },
    "leverage": "1", "maintenance_margin": "0.5", "allow_short": true,
    "slippage": { "type": "ticks", "ticks": 1 }
  },
  "summary": {
    "currency": "USD", "balance": "10015", "unrealized_pnl": "20.00", "equity": "10035.00",
    "margin_used": "220.00", "maintenance_margin": "110.000", "free_margin": "9815.00", "margin_level": "45.6136…",
    "stats": { "realized_pnl": "15", "commission": "0", "net_deposits": "0", "fills": 3, "liquidations": 0 }
  },
  "positions": [ { "position": { "symbol": "BINANCE:BTCUSDT", "quantity": "2", "average_price": "100.00", "opened_at": 1765400001000 },
                   "mark_price": "110.00", "unrealized_pnl": "20.00", "notional": "220.00", "margin": "220.00" } ],
  "orders": [ /* PaperOrder, see below */ ]
}
```

- `name`: 1–64 characters, unique per user (case-insensitive).
- `config` on create needs `currency` (1–10 characters `A-Z0-9`) and `starting_balance`; everything else has the defaults shown in the OpenAPI schema (`PaperAccountConfig`): no commission, leverage 1, maintenance 0.5, shorts allowed, no slippage, full fills. `volume_limit` (`"0.5"`) turns on partial fills.
- `PATCH config` replaces the whole configuration. It applies to the next fills and prices; the balance only changes with a reset (`starting_balance` is what a reset without a body uses).
- Reset drops every position and order without closing fills (nothing is realised) and sets the balance.
- `summary.margin_level` is `null` without positions. `mark_price` is the last trade the server saw; right after a server restart it is the average price until the next trade.
- Liquidation: when `equity <= maintenance_margin`, every order is cancelled and every position closed (`liquidated` event, fills with `"liquidation": true`).

## Orders and positions

| Request | Success |
|---|---|
| `GET /paper/accounts/{id}/orders` | `200 [PaperOrder]`: open orders. Filled and cancelled ones are in the event log |
| `POST /paper/accounts/{id}/orders` `PaperPlaceOrder` (a `PaperOrderRequest`, optionally with `journal`) | `201 PaperOrder` |
| `POST /paper/accounts/{id}/oco` `{ orders: [PaperOrderRequest, PaperOrderRequest] }` | `201 [PaperOrder, PaperOrder]` |
| `PATCH /paper/accounts/{id}/orders/{order_id}` `{ quantity?, limit_price?, stop_price? }` | `200 PaperOrder` |
| `DELETE /paper/accounts/{id}/orders/{order_id}` | `204` |
| `GET /paper/accounts/{id}/positions` | `200 [PaperPosition]` |
| `POST /paper/accounts/{id}/positions/{symbol}/close` | `201 PaperOrder` (a reduce-only market order), `404` when flat |

```json
{ "symbol": "BINANCE:BTCUSDT", "side": "buy", "quantity": "0.5",
  "kind": { "type": "limit", "limit_price": "60000" },
  "time_in_force": "gtc", "reduce_only": false,
  "bracket": { "take_profit": "66000", "stop_loss": "58000" }, "tag": "breakout" }
```

- `kind`: `{"type":"market"}`, `{"type":"limit","limit_price"}`, `{"type":"stop","stop_price"}`, `{"type":"stop_limit","stop_price","limit_price"}`.
- **Fills happen on the server**, from real trades of the symbol (as the user sees it: their Alpaca keys, else the Yahoo fallback, like the chart). A market order is accepted first and fills at the next trade, so the `201` response shows it unfilled; the fill arrives over the WebSocket (or the next `GET`). With no trades (market closed), market orders wait for the open.
- A limit fills at its price, or at the trade price when the market jumps through it; stops fill at the trade price plus slippage.
- `bracket`: take-profit (limit) and stop-loss (stop) legs, reduce-only and OCO-linked, created when the entry fills (orders with `parent` and `leg`). Cancelling a partly filled entry keeps its legs.
- OCO: a fill of one order reduces the other by the same quantity (`oco_group` = id of the first). Orders that are `reduce_only` are cancelled (`position_closed`) once the position is flat.
- `time_in_force: "day"` orders expire at the end of the instrument's regular session (an order placed while the market is closed is valid for the next session); 24×7 instruments use midnight in the instrument's timezone. The server checks every 15 s; the expiry event carries the session-end time.
- **Margin is checked when the order is placed**, with the rule that applies at the fill (see `crates/paper` "Margin and liquidation"): an order that opens, grows or flips a position is refused with `422 order_rejected` (`detail`: "not enough margin: the order needs … of margin, the account would have … of equity") when a fill of all of it would leave equity below the margin of every position. It is valued at its limit or stop price, a market order at the last trade the server saw. Reduce-only orders, and symbols the account has no price for yet (the first order after a restart), are not checked then; the fill still is, and such an order is cancelled with `insufficient_margin`. OCO pairs check both orders.
- `journal: { title?, notes }` makes a journal entry of the trade when the order is accepted: `account_id`, `symbol`, `side` (`buy` → `long`, `sell` → `short`; the other way round for reduce-only orders), `title` (default `Buy 0.5 BTCUSDT`) and `notes` (Markdown). The server then adds every fill of the order, and of the take profit and stop loss it places, to the entry's `fill_ids` as they happen (at most 100), whether or not an app is open. Invalid notes are `validation_failed` (`journal.title`, `journal.notes`) and nothing is placed. Not on `oco`.
- `PATCH` quantity is the new total and must exceed what has filled; `limit_price` only for limit/stop-limit, `stop_price` only for stop/stop-limit (not after a stop-limit triggered): otherwise `validation_failed` (`field: "order"`).

## History

| Request | Success |
|---|---|
| `GET /paper/accounts/{id}/fills?before&limit` | `200 { fills: [{ seq, time, fill }], next_before? }` |
| `GET /paper/accounts/{id}/events?before&limit` | `200 { events: [PaperEventRecord], next_before? }` |

Newest first, `limit` default 100, max 500. Pass `next_before` as `before` for the next (older) page; it is absent on the last page. Fills survive resets. Fills with `"imported": true` came from a file ([Import](#import)); the field is absent otherwise.

The event log is the account's complete history (the server rebuilds accounts from it). Every record is `{ seq, time, event }` with `event.type` one of: `account_opened`, `config_changed`, `account_reset`, `balance_adjusted` (`amount` negative for withdrawals), `symbol_registered`, `order_accepted` (`order`), `order_modified`, `order_triggered`, `order_cancelled` (`reason`: `user`, `oco`, `expired`, `insufficient_margin`, `shorting_disabled`, `position_closed`, `liquidation`), `filled` (`fill`), `liquidated`. An order history UI folds `order_accepted` … `order_cancelled`/`filled` by `order_id`.

## Import

Trades and symbols a user exported from TradingView themselves, as files. The server reads what it is sent and never contacts the other platform. Tag `imports` in the OpenAPI document. Pine scripts need no endpoint: see [api-scripts.md](api-scripts.md#importing-files-web-app).

| Request | Success |
|---|---|
| `POST /imports/watchlist` `{ content }` | `200 WatchlistImport`; changes nothing, the client puts the entries into its list |
| `POST /imports/paper/preview` `PaperImportRequest` | `200 PaperImportReport`; changes nothing |
| `POST /imports/paper` `PaperImportRequest` | `200 { report, account }`; `account` is the `PaperAccount` with the trades, `null` when nothing was imported |

Unusable content is `422` (`field: "content"`), a file over the limit `413 too_large`, an account name in use `409 name_taken`. A bad line never fails the request: it is in `skipped` as `{ line, text, reason }` (`text` is untrusted, show it as text).

### Watchlist

`EXCHANGE:TICKER` entries separated by commas, semicolons or line breaks, `###Title` for sections; at most 1 MiB and 2000 entries. `entries` keeps the order: `{ type: "section", title }` or `{ type: "symbol", line, source, symbol, substitute }`. `duplicates` counts repeated symbols. `substitute: true` means the exchange has no provider here and another source of the same pair is used (`COINBASE:BTCUSD` → `YAHOO:BTC-USD`, until there is a Coinbase provider). Symbols are mapped by rules (`server/src/imports/symbols.rs`); the server does not ask a provider whether each exists.

### Paper trading history

`PaperImportRequest` is `{ content, timezone, name?, starting_balance? }`: the CSV text, the IANA zone its times are in, and the name and balance (default `"100000"`) of a new account. The file's times carry no zone, so the user has to choose it. At most 5 MiB and 20 000 rows.

**Format.** The *order history* export. Columns are found by name in any order: `Symbol`, `Side`, `Quantity`/`Qty`, `Fill price`, `Closing time` and `Status` matter most; `Type`, `Commission`, `Placing time`, `Order ID`, `Leverage` and `Margin` are used when present. Comma, semicolon or tab, both decimal styles, ISO and day/month dates. What had to be assumed (decimal comma, month first) is in `warnings`. The balance history, positions and journal exports are recognised and refused with a hint.

**How sure this is.** TradingView documents the export but not its columns. The layout comes from exports in public repositories (2023 to mid-2026) and was not confirmed against an export of our own. Whether column names are translated in other languages is unknown; only the English ones are read.

**What happens** (`report.target`):

- `new_account`: the usual case. The filled orders become an account of their own, opened at the first order, with the file's currency and highest leverage. Accounts in use are never touched.
- `existing_account`: the file continues an earlier import (it contains some of its orders, the account has only imported trades, the new orders are later). The new ones are added there.
- `nothing`: everything was imported before, or there is no filled order.
- `conflict`: some orders are in an account that was traded in or reset since, or lie in between. `conflict` says what to do; nothing is imported.

**Rules.**

- Trades keep the time, price, quantity and commission of the file (no commission = 0). No slippage, margin check or liquidation is applied. Their fills have `"imported": true`, in the history and in the event log.
- Importing twice adds nothing, also when two requests run at once. An order is recognised by its id, symbol, side and quantity, or by its whole row when the file has no ids. Deleting the account forgets its orders.
- Cancelled, rejected and working orders are only counted (`not_executed`).
- A line that closes a position opened before the file starts is skipped; so is one with a time in the future (check the zone).
- Open positions stay open and get live prices. In a symbol without live prices the open position is left out, its closed trades stay.
- Unknown symbols keep the name from the file. Two symbols of the file never share a substitute, so their positions do not net out.
- Futures use the contract value (`multiplier`) from a table, else the one implied by the file's margin and leverage (`multiplier_from_file`). The latter also converts symbols quoted in another currency, at one rate; `warnings` says so.
- `realized_pnl`, `commission`, `balance_before`/`balance_after` are of the orders in this import.

After an import into an existing account, connected clients get the `account` push but no `account_events`: reload the history.

## Real-time updates (WebSocket)

The market WebSocket (`/api/v1/ws`, see [api-market.md](api-market.md#real-time-websocket-apiv1ws)) also carries paper account updates. After `auth`:

```json
→ { "op": "account_subscribe", "id": 1, "account": "0b8e…" }
← { "type": "account_subscribed", "id": 1, "account": "0b8e…" }
← { "type": "account", "account": { /* PaperAccount */ } }
```

Then, for as long as the socket lives:

- `{ "type": "account_events", "account": "…", "events": [PaperEventRecord, …] }` whenever events are appended (order accepted, fill, cancel, deposit, …), oldest first; always followed by
- `{ "type": "account", "account": PaperAccount }`: the full new state. While prices move without events, the state is also sent, at most once per second.
- `{ "type": "account_deleted", "account": "…" }`: the subscription is gone.
- `→ { "op": "account_unsubscribe", "id": 2, "account": "…" }` → `account_unsubscribed`, or `error` `not_subscribed`.

Errors carry the account: `{ "type": "error", "id": 1, "code": "not_found", "message": "…", "account": "…" }` (unknown or foreign accounts). On `lagged` (a slow connection dropped updates) the server re-sends every subscribed account's state; reload events with `GET …/events` if the UI shows them. Account subscriptions do not count against the 100-symbol limit. Each user has at most 20 accounts.

## Journal

| Request | Success |
|---|---|
| `GET /journal/entries?account_id&symbol&tag&from&to&limit&offset` | `200 { entries: [JournalEntry], total }`, newest first |
| `POST /journal/entries` `JournalEntryInput` | `201 JournalEntry` |
| `GET /journal/entries/{id}` | `200 JournalEntry` |
| `PUT /journal/entries/{id}` `JournalEntryInput` | `200 JournalEntry` (full replacement) |
| `DELETE /journal/entries/{id}` | `204` |

```json
{ "id": "…", "account_id": "0b8e…", "fill_ids": [1, 2], "symbol": "BINANCE:BTCUSDT", "side": "long",
  "title": "Breakout retest", "notes": "## Plan\n…", "tags": ["breakout", "btc"], "rating": 4,
  "setup": "Bull flag", "mistakes": ["Moved stop"], "created_at": 1765400000000, "updated_at": 1765400000000 }
```

- Only `title` (1–200 characters) is required. `notes` is Markdown (up to 50 000 characters); render it on the client.
- `fill_ids` need an `account_id` of yours and must exist in it (`validation_failed` lists the unknown ones). Without `symbol`/`side`, they default to the first referenced fill's symbol and to the direction of the position that fill trades, not the fill's own buy/sell: a fill that leaves a position takes that position's side (open, add, reduce, or the new side after a flip), and a fill that closes the position completely takes the side it closed. So a sell that closes a long is `long`, a buy that covers a short is `short`.
- `tags`: up to 20, 1–40 characters, stored lower-case, duplicates dropped. `mistakes`: up to 20 labels, kept as typed. `setup`: up to 100 characters. `rating`: 1–5.
- Filters: `account_id`, `symbol`, `tag` (case-insensitive), `from`/`to` on `created_at` (`[from, to)`). `limit` default 50, max 200; `offset` max 100 000; `total` counts all matches.
- An entry written with an order (`journal` of `POST …/orders`) also holds the ids of that order and its bracket legs (not in the API); their fills join `fill_ids` by themselves. Fills of other orders, such as closing the position by hand, do not; add them with `PUT`.
- Deleting a paper account keeps its entries but clears `account_id` and `fill_ids`.
- Every `JournalEntry` has `attachments: [JournalAttachment]` (oldest first; `[]` for a new entry). `PUT` does not touch them. Deleting an entry deletes its attachments.

### Attachments

Screenshots and other images attached to an entry. Only PNG, JPEG, WebP and GIF are accepted; the server detects the type from the file's bytes and ignores the client's `Content-Type` and file name extension (SVG is refused).

| Request | Success |
|---|---|
| `POST /journal/entries/{id}/attachments` `multipart/form-data` with a part `file` | `201 JournalAttachment` |
| `GET /journal/entries/{id}/attachments` | `200 [JournalAttachment]`, oldest first |
| `GET /journal/entries/{id}/attachments/{attachment_id}[?download=true]` | `200` the image bytes |
| `DELETE /journal/entries/{id}/attachments/{attachment_id}` | `204` |
| `GET /journal/attachments/usage` | `200 JournalAttachmentUsage` |

```json
{ "id": "…", "entry_id": "…", "file_name": "btc-breakout.png", "content_type": "image/png",
  "size": 182044, "sha256": "9f86d0…", "created_at": 1765400000000 }
```

```json
{ "used_bytes": 182044, "quota_bytes": 1073741824, "max_file_bytes": 10485760, "max_per_entry": 20,
  "content_types": ["image/png", "image/jpeg", "image/webp", "image/gif"] }
```

- Upload one file per request (`FormData` with `file`); other parts are ignored. `file_name` is the uploaded name without any directory part (display only). `content_type` is the detected type.
- Errors: `unsupported_type` (415, not an accepted image), `too_large` (413, over `max_file_bytes`), `quota_exceeded` (422, the user's total would exceed `quota_bytes`), `limit_reached` (422, 20 per entry), `validation_failed` (422, no `file` part or an empty file), `bad_request` (400, not multipart), `not_found` (404, unknown or someone else's entry). The problem's `detail` names the limit. Read the limits from `GET /journal/attachments/usage` to check before uploading.
- Download needs the `Authorization` header like every request, so an `<img src>` cannot point at it directly: fetch it and show a blob URL (`URL.createObjectURL`). The response has the stored `Content-Type`, `Content-Length`, `Content-Disposition` (`inline`, or `attachment` with `?download=true`; the original name in `filename*`), `X-Content-Type-Options: nosniff`, `Cache-Control: private, max-age=31536000, immutable` and `ETag: "<sha256>"`. An attachment's bytes never change, so caching by id is safe; `If-None-Match` gets `304`.
- An attachment belongs to its entry: the same id under another entry's path is `404`.
