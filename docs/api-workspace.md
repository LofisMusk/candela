# Watchlist and layout sync API (client contract)

The watchlist and the chart layout follow a user across devices: web tabs, browsers and native apps show the same ones. Both are **named, versioned JSON documents**. REST endpoints are under `/api/v1`, need `Authorization: Bearer <access token>` and are in the OpenAPI document (tag `workspace`). Errors are problem documents as in [api-auth.md](api-auth.md#errors).

A user can have several watchlists and layouts. Clients choose the ids (`^[A-Za-z0-9_-]{1,64}$`). **Every app shows the watchlist with the id `default`**, and so does every layout view except the tabs of the web app's desktop layout (Dec 2026): each tab there is a layout of the account, new ones get the id `tab-<uuid>` and a name such as "Layout 2", and its menu renames or deletes them. Other apps never delete or rename what they do not show. Only the first sync of `default` meets what the browser had; another layout opened in a tab is shown as the account has it.

## Endpoints

| Request | Success |
|---|---|
| `GET /watchlists`, `GET /layouts` | `200 { watchlists: [...] }` / `200 { layouts: [...] }`: `{ id, name, version, deleted, updated_at }` each, oldest first, deleted ones included |
| `GET /watchlists/{id}`, `GET /layouts/{id}` (optional `If-None-Match`) | `200` + `ETag`, or `304` if that version is current |
| `PUT /watchlists/{id}` `{ name?, items? }` + `If-Match` | `200` with the stored document + `ETag` (the new version) |
| `PUT /layouts/{id}` `{ name?, layout? }` + `If-Match` | the same |
| `DELETE /watchlists/{id}`, `DELETE /layouts/{id}` + `If-Match` | `200` with the tombstone (`deleted: true`, empty content) + `ETag` |

```json
{ "id": "default", "name": "Default", "version": 7, "deleted": false, "updated_at": 1765173600123,
  "items": [
    { "type": "section", "title": "Crypto" },
    { "type": "symbol", "symbol": "BINANCE:BTCUSDT" }
  ] }
```

A layout has `layout` (an object) instead of `items`.

- **`404 not_found` on `GET` means the user never changed it.** Show the default (below) and do not store it: write only once the user changes something, so the defaults can still improve.
- An empty watchlist (`items: []`) is a list like any other: the user emptied it.
- A `PUT` without `name` keeps the name (a new document is called "Default"); without `items` / `layout` it only renames.
- Documents come back as JSON values, not byte for byte: key order and number formatting may change. Compare them with a deep equality, never as strings.
- `default` cannot be deleted (`422`).

## Versions and conflicts

The same rules as for drawings ([api-drawings.md](api-drawings.md#versions-and-conflicts)). `version` starts at 1 and grows by one on every write; the `ETag` is the version in quotes.

- `PUT` and `DELETE` must send `If-Match: "<version>"`, the version the client's copy is based on. `"0"` creates the document. No `If-Match` → `428 precondition_required`, anything but one quoted version → `422 validation_failed` (`field: "If-Match"`).
- Changed since → **`412 version_conflict`**, nothing is written, `ETag` = the current version (`"0"`: there is none). Fetch, [merge](#merge), try again. Of two writes on one version exactly one wins.
- Deleting keeps the row, so versions never repeat. A `PUT` with content on the tombstone's version brings the document back; renaming or deleting it again → `404`.

## Watchlist

`items` is one flat list, in the order it is shown. A symbol belongs to the last section above it; symbols before the first section belong to none.

| Entry | Fields |
|---|---|
| Section | `type: "section"`, `title` (up to 100 characters, no control characters, may be empty). Two sections may have the same title. |
| Symbol | `type: "symbol"`, `symbol` (1–100 characters, as in [api-market.md](api-market.md)). Once per list. |

**Skip entries with another `type` and ignore fields you do not know, but send them back** where they were. The server keeps them too.

The default list: *Crypto* with `BINANCE:BTCUSDT`, `BINANCE:ETHUSDT`, `BINANCE:SOLUSDT`, `BINANCE:XRPUSDT`, and *US stocks* with `ALPACA:AAPL`, `ALPACA:NVDA`, `ALPACA:MSFT`, `ALPACA:TSLA`, `ALPACA:SPY`.

## Layout

`layout.version` is the **format version**, not the document's `version`. This is version 1:

```json
{
  "version": 1,
  "grid": { "kind": "columns", "charts": ["default", "chart-2"] },
  "sync": { "symbol": false, "interval": false, "crosshair": true, "time": false },
  "charts": [
    {
      "id": "default",
      "symbol": "BINANCE:BTCUSDT",
      "timeframe": "60",
      "look": {
        "type": "candles",
        "types": {
          "baseline": { "level": 50 },
          "renko": { "size": { "kind": "atr", "length": 14 }, "wicks": true },
          "lineBreak": { "lines": 3 },
          "kagi": { "reversal": { "kind": "atr", "length": 14 } },
          "pointFigure": { "size": { "kind": "fixed", "value": 100 }, "reversal": 3 }
        },
        "appearance": { "grid": true, "body": true, "wick": true, "border": true, "bodyUp": "#26A69A" }
      },
      "compare": {
        "items": [{ "symbol": "BINANCE:ETHUSDT", "color": "#AB47BC", "scale": "percent", "visible": true }],
        "scaleBefore": "log"
      },
      "scale": { "mode": "percent", "inverted": false },
      "indicators": [
        { "uid": "$volume", "ref": { "kind": "volume" }, "visible": true },
        { "uid": "5f0c…", "ref": { "kind": "builtin", "id": "rsi" }, "inputs": { "0": 21 }, "visible": true }
      ]
    }
  ]
}
```

| Field | Meaning | If absent or invalid |
|---|---|---|
| `grid.kind` | The split: `single`, `columns` (two side by side), `rows` (two stacked), `three` (one large on the left, two stacked on the right), `four` (2 × 2) | required; an unknown one is shown as `single` |
| `grid.charts` | Ids of the charts on screen. Places are filled in the order of the top-level `charts`. Ignore ids that are not in there | required, at least one id; free places are filled from `charts` |
| `sync.symbol`, `.interval`, `.crosshair`, `.time` | What the charts on screen share. Switching one on is the app's work: it writes the new symbol or timeframe into every chart itself | `false`, `crosshair: true` |
| `charts` | Every chart, also those a smaller split hides. One of them has the id `default`; it comes first | — |
| `charts[].id` | Names the chart for as long as it exists. The web app uses `default`, `chart-2` … `chart-4` | required |
| `charts[].symbol`, `.timeframe` | As in [api-market.md](api-market.md) (`"60"`, `"1D"`) | required |
| `charts[].look.type` | `candles`, `hollowCandles`, `bars`, `line`, `lineMarkers`, `stepLine`, `area`, `baseline`, `highLow`, `columns`, `heikinAshi`, `renko`, `lineBreak`, `kagi`, `pointFigure` | `candles` |
| `charts[].look.types` | The settings of the types that have some; each type keeps its own. With `type` they make the engine's `ChartTypeJson` ([crates/AGENTS.md](../crates/AGENTS.md#typescript-contract-chart-type-and-appearance)). A box size is `{ kind: "atr", length }` or `{ kind: "fixed", value }` | the values in the example, sizes ATR 14 |
| `charts[].look.appearance` | Switches `grid`, `body`, `wick`, `border`, and the colours the user changed (`#RRGGBB`): `background`, `gridColor`, `crosshairColor`, `scaleTextColor`, `bodyUp`, `bodyDown`, `wickUp`, `wickDown`, `borderUp`, `borderDown` | switches on; colours follow the theme |
| `charts[].compare.items` | Compared symbols, at most 8, each once: `scale` is `percent`, `price` or `pane` (a pane of its own) | none; `percent`, `visible: true` |
| `charts[].compare.scaleBefore` | The scale mode (`normal`, `log`) to go back to when the last `percent` comparison is removed | leave the scale alone |
| `charts[].scale` | Price scale of the price pane: `mode` `normal`, `log` or `percent`, `inverted` | `normal`, `false` |
| `charts[].indicators` | In drawing order | none |

An indicator:

| Field | Meaning |
|---|---|
| `uid` | Names this indicator on this chart. Any string; a random one for a new indicator |
| `ref` | What it is. `{ kind: "builtin", id }`: from the built-in library. `{ kind: "script", source, scriptId?, community? }`: with its own copy of the source; `scriptId` is the user's script ([api-scripts.md](api-scripts.md)), `community: { id, version, title, author }` the published one it came from. `{ kind: "volume" }`: the volume columns the chart draws itself, always under the uid `$volume`. Without this entry they are removed |
| `inputs` | Changed inputs by input id (`"0"`, `"1"`, …), values as in Pine: number, string, boolean or `null`. Everything missing has its default |
| `visible` | Hidden ones stay in the list. Absent = `true` |

The default layout: one chart `default` with `BINANCE:BTCUSDT`, `1D`, volume shown, everything else as in the last column.

**Not in the document, because it is about one device:** which chart is active, zoom, scroll position and auto-scale, the theme, panels and window sizes, drawing tools and their favorites bar. Drawings belong to the symbol and have [their own API](api-drawings.md).

### Unknown content

- **Keep every field, chart, indicator and value you do not know** and send it back unchanged. An unknown chart type is drawn as candles but stays in the document until the user picks another one. The simplest way: keep the document as read, and write only what the user changed into it.
- **What the user removes is gone, with everything it carried.** Compare what your app showed before and after the change, not the stored entry with the one you would write: they differ when a field was absent or unknown, and that is not a change made elsewhere (web app: `rewrite` in `apps/web/src/sync/merge.ts`).
- A change that only adds fields or values keeps the format version. A change old apps would misread raises it.
- **A document with a higher `layout.version` than yours: do not show it, and do not overwrite it.** Go on with what the device has, tell the user to update, and check again later. The server stores newer versions without looking into them.

## Validation and limits

Content the server refuses is `422 validation_failed` (`field: "items"` or `"layout"`) with the entry or chart in the message. It checks what is marked as required above, that a symbol is listed once, that chart ids are unique and one of them is `default`, the limits below, and that there are no NUL characters. Everything else is the clients' business.

| Limit | Error |
|---|---|
| 50 watchlists and 50 layouts per user (deleted ones do not count) | `422 limit_reached` |
| 5000 entries per watchlist, sections included | `422 limit_reached` |
| 512 KiB per watchlist, 4 MiB per layout (as compact JSON; scripts are in there) | `413 too_large` |
| 16 charts per layout (the web app shows the first 4 and keeps the rest), 100 indicators per chart | `422 validation_failed` |

## Real-time

On the market WebSocket ([api-market.md](api-market.md#real-time-websocket-apiv1ws)), after `ready`:

| Client → server | Server → client |
|---|---|
| `{"op":"workspace_subscribe","id":1}` | `{"type":"workspace_subscribed","id":1}` |
| `{"op":"workspace_unsubscribe","id":2}` | `{"type":"workspace_unsubscribed","id":2}` (`error` `not_subscribed` if it was not) |

While subscribed, every successful write to any of the user's watchlists and layouts, from any client (this one included), sends:

```json
{"type":"workspace_changed","kind":"layout","id":"default","version":8,"deleted":false}
```

`kind` is `watchlist` or `layout`. The message carries no content: fetch the document if its version is higher than yours. If the connection is too slow, the server sends `{"type":"workspace_lagged","dropped":5}`: compare versions again. Subscriptions end with the connection; send `workspace_subscribe` after each `ready` of a new socket and compare versions then.

## Client sync

Per signed-in user and document the client caches `base` (the document of `version` on the server) and `local` (what the app shows). When they differ, there are unsaved changes.

1. **Start:** show `local` from the cache at once, then `GET` with `If-None-Match`. `200` → merge (`base`, `local`, response), show the result if it differs, save it if it differs from the response.
2. **The user changes something:** write `local` to the cache, `PUT` after about a second. One request per document at a time.
3. **`412`:** `GET`, merge, `PUT` again; after 3 conflicts in a row wait and retry. **`413`/`422`:** keep the document on the device, tell the user, try again after the next change. **Offline, `5xx`:** retry with a growing delay, and when the network is back.
4. **Notices:** fetch when the version is higher than the cached one. After a reconnect, `workspace_lagged` and when the app comes to the foreground, compare versions.
5. **Do not change things under the user's hands.** The web app applies a change made elsewhere to its charts only when no button is pressed, no dialog or menu is open, no drawing is being made, no replay runs, and the page is hidden or was not used for 3 s. Merge at that moment, not before, so changes made in the meantime count.
6. **Several windows sharing one cache:** merge with what is in the cache before writing over it; another window may have put a change there that this one has not shown yet.
7. **Another user signs in:** show their cached or default documents, never what the previous user left.

### Merge

Three-way (`B` = base, `L` = local, `R` = the server's):

- A value only one side changed is taken from that side. When both changed the same value, `L` wins.
- Objects merge field by field. If `kind` differs between `L` and `R`, the object is one value.
- `items`, `charts`, `indicators` and `compare.items` merge entry by entry. An entry is recognised by its `uid`, else its `id`, else its section title (the n-th with that title), else its `symbol`. Changed on one side and removed on the other: it stays. Removed on one side only: it goes.
- Order: that of `L` if the user moved something there, else that of `R`. Entries only the other side has go behind the entry they follow there.
- Other lists (`grid.charts`) are one value.

### First sync

Provisional (web app), confirm with owner. Before this API the web app kept everything in `localStorage`, not tied to a user. On the first sign-in after the update, once per browser:

- What the browser has belongs to **the first user who signs in** there. Another account starts with its own documents or the defaults.
- A default watchlist nobody changed counts as nothing. So does one chart without indicators, comparisons or changed settings, whatever its symbol and timeframe, when the other side has more than that.
- **Only the browser has something:** it is uploaded. **Only the account has something:** the browser shows it.
- **Both have a watchlist: no symbol is dropped.** The account's list stays as it is; symbols only the browser has go to the end of the section with the same title, or of a new section at the end. A symbol the user had removed in one browser therefore comes back if another browser still has it.
- **Both have a layout and they differ:** the app asks once which one to go on with. Closing the question means the account's. The other one is stored in the account as a second layout (`saved-<uuid>`, named "From another browser, 2026-12-23" or "Before, 2026-12-23"), so it can be opened later: in the web app, from the list under the tab strip's "Open layout" button.

Native apps have nothing to migrate: they start with the account's documents.
