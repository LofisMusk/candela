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

## Bar time conventions

Shared by every provider and part of the API (implemented by `candela_model::BarAligner`):

- Intraday bars open at the start of the session they belong to and step by the bar length (a 60-minute US stock bar opens at 09:30, 10:30, …; crypto bars step from UTC midnight). Bars outside the regular session are dropped.
- Daily bars are stamped at 00:00 exchange time of the trading date; for overnight sessions (CME Globex `1700-1600`) the trading date is the day the session closes.
- Weekly bars start on Monday, monthly bars on the 1st, both at 00:00 exchange time.
- Holidays are not modelled: missing days simply have no bar.

Symbols are namespaced as `PROVIDER:TICKER` (e.g. `BINANCE:BTCUSDT`, `ALPACA:AAPL`, `YAHOO:ES=F`), with a display alias layer (`NASDAQ:AAPL` → resolves to the configured provider).
