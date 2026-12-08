# Market data providers

Candela uses **free** data. Each user enters their **own** API keys in Settings → Data providers. Keys are stored encrypted on the server, which uses them to fetch data for that user. Shared server-wide keys are possible as an admin option but are **not** the default: exchange data licenses usually forbid redistribution.

## v1 providers (decided; Coinbase follows)

| Provider | Markets | Key needed | Real-time | History | Notes |
|---|---|---|---|---|---|
| **Binance** | Crypto spot + USDⓈ-M perpetual and dated futures | No (public market data) | Yes (WebSocket) | Full, all intervals | Not available in some regions (e.g. binance.com in the US); fall back to Coinbase there. Perpetuals are `BINANCE:BTCUSDT.P`. |
| **Coinbase** (Advanced Trade) | Crypto spot | No for public market data | Yes | Candles with pagination | Planned after v1. |
| **Alpaca** (free "Basic" plan) | US stocks and ETFs | Yes (free account) | Yes, IEX exchange only (not the full consolidated tape) | Since 2016; we request the IEX feed | Volume reflects IEX only. One stream connection per key. |
| **Yahoo Finance** (unofficial) | Stocks worldwide, indices, futures (CME/CBOT/NYMEX/COMEX), FX | No | Delayed (often 10–20 min for futures); polled every 15 s | Daily: decades; intraday: 1m ≈ 30 days, ≤ 30m ≈ 60 days, 60m ≈ 2 years | Unofficial and may break or rate-limit at any time; best-effort fallback only. |

Candidates for later: Finnhub, Twelve Data, Tiingo, Polygon/Massive free tiers, Kraken, Bybit, OKX.

## What "free" means in practice

- **US futures (CME group):** there is no official free real-time or delayed API. Yahoo is the practical option (delayed).
- **US stocks real-time:** IEX-only prices via Alpaca. Accurate enough for charting, but not the full consolidated market.
- **History:** better than expected: daily bars go back decades (Yahoo), intraday stocks to 2016 (Alpaca), crypto to listing (Binance).

## Provider contract (summary; full spec in `crates/market/AGENTS.md`)

- `search(query) -> [Instrument]`
- `history(symbol, timeframe, from, to) -> [Bar]` (paginated internally, rate-limit aware)
- `subscribe(symbols, trades, quotes, bars) -> Stream<Trade | Quote | Bar{closed}>`
- Capabilities declared per provider: native timeframes, history depth limits, realtime/delay, quotes, needs key.
- Timeframes a provider lacks (2h on Alpaca, 3h on Binance, weekly on Yahoo, …) are resampled on the server from the largest compatible native timeframe.

## Server gateway behaviour

Client contract: [api-market.md](api-market.md).

- **Which instance serves a symbol.** Binance and Yahoo: one shared instance per server. Alpaca: one instance per user key pair. A user without Alpaca keys asking for `ALPACA:X` is served `YAHOO:X` (share classes `BRK.B` → `BRK-B`), and responses name that `source`.
- **Bar cache.** Closed bars are stored in PostgreSQL per *source* symbol and timeframe, with the time ranges known to be complete, and shared between users. A bar counts as closed once its maximum length (exact for intraday, end of the trading date for daily, generous for multi-day, 31 days per month) plus 2 minutes, plus the feed delay for delayed providers, has passed. Newer bars always come from the provider. Users who fall back to Yahoo never read Alpaca bars that someone else fetched with their key.
- **Real time.** One upstream subscription per symbol (trades, quotes, 1-minute bars), shared by all subscribers; every timeframe is built on the server from it. Second timeframes are built from trades. Alpaca's minute bars arrive after the minute closed, so trades newer than the last minute bar keep the forming bar live in between. A new timeframe is seeded from history (the current bucket's minute bars, or for daily and longer the forming bar; the latter misses at most one minute of volume). Upstream streams that end are re-subscribed with backoff (1 s doubling to 60 s); when the last subscriber leaves, the upstream subscription ends.

## Bar time conventions

Shared by every provider and part of the API (implemented by `candela_model::BarAligner`):

- Intraday bars open at the start of the session they belong to and step by the bar length (a 60-minute US stock bar opens at 09:30, 10:30, …; crypto bars step from UTC midnight). Bars outside the regular session are dropped.
- Daily bars are stamped at 00:00 exchange time of the trading date; for overnight sessions (CME Globex `1700-1600`) the trading date is the day the session closes.
- Weekly bars start on Monday, monthly bars on the 1st, both at 00:00 exchange time.
- Holidays are not modelled: missing days simply have no bar.

Symbols are namespaced as `PROVIDER:TICKER` (e.g. `BINANCE:BTCUSDT`, `ALPACA:AAPL`, `YAHOO:ES=F`), with a display alias layer (`NASDAQ:AAPL` → resolves to the configured provider).
