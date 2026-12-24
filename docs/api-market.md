# Market API (client contract)

Market data reaches clients only through the server: provider keys, the bar cache and real-time streams live there. REST endpoints are under `/api/v1`, need `Authorization: Bearer <access token>` and are described in the OpenAPI document (`GET /api/v1/openapi.json`, tag `market`). Errors are problem documents as in [api-auth.md](api-auth.md#errors).

## Symbols and data sources

Symbols are `EXCHANGE:TICKER` for [exchange symbols](#exchange-symbols) (`CME:NQ1!`, `NASDAQ:AAPL`: one per market, merged from several providers) or `PROVIDER:TICKER` for one provider's data: `BINANCE:BTCUSDT`, `BINANCE:BTCUSDT.P` (perpetual), `ALPACA:AAPL`, `YAHOO:ES=F`. Timeframes use Pine notation: `1S`, `30S`, `1`, `5`, `60`, `240`, `1D`, `1W`, `1M`. Bar times follow [data-providers.md](data-providers.md#bar-time-conventions).

- Binance and Yahoo need no key; their data is shared by all users.
- Alpaca uses **the user's own key**. A user without Alpaca keys who asks for `ALPACA:X` gets Yahoo's `X` instead (share classes map `BRK.B` → `BRK-B`). Every response names the `source` actually used, so the UI can show "Yahoo (delayed)" next to the symbol.
- `DATABENTO:` symbols (CME futures, US stocks) exist when the server has a Databento key; see [Databento](#databento).
- `COINBASE:` symbols are rejected (`validation_failed`) until the adapter lands; keys can already be stored.

Market error codes, in addition to the auth ones: `not_found` (404), `unknown_symbol` (404), `unsupported` (422, the provider cannot serve this timeframe or range; see `detail`), `provider_unauthorized` (403, the provider rejected the user's key: ask them to check it in Settings), `provider_error` (502, see `detail`), `provider_rate_limited` (503, with `Retry-After`). The three `provider_…` errors of `GET /bars` and `GET /symbols/resolve` also carry `provider`, the id of the source that failed (`"YAHOO"`), when the server knows it: for exchange symbols the symbol does not say it.

## Popular symbols

`GET /symbols/popular` → `200 [{ symbol, name, kind, exchange, code, keywords }]`: symbols to suggest before a search has answered. A fixed list of about 90, best known first; the first dozen mixes futures, stocks, coins, currencies and funds, for an empty search field.

- Every `symbol` is spelled as `GET /symbols` returns it and opens without the user's own keys.
- `code` is what people type for it in full (`NQ`, `NVDA`, `BTC`, `EURUSD`): a query equal to it means this symbol. `keywords` are further words that find it and are not in its name (`US100`). Both are in capitals.
- Read it once per visit and keep a copy on the device, so the first keystroke does not wait. Ranking and what `Enter` picks: [design.md](design.md#symbol-search).

## Provider keys (Settings → Data providers)

| Request | Success |
|---|---|
| `GET /providers` | `200 [{ id, name, purpose, available, accepts_keys, requires_keys, key_kind, key_url, credentials }]` in display order; `credentials` is `null` or the masked view below |
| `GET /providers/{provider}/credentials` | `200 { provider, key_hint, environment, updated_at }`, `404 not_found` if none stored |
| `PUT /providers/{provider}/credentials` `{ key_id?, secret, environment? }` | `200` masked view |
| `DELETE /providers/{provider}/credentials` | `204` (also when nothing was stored) |

- `purpose` is `market_data`, or `earnings` for Finnhub: it has no symbols or bars, only the company earnings of the [event calendar](api-calendar.md). `key_kind` says what to ask for: `pair` (`key_id` and `secret`) or `single` (`secret` alone; leave `key_id` out). `key_url` is the page where a free key is made, or `null`.
- `{provider}` is case-insensitive. Yahoo takes no keys (`422`); unknown providers give `404`.
- `environment` (`live` default, or `paper`) matters for Alpaca only: it picks the API host used for asset metadata. Ask the user which kind of key they created.
- Secrets are encrypted on the server and **never returned**: `key_hint` shows the start and end of the key id (`PKAB…7Q2X`), or the last four characters of a single key (`…7Q2X`).
- **Finnhub keys are tried before they are stored**: a refused key gives `422 validation_failed` on `secret`, and `502 provider_error` means that Finnhub did not answer; nothing is stored in both cases. Too many tries give `429 rate_limited`. Other keys are not checked when saved; a wrong one surfaces as `provider_unauthorized` on the first data request.
- Saving or deleting keys ends live streams that used the old ones (subscribers get `status: closed` and should subscribe again).

## History: `GET /bars`

Query: `symbol`, `timeframe`, and either

- `to` + `limit`: the last `limit` bars opening before `to` (default `to` = now, so the forming bar is included; `limit` default 1000, max 5000). Page backwards by passing the oldest bar's `time` as the next `to`. Fewer bars than `limit` means the provider has no more history.
- `from` + `to`: every bar opening in `[from, to)`, at most 50 000 nominal bars of span; with `limit`, only the most recent `limit` of them.

```json
{ "symbol": "ALPACA:AAPL", "source": "YAHOO:AAPL", "timeframe": "60",
  "bars": [ { "time": 1765200600000, "open": 1.0, "high": 1.0, "low": 1.0, "close": 1.0, "volume": 1.0 } ] }
```

Bars are oldest first; the last one may still be forming. Closed bars are cached in PostgreSQL per source symbol and timeframe and shared between users, so scrolling back through history someone else already loaded is fast and does not hit the provider. The recent end (bars that may still change: the last bar length plus 2 minutes, plus the feed delay for delayed providers) is fetched from the provider on every request.

## Symbols

- `GET /symbols?q=apple[&provider=YAHOO]`: up to 50 instruments. [Exchange symbols](#exchange-symbols) first (exact matches first), then the providers' own symbols from Binance, Alpaca (with keys), Yahoo and Databento (when configured), exact ticker matches first. With `provider`, only that provider's own symbols. Providers that fail are skipped; `502` only when nothing was found and every provider failed.
  - **Timing:** all sources are asked at once. As soon as there are results the others get 1 s more; without any the search waits up to 8 s. The answer does not say that a source is missing. One that comes too late (within 15 s) is there for the next search with the same text, so asking again can return more.
  - Complete answers of Yahoo, and whether a stock exists at Databento, are kept for 5 minutes, per user where the user's keys were involved.
- `GET /symbols/resolve?symbol=ALPACA:AAPL`: `{ symbol, source, realtime, instrument }`. `realtime` is `{ "type": "live" }` or `{ "type": "delayed", "minutes": 15 }`; `instrument` holds name, kind, exchange, currency, tick size, timezone and session of the source.

Instrument JSON:

```json
{ "symbol": "BINANCE:BTCUSDT", "name": "Bitcoin / TetherUS", "kind": "crypto", "exchange": "BINANCE",
  "currency": "USDT", "base_currency": "BTC", "tick_size": 0.01, "timezone": "UTC", "session": "24x7" }
```

## Logos

`GET /logos?symbol=BINANCE:BTCUSDT[&free_only=true][&exchange=NYSE]`: the logo of the coin or company behind a symbol, as a small PNG or JPEG (128 px, square; show it round, on a white plate), or the address of one that the client loads itself. Where the images come from: [data-providers.md](data-providers.md#logos).

- The server maps the symbol to a coin (the base of a pair) or a listed company, so `BINANCE:BTCUSDT`, `BINANCE:BTCUSDT.P`, `COINBASE:BTC-USD` and the CME futures `CME:BTC1!` and `CME:MBT1!` share one image, as do `NASDAQ:AAPL` and `YAHOO:AAPL`. Indices and futures on indices, rates and grains have no logo here (`204`). For most of the first three the client draws a badge itself, without asking: [data-providers.md](data-providers.md#drawn-badges).
- `200` with an image, `ETag` (`If-None-Match` → `304`) and `Cache-Control: private, max-age=604800`.
- `200` with `application/json`: `{ "url": "https://api.elbstream.com/logos/…", "source": "elbstream" }`, for stocks, ETFs, currency pairs and futures on one commodity or currency the server has no image for. See [Logos at Elbstream](#logos-at-elbstream). A client that only knows images treats it like `204`.
- `exchange`: the symbol's `instrument.exchange`, when known. Only US stocks of a data provider (`YAHOO:SAN`) use it, and without it they get no Elbstream address, because a bare ticker can be another company abroad (`SAN` is Santander in New York, Sanofi in Paris). `NYSE:SAN` and `YAHOO:SAN.PA` say it themselves.
- `204` when there is no logo: show the first letter of the ticker. It is the answer for every reason (no such logo, still loading, service down, switched off on this server); `Cache-Control` says how long it holds: 6 hours for a settled answer, 1 minute with `free_only`, `no-store` while the server is still finding out. So a client may simply ask again later while the symbol is on screen. The server waits at most about 4 s for a new logo.
- `free_only=true`: answer from the server's cache or the free source and spend none of the operator's logo credits. Use it for symbols the user did not pick, such as rows of search results.
- `401 unauthorized` without an access token, `422 validation_failed` for a malformed symbol.

**Loading it in a browser.** The endpoint needs the access token, which `<img src>` cannot send: fetch the bytes and show them as a `data:` or `blob:` URL (`api.blob()` in the web app; the server's CSP allows both). It is not public on purpose: anyone could otherwise spend the operator's logo credits and use the server as a logo service, which the terms of logo.dev forbid. It is no open proxy either: a request names a symbol, never an address, and an answer says nothing about users.

### Logos at Elbstream

Their free plan lets browsers load the pictures, on conditions that every client must keep:

- **Credit:** wherever such a logo is on screen, a clearly visible link `<a href="https://elbstream.com/logos">Logos by Elbstream</a>` is on screen too, at least 12 pt (16 CSS px), never hidden, cut or folded away. Where there is no room for it, show the letter.
- **No copies:** load `url` straight from Elbstream and leave caching to the HTTP cache. Do not store the picture, do not send it through a server, do not load logos that nobody looks at.
- Use the address as it is: size, format and exchange are part of it. `404` there means there is no logo. It answers without CORS headers, so only an `<img>` can load it; send no referrer (`referrerpolicy="no-referrer"`).
- Accept only addresses on `https://api.elbstream.com`. The server's CSP allows that origin in `img-src`, and only while the operator has not switched Elbstream off (`CANDELA_ELBSTREAM_LOGOS`, `CANDELA_LOGOS`). A client needs no setting of its own: switched off, the answer is `204`.

## Exchange symbols

One symbol per market; background and routing in [data-providers.md](data-providers.md#exchange-symbols-one-symbol-per-market).

- Futures: `CME:NQ1!` (front month), `CME:NQ2!` (second), `COMEX:GC1!`, `NYMEX:CL1!`, `CBOT:ZN1!`, … (calendar roll, ranks 1–9). US stocks and ETFs: `NASDAQ:AAPL`, `NYSE:BRK.B`, `ARCA:SPY` (prefixes `NASDAQ`, `NYSE`, `AMEX`, `ARCA`, `BATS`).
- `GET /symbols/resolve`: `symbol` and `instrument.symbol` are the exchange symbol, `instrument.exchange` its prefix; `source` names the provider serving recent bars and live updates (`YAHOO:NQ=F`, `ALPACA:AAPL` with the user's keys, else `YAHOO:AAPL`; `DATABENTO:NQ.c.1` for second months), `realtime` that provider's.
- `GET /bars`: one series. Bars newer than the recent provider's history depth for the timeframe come from it, older ones from Databento (bought and cached as for `DATABENTO:` symbols, so `402 databento_budget_exceeded` can answer a request that reaches far back). Without a Databento key, the free provider alone.
- WebSocket: subscribe with the exchange symbol; events carry it.
- Errors: `404 unknown_symbol` for an unknown root or a product on another exchange (`CME:GC1!`), `422 unsupported` for second and later months without Databento.

## Databento

Server-wide, paid history for CME futures and US stocks; background in [data-providers.md](data-providers.md#databento-server-wide-history).

- Symbols: `DATABENTO:ES.c.0` (front month, calendar roll), `.v.0` (volume roll), `.n.0` (open-interest roll), `.c.1` (second month), `DATABENTO:ESZ6` (outright), `DATABENTO:AAPL`. They appear in `GET /symbols` after the other providers. `GET /symbols/resolve` returns `source` = the symbol itself and `realtime` of the Yahoo companion (`delayed`), or `{ "type": "delayed", "minutes": 1440 }` with no live updates for contracts without one (`ES.c.1`).
- `GET /bars` works as for every symbol. History up to the last closed UTC day comes from Databento minute bars (bought on first use, then cached for everyone), the most recent bars from Yahoo. One request reaches at most 14 days (≤ 5m), 62 days (≤ 30m), 400 days (other intraday), 2 years (daily) or 4 years (weekly/monthly) before its `to`; page further back as usual.
- `402 databento_budget_exceeded`: buying the missing bars would exceed this month's budget; `detail` says how much is left. Retrying does not help until the next month (UTC), so stop paging and show the title ("Databento budget for this month used up"). Bars already cached are still served.
- `422 unsupported` for every `DATABENTO:` symbol when the server has no key; `GET /providers` lists `DATABENTO` with `available: false` then (it never takes user keys).
- `GET /admin/databento` (admins only, `CANDELA_ADMINS`; others `403 forbidden`): `{ enabled, month_start, budget_usd, spent_usd, remaining_usd, requests, bytes }` for the current UTC month. Purchases in flight count with their quote.

## Real time: WebSocket `/api/v1/ws`

**Origin check.** Browsers send an `Origin` header with the handshake and do not apply CORS to WebSockets, so the server checks it: the origin of `CANDELA_PUBLIC_URL` and the origins in `CANDELA_CORS_ORIGINS` may connect; any other (including `null`) gets `403` with a problem document, code `origin_not_allowed`, before the upgrade. A handshake without `Origin` (native apps, scripts) is accepted; every client still authenticates below.

One socket per client carries every subscription. All messages are JSON text frames: client messages have an `op`, server messages a `type`. Optional `id`s on client messages are echoed in the reply.

### Authentication

Send `{"op":"auth","token":"<access token>"}` as the first message, within 10 s (browsers cannot set headers on WebSockets, and tokens must not go in the URL, where they would end up in logs). Native clients may instead send `Authorization: Bearer …` with the upgrade request. The server answers `{"type":"ready","user_id":"…","expires_at":<ms>}`.

Access tokens expire after 15 minutes. Send `auth` again with the refreshed token before `expires_at` (same user only); otherwise the server sends `{"type":"error","code":"token_expired"}` and closes with code **4401**. Messages before a successful `auth`, or an invalid token, also close the socket with 4401.

### Client → server

| Message | Effect |
|---|---|
| `{"op":"auth","token":"…"}` | Authenticate or extend the session. |
| `{"op":"subscribe","id":1,"symbol":"BINANCE:BTCUSDT"}` | Trades (and quotes, where the provider has them) of a symbol. |
| `{"op":"subscribe","id":2,"symbol":"BINANCE:BTCUSDT","timeframe":"5"}` | The same plus bar updates of that timeframe. Repeat for more timeframes (max 8 per symbol). |
| `{"op":"unsubscribe","symbol":"BINANCE:BTCUSDT","timeframe":"5"}` | Stop that timeframe's bars only. |
| `{"op":"unsubscribe","symbol":"BINANCE:BTCUSDT"}` | Stop everything for the symbol. |
| `{"op":"ping","id":3}` | Answered with `{"type":"pong","id":3}`. |

At most 100 symbols per connection; those still being opened count. The server also sends WebSocket pings every 30 s. The same socket carries paper account updates (`account_subscribe`, `account_unsubscribe`): see [api-paper.md](api-paper.md#real-time-updates-websocket). Drawing change notifications (`drawings_subscribe`, `drawings_unsubscribe`): see [api-drawings.md](api-drawings.md#real-time-websocket). Pine script change notifications (`scripts_subscribe`, `scripts_unsubscribe`): see [api-scripts.md](api-scripts.md#real-time). Watchlist and layout change notifications (`workspace_subscribe`, `workspace_unsubscribe`): see [api-workspace.md](api-workspace.md#real-time). Alert notices (`alerts_subscribe`, `alerts_unsubscribe`): see [api-alerts.md](api-alerts.md#real-time-websocket).

**Order of the replies.** Every request gets exactly one reply. The server asks a data provider before it answers a `subscribe`, and a slow provider holds up only its own symbols:

- Requests about the same symbol are answered in their order. Replies about different symbols may come in another order than the requests, so match them by `id` or `symbol`. Everything else on the socket (prices, `ping`, `auth`, the other subscriptions) goes on meanwhile. Malformed requests are refused at once.
- No `trade`, `quote`, `bar` or `status` of a symbol comes before its `subscribed`. Bars of a timeframe may start later than the prices: they wait for the history the server builds them from.
- An `unsubscribe` of the whole symbol does not wait for a `subscribe` that is still pending: it ends it. The requests it overtakes are answered with `unsubscribed` and their own `id`, before the reply to the `unsubscribe` itself. A later `subscribe` starts afresh.
- When a symbol cannot be opened, every `subscribe` that waited for it gets the error.
- At most 1000 requests per connection may wait for symbols to open; more are refused with `too_many_subscriptions`.

### Server → client

```json
{"type":"subscribed","id":2,"symbol":"ALPACA:AAPL","source":"YAHOO:AAPL","timeframe":"5","realtime":{"type":"delayed","minutes":15}}
{"type":"unsubscribed","id":4,"symbol":"BINANCE:BTCUSDT","timeframe":"5"}
{"type":"trade","symbol":"BINANCE:BTCUSDT","time":1765200000123,"price":97000.5,"size":0.01}
{"type":"quote","symbol":"ALPACA:AAPL","time":1765200000123,"bid":230.1,"bid_size":200,"ask":230.12,"ask_size":100}
{"type":"bar","symbol":"BINANCE:BTCUSDT","timeframe":"5","bar":{"time":1765199700000,"open":1,"high":1,"low":1,"close":1,"volume":1},"closed":false}
{"type":"status","symbol":"BINANCE:BTCUSDT","state":"live"}
{"type":"error","id":2,"code":"unknown_symbol","message":"Unknown symbol","symbol":"BINANCE:NOPE"}
```

- `symbol` is always the symbol **as subscribed**, even on fallback.
- **Bars.** The same `bar.time` repeats while the bar forms; replace your last bar when the time matches, append when it is newer. A bar is final when it arrives with `closed: true`. Providers that publish minute bars late (Alpaca) can send a few updates for the previous bar after the next one has started, so apply updates to a non-last bar by `time` too. The first update after subscribing is a whole bar (the server seeds it from history), so it can replace the forming bar from `GET /bars`.
- **Status.** `live` when the upstream (re)connects, `reconnecting` while the server retries with backoff, `closed` when the server ended the subscription (the user's keys changed): subscribe again.
- **Errors.** REST codes (`validation_failed`, `unknown_symbol`, `provider_unauthorized`, …) plus `bad_request` (unparseable message), `unauthorized`, `token_expired`, `not_subscribed`, `too_many_subscriptions` and `lagged` (the connection was too slow and some updates were dropped: refetch the latest bars with `GET /bars`).

### How the server streams

Each symbol has one upstream subscription (trades, quotes and 1-minute bars) shared by every client that watches it; all timeframes are built on the server from those. Alpaca allows one stream per key, so each user's Alpaca symbols share one upstream connection with their key, and that data goes only to them. When the last subscriber of a symbol leaves, the upstream subscription ends.
