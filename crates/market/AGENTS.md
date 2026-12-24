# crates/market: market data providers

Read first: [docs/data-providers.md](../../docs/data-providers.md), [docs/architecture.md](../../docs/architecture.md).

This crate is used **only by the server**. It contains the `Provider` trait and one module per provider. Apps never call providers directly.

## Contract

```rust
#[async_trait]   // async-trait so the server can hold `Arc<dyn Provider>`
pub trait Provider: Send + Sync {
    fn id(&self) -> &'static str;                     // "BINANCE", "ALPACA", "YAHOO"
    fn capabilities(&self) -> Capabilities;           // native timeframes, needs_key, realtime, quotes, history limits
    async fn search(&self, query: &str) -> Result<Vec<Instrument>>;
    async fn instrument(&self, ticker: &str) -> Result<Instrument>;
    async fn history(&self, req: HistoryRequest) -> Result<Vec<Bar>>;   // [from, to), paginated + resampled
    async fn subscribe(&self, req: StreamRequest) -> Result<EventStream>;  // Trade | Quote | Bar{closed}
}
```

Tickers passed to a provider have no `PROVIDER:` prefix; events carry full `Symbol`s. Credentials are per provider instance (one `Alpaca` per user key pair; one shared `Binance` and `Yahoo`, since those are limited per IP). Never log keys or full signed URLs: `AlpacaCredentials` redacts its `Debug`, key headers are marked sensitive, and HTTP errors drop the URL.

