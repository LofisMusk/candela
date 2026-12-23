# Drawings sync API (client contract)

Chart drawings follow a user across devices. The server keeps **one document per (user, symbol)**: the symbol's drawings on the price pane as a JSON array of candela-wasm drawing objects (the `DrawingJson` format in [crates/AGENTS.md](../crates/AGENTS.md#typescript-contract-drawings)). Drawings are shared by every timeframe and layout of the symbol, as in the chart engine. REST endpoints are under `/api/v1`, need `Authorization: Bearer <access token>` and are in the OpenAPI document (tag `drawings`). Errors are problem documents as in [api-auth.md](api-auth.md#errors).

The server never interprets a drawing beyond a structural check; the chart engine stays the authority on what a drawing means.

## Endpoints

| Request | Success |
|---|---|
| `GET /drawings` | `200 { symbols: [{ symbol, version, count, updated_at }] }`, sorted by symbol; cleared symbols stay listed with `count: 0` |
| `GET /drawings/{symbol}` (optional `If-None-Match`) | `200 SymbolDrawings` + `ETag`, or `304` if the version in `If-None-Match` is current |
| `PUT /drawings/{symbol}` `{ drawings: [...] }` + `If-Match` | `200 SymbolDrawings` + `ETag` (the new version) |
| `DELETE /drawings/{symbol}` + `If-Match` | `200 SymbolDrawings` (empty, new version) + `ETag` |

```json
{
  "symbol": "BINANCE:BTCUSDT",
  "version": 7,
  "updated_at": 1765173600123,
  "drawings": [
    { "version": 1, "id": "a1b2c3d4-1", "kind": "trend_line",
      "points": [{ "time": 1765152000000, "price": 101.5 }, { "time": 1765173600000, "price": 104 }],
      "style": { "lineStyle": "dashed" }, "locked": false, "visible": true }
  ]
}
```

- `{symbol}` is `PROVIDER:TICKER`; URL-encode it (`encodeURIComponent`). The provider is case-insensitive and the response carries the canonical form (`binance:BTCUSDT` → `BINANCE:BTCUSDT`). Not `PROVIDER:TICKER` → `422 validation_failed` (`field: "symbol"`).
- A symbol that never had drawings is the empty document at **version 0** (`updated_at: null`); `GET` returns it with `200`, never `404`.
- Drawings come back as JSON values, not byte-for-byte: key order and number formatting may change (`100.0` may come back as `100`). Compare drawings with a deep equality, never as strings.

## Versions and conflicts

Every successful `PUT` or `DELETE` increases the version by exactly one (a `DELETE` keeps the row, so versions never go back and an old version can never match again). The `ETag` header is the version in quotes: `"7"`.

- `PUT` and `DELETE` **must** send `If-Match: "<version>"`, the version the client's copy is based on (`"0"` for a symbol it never saw drawings for). No `If-Match` → `428 precondition_required`. Anything else than one quoted version (`*`, a list, a weak tag) → `422 validation_failed` (`field: "If-Match"`).
- If the stored version differs → **`412 version_conflict`**, nothing is written, and the response's `ETag` is the current version. The client fetches the document, merges (see below) and retries with the new version. Concurrent writes on the same version: exactly one wins.
- `PUT []` or `DELETE` on a symbol at version 0 stores nothing and returns version 0.

Error codes added for these endpoints: `version_conflict` (412) and `precondition_required` (428).

## Drawing kinds

The kinds the engine and this server know (format version 1). The engine's table is `crates/chart/src/drawings/kinds.rs`, the server's is `KINDS` in `server/src/drawings.rs`; a test in `candela-wasm` fails when they, or the web app's list, differ.

| Points | Kinds |
|---|---|
| 1 | `horizontal_line`, `horizontal_ray`, `vertical_line`, `cross_line`, `text`, `price_label`, `note`, `arrow_up`, `arrow_down` |
| 2 | `trend_line`, `ray`, `extended_line`, `arrow_line`, `info_line`, `trend_angle`, `regression_trend` (a time range), `fib_retracement`, `fib_time_zones`, `fib_fan`, `fib_circles`, `gann_box`, `gann_fan`, `rectangle`, `ellipse` (box corners), `circle` (centre, point on it), `callout` (target, box), `date_range`, `price_range`, `date_price_range` |
| 3 | `parallel_channel`, `flat_channel`, `pitchfork`, `schiff_pitchfork`, `modified_schiff_pitchfork`, `inside_pitchfork`, `fib_extension`, `fib_channel`, `triangle`, `rotated_rectangle`, `arc`, `curve` (both: start, end, point it goes through), `long_position`, `short_position` (entry at the left, target and stop at the right end) |
| 4 | `abcd`, `triangle_pattern`, `elliott_correction` |
| 5 | `xabcd` |
| 6 | `elliott_impulse` |
| 7 | `head_shoulders`, `three_drives` |
| 2 to 64 | `path`, `polyline`, `brush`, `highlighter` |

No kind has more than 64 points: a server from before a kind existed stores up to 64 points of an unknown kind, so apps can be newer than the server. New kinds must keep this limit.

`long_position` and `short_position` also have `position: { accountSize, risk, riskUnit: "percent" | "amount" }` (absent = 10 000, 1, `"percent"`). It only sizes the drawing; nothing reads it to place an order. The server keeps it without checking it.

## Validation and limits