Shared building blocks:
- `http::Http`: GET + JSON (gzip) with a `TokenBucket` (request weight per call) and `RetryPolicy` backoff on 429/418/5xx, honouring `Retry-After`; a 429 pauses the whole bucket. Every call names its `Patience`: `INTERACTIVE` when somebody waits, `BACKGROUND` for symbol lists and polling. See [Slow and dead providers](#slow-and-dead-providers).
- `health::Health`: remembers, per host, that nobody answers. `Permit` is one attempt; drop it without a report when the caller gave up.
- `catalogue::Catalogue`: a symbol list in memory, loaded by a task of its own. New adapters with a downloadable list use it instead of a cache behind a lock.
- `resample`: `BarBuilder` (incremental, from bars or trades; the latest source bar may be re-pushed to update it) and `resample()` (batch), both re-exported from `candela-model` so the web app can build previews with the same code; `source_timeframe()` (largest native timeframe that can build the target **and** lines up with the session grid), `history_with()` (the shared history pipeline every adapter uses) and `aggregate_stream()` (non-native bar streams).
- Bar stamping conventions live in `candela_model::BarAligner` and are part of the wire format.

## Slow and dead providers

A chart or a search must not wait for a provider that does not answer.

| Limit | Interactive | Background | Why |
|---|---|---|---|
| Connect (DNS, TCP, TLS) | 3 s, two attempts | same | One lost packet is repeated after 1 s. Two attempts and the pause between them take 6.5 s. |
| Until the answer begins, with the wait for tokens, retries and backoff | 9 s | 60 s, 20 s per attempt | Healthy providers begin within a second or two. |
| Silence while the body arrives | 5 s | 10 s | A slow body may go on, a dead one may not. |
| Whole body | 30 s | 120 s | |

- The limits hold per HTTP request. A long history has many pages, and each one starts again: the page before it proved that the provider answers.
- A wait for tokens that cannot end in time (a pause after a 429, a long queue) is `Error::RateLimited` at once. Background calls leave free tokens to interactive ones.
- **Paused hosts.** After two attempts in a row without an answer, calls to that host fail at once for 5 s, doubling to 60 s. Then one request goes through as a probe. Any HTTP status counts as an answer. A caller that gives up counts for nothing, and neither does silence from before the latest answer. The memory is per adapter instance and host.
- **Symbol lists.** Callers wait at most 9 s for the first copy, while the load itself may go on. Later they get the copy they have, however old, and an expired one (Binance an hour, Alpaca a day) is replaced in the background. After a failed load the next one starts 5 s later at the earliest, doubling to 60 s.
- **Binance** has one list for spot and one for futures. A symbol needs only its own. A search takes what is there 2 s after the first list; without any hit and with a list missing it is an error, not "nothing found".
- `Binance::warm_up` starts loading the lists; the server binary calls it. Creating an adapter does no I/O.
- **Yahoo metadata** is kept for an hour (at most 2,000 tickers). Where the session is the one Yahoo reports for the day (exchanges outside the US and the CME), it is kept for ten minutes and never past midnight at the exchange, because that day can be a short one. Prices never come from the copy.
- WebSockets: 10 s to connect, and 10 s more for Alpaca's sign-in.
- **Databento** has its own client: the same connect limits, otherwise as before.
- `reqwest` features are shared by the whole build, so clients elsewhere that do not want compression say `.no_gzip()`.

## Rules

- Respect rate limits: a token bucket per provider and key, plus backoff on HTTP 429 and 5xx.
- Normalise everything to `candela-model` types (UTC ms, `f64` prices, volume as `f64`).
- Bars the provider doesn't natively support (e.g. 2h, 3m) are **resampled** from smaller bars here, in one shared resampler.
- Tests use **recorded fixtures** (JSON in `tests/fixtures/<provider>/`) with no network in CI. Live tests sit behind `#[ignore]` and an env var.
- Yahoo is unofficial and best-effort: isolate it, expect breakage, and degrade gracefully.

## Status

Done (first session): `Provider` trait, rate limiting, shared resampler; adapters for **Binance** (spot + USDⓈ-M perpetual and dated futures, REST + WebSocket), **Alpaca** (free plan, IEX; REST + WebSocket) and **Yahoo** (chart/search REST, polling "stream"). Fixture tests in `tests/{binance,alpaca,yahoo}.rs`; live tests in `tests/live.rs`:

```bash
CANDELA_LIVE_TESTS=1 cargo test -p candela-market --test live -- --ignored        # + ALPACA_KEY_ID / ALPACA_SECRET_KEY for Alpaca
```

Done (Databento): `databento` module, **not** a `Provider` (every billable call is explicit): `Databento` client (`metadata.get_cost`, `timeseries.get_range` for `ohlcv-1m` only, `metadata.get_dataset_range`, `symbology.resolve`), a small uncompressed-DBN decoder (`databento::dbn`, OHLCV records only; `encode_ohlcv` builds test fixtures), and `databento::catalog` (tickers `ES.c.0`/`ES.v.0`/`ES.n.0`, outrights `ESZ6`, US equities `AAPL`/`BRK.B`; static CME product table with tick sizes and Globex/grains hours; the Yahoo ticker that shows the market live). `resample_session()` builds every timeframe from 1-minute bars inside the regular session (CME daily roll 17:00 CT, US equities 09:30–16:00). Budget, caching and routing live in the server (`server/src/market/databento.rs`). Tests: `tests/databento.rs` (wiremock).

Done (exchange symbols): `exchange::ExchangeSymbol` names one market across providers (`CME:NQ1!`, `NASDAQ:AAPL`): parsing, the Databento/Yahoo/Alpaca tickers behind it, catalog metadata, mapping providers' search hits back (`of_instrument`, `canonical_exchange` for Yahoo's and Alpaca's exchange names), futures search. `Capabilities::history_start` gives the earliest instant a provider has bars of a timeframe (from `history_limits`), which the server uses as the switch to Databento.

Done (popular symbols): `popular::popular()`, the hand-made list behind `GET /symbols/popular` (rules for an entry in the module's docs; futures take their names from the catalog). After changing it, and now and then since companies change exchanges, run `CANDELA_LIVE_TESTS=1 cargo test -p candela-market --test live popular -- --ignored` (about 80 s).

Next: wire into the server gateway (bar cache, WS fan-out, reconnect with backoff), Coinbase, per-user key storage.

## Gotchas

- **Binance tickers:** spot as-is (`BTCUSDT`), USDⓈ-M perpetuals with `.P` (`BTCUSDT.P`), dated contracts as Binance names them (`BTCUSDT_261225`). `1s` klines exist on spot only.
- **Binance USDⓈ-M WebSocket routes:** the legacy `wss://fstream.binance.com/stream` was retired in 2026. Trades and klines are on `/market/stream`, `bookTicker` on `/public/stream`, so one futures subscription may open two sockets. Spot `bookTicker` has no timestamp (we use receive time).
- **Binance is IP-limited** (spot 6000, futures 2400 weight/min): share one instance per server. `exchangeInfo` (spot 18 MB, 0.34 MB compressed; futures 1.2 MB, 55 KB) is cached for an hour and backs `search`/`instrument`.
- **Alpaca free plan:** IEX feed only (volume is IEX-only, much lower than the consolidated tape); **one** stream connection per key (error 406 otherwise), so the gateway must multiplex all of a user's symbols over one `subscribe`. Asset metadata comes from the *trading* API, whose host depends on the key type: `AlpacaConfig::default()` = paper, `AlpacaConfig::live()` = live. Only 1-minute bars are streamed (after each minute closes); other timeframes are aggregated from them, and the forming bar should be updated from trades by the gateway (`BarBuilder::push_trade`).
- **Alpaca hour bars are clock-aligned** (09:00, 10:00), but our stock bars open at 09:30. The planner therefore builds 60m/120m/240m stock bars from 30-minute bars. Extended-hours bars are dropped for intraday timeframes (regular session only).
- **Yahoo:** needs a browser-like `User-Agent`; reports CME futures in New York time, while we use `America/Chicago` + `1700-1600:23456` (daily bars are re-stamped by trading date). Intraday depth: 1m ≈ 30 days (fetched in 7-day chunks), ≤ 30m and 90m ≈ 60 days, 60m ≈ 730 days; older ranges return what exists. Search hits carry inferred timezone/currency only; call `instrument()` for exact metadata. `tick_size` comes from `priceHint`, so it may be finer than the real tick (ES reports 0.01, real tick 0.25). "Real-time" is a 15-second poll; quotes are not available.
- **Weekly/monthly bars** are always built from daily bars (except Binance, whose `1w`/`1M` match our conventions), so that every provider stamps them the same way.
- **Databento:** HTTP Basic with the key as user name and an empty password; `POST` form bodies for `get_range`/`get_cost`/`symbology.resolve`, `GET` for `get_dataset_range`. We request `encoding=dbn&compression=none` (billing is by uncompressed DBN size: 56 bytes per OHLCV record) and send `start`/`end` as UNIX nanoseconds. A 4xx is never retried; 429/5xx are (nothing is billed for an error status). No bar exists for a minute without trades. `ohlcv-1d` is stamped by UTC date, which is why we never buy it.
- **History bounds:** `history_with` refuses requests that would need more than 500,000 source bars; the gateway should page by screen.