Each drawing must be a JSON object with a string `id` (1–128 characters, no control characters, unique within the symbol) and, if present, a positive integer `version`. For format version 1 (or no `version`) it also needs a string `kind`; for the known kinds ([list](#drawing-kinds)) `points` must have the kind's number of points, each with an integer `time` (UTC ms) and a numeric `price`; `style` must be an object and `locked`/`visible` booleans when present. Other fields are kept.

**Forward compatibility:** drawings with a newer `version`, and version-1 drawings of a kind this server does not know (at most 64 points), are stored after the `id` check only, so an older server never loses what a newer app wrote. The engine's `setDrawings` skips such entries; keep their raw JSON and send them back unchanged.

Invalid drawings → `422 validation_failed`, one entry per bad drawing (up to 20) with `field: "drawings"` and a message starting `drawing <index>: `. Nothing is stored.

| Limit | Error |
|---|---|
| 1000 drawings per symbol | `422 limit_reached` |
| 512 KiB per symbol (the `drawings` array as compact JSON) | `413 too_large` |
| Drawings on 2000 symbols per user (cleared symbols do not count) | `422 limit_reached` |

## Real-time: WebSocket

On the market WebSocket ([api-market.md](api-market.md#real-time-websocket-apiv1ws)), after `ready`:

| Client → server | Server → client |
|---|---|
| `{"op":"drawings_subscribe","id":1}` | `{"type":"drawings_subscribed","id":1}` |
| `{"op":"drawings_unsubscribe","id":2}` | `{"type":"drawings_unsubscribed","id":2}` (`error` `not_subscribed` if it was not) |

While subscribed, every successful write to any of the user's symbols, from any client (including this one), sends:

```json
{"type":"drawings_changed","symbol":"BINANCE:BTCUSDT","version":8,"count":3}
```

The message carries no drawings: fetch the symbol if you need them. If the connection is too slow, the server sends `{"type":"drawings_lagged","dropped":5}`: compare every cached symbol's version with `GET /drawings`. Subscriptions do not survive a reconnect; send `drawings_subscribe` again after each `ready` of a new socket.

## Client sync (what the web app should do)

The client keeps, per signed-in user and symbol: `base` (the drawings of `baseVersion` as last read from or written to the server), `baseVersion`, and `local` (what the chart shows). `local !== base` means there are unsaved changes (`dirty`).

1. **Opening a symbol:** show `local` from the cache at once (`setDrawings`), then `GET /drawings/{symbol}` with `If-None-Match: "<baseVersion>"`. `304` → nothing to do. `200` → if not dirty, `base = local = response` and `setDrawings`; if dirty, merge (below) and save.
2. **User changes** (`takeDrawingChanges()` with `created/updated/removed`): `local = chart.drawings()` plus the raw entries the engine skipped; save after a short debounce (~1 s). One request per symbol in flight; changes made meanwhile are saved when it returns.
3. **Saving:** `PUT` with `If-Match: "<baseVersion>"`. `200` → `base = local = response.drawings`, `baseVersion = response.version`. `412` → `GET`, merge, `setDrawings(merged)` if it differs from what is shown, `PUT` again (give up after 3 conflicts in a row and retry later). `422`/`413` → keep the drawings locally, stop syncing that symbol and tell the user. Network errors → stay dirty and retry when online.
4. **Notifications:** subscribe after every `ready`. On `drawings_changed`: ignore it if `version <= baseVersion` (usually the echo of our own write); for the open symbol fetch and apply as in step 1; for other cached symbols mark the cache stale (refetch when opened). On `drawings_lagged`, on reconnect and when the app returns to the foreground, `GET /drawings` and treat every symbol whose version differs like a `drawings_changed`.
5. **Sign-out:** keep the cache keyed by user id, or drop it; never show one user's drawings to another.

**Merge** (three-way, by drawing `id`; `B` = base, `L` = local, `R` = the server's current drawings):

| In `L` | In `R` | Result |
|---|---|---|
| yes | yes | `L` if `R` equals `B` (only we changed it), `R` if `L` equals `B` (only they did), else `L` (both changed it: the device saving now wins) |
| yes | no | was in `B`: deleted on another device; keep `L` only if we changed it since `B`, else drop it. Not in `B`: created here, keep |
| no | yes | was in `B`: we deleted it; drop it unless `R` differs from `B` (edited elsewhere after our base), then keep `R`. Not in `B`: created elsewhere, keep |

Exception for undo and redo: for a drawing whose last local change was an undo or redo, the other device's change wins when both changed it (`L` keeps only the members `R` did not touch), and one deleted elsewhere stays deleted. Going back must never take away something newer.

Order: `R`'s order, then drawings only in `L` in `L`'s order. "Equals" is deep JSON equality.

### First sync: migrating `localStorage`

Before this API, the web app kept drawings only in `localStorage` (`candela.drawings.v1`: `{ version: 1, symbols: { SYMBOL: [drawing JSON] } }`, not tied to a user). On the first start with server sync:

1. Migrate only if the stored `version` is 1 (a newer one is read-only and stays untouched) and the key has not been migrated yet. The legacy store belongs to nobody, so it is imported **once, into the first user who signs in** on this browser; then rename the key to `candela.drawings.v1.migrated` (kept as a backup for one release, then removed) so a second account does not import it again.
2. `GET /drawings` once to learn the server's versions (symbols not listed are version 0).
3. For each symbol with a non-empty local list: merge with `B = []` (nothing was synced before), so the result is the union by id. The same id with different content on both sides keeps the server's drawing and the local one under a new id (`setDrawingIdPrefix` prefix + counter), so nothing is lost. `PUT` with `If-Match` = the server's version; on `412` fetch, merge again and retry.
4. Entries the engine skipped (newer format) are sent as-is. Entries the server refuses (`422` names their indexes) are removed from the request, sent again without them, and kept in a local-only list for that symbol (shown nowhere, never deleted) so a later app version can retry them.
5. Symbols that fail for other reasons (offline, `5xx`) stay dirty in the new cache and are saved by the normal sync later; the migration counts as done once every symbol is in the new cache.

## Decisions (provisional, confirm with owner)

- Drawings are per **symbol** and **price pane only**, shared across timeframes and layouts (as in the chart engine). Indicator-pane drawings would add a pane key to the drawing JSON or a second document per symbol later.
- One document per symbol with one version (not one row per drawing): one request saves a symbol, conflicts are rare for one person on a few devices, and the merge above resolves them per drawing on the client.
- Both sides changed the same drawing → the device saving now wins.
- The legacy `localStorage` drawings go to the first account that signs in on that browser.
