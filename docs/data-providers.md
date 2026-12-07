# Market data providers

Candela uses **free** data. Each user enters their **own** API keys in Settings → Data providers. Keys are stored encrypted on the server, which uses them to fetch data for that user. Shared server-wide keys are possible as an admin option but are **not** the default: exchange data licenses usually forbid redistribution.

## v1 providers (proposed; see open decision #5 in the roadmap)

| Provider | Markets | Key needed | Real-time | History | Notes |
|---|---|---|---|---|---|
| **Binance** | Crypto spot (+ USDⓈ-M futures) | No (public market data) | Yes (WebSocket) | Full, all intervals | Not available in some regions (e.g. binance.com in the US); fall back to Coinbase there. |
| **Coinbase** (Advanced Trade) | Crypto spot | No for public market data | Yes | Candles with pagination | |
| **Alpaca** (free "Basic" plan) | US stocks and ETFs | Yes (free account) | Yes, IEX exchange only (not the full consolidated tape) | Since 2016; recent SIP data delayed ~15 min | Volume reflects IEX only for real-time. |
| **Yahoo Finance** (unofficial) | Stocks worldwide, indices, futures (CME/CBOT/NYMEX/COMEX), FX | No | Delayed (often 10–20 min for futures) | Daily: decades; intraday: limited windows (e.g. 1m for ~7 days) | Unofficial and may break or rate-limit at any time; best-effort fallback only. |

Candidates for later: Finnhub, Twelve Data, Tiingo, Polygon/Massive free tiers, Kraken, Bybit, OKX.

## What "free" means in practice

- **US futures (CME group):** there is no official free real-time or delayed API. Yahoo is the practical option (delayed).
- **US stocks real-time:** IEX-only prices via Alpaca. Accurate enough for charting, but not the full consolidated market.
- **History:** better than expected: daily bars go back decades (Yahoo), intraday stocks to 2016 (Alpaca), crypto to listing (Binance).

## Provider contract (summary; full spec in `crates/market/AGENTS.md`)

- `search(query) -> [Instrument]`
- `history(symbol, timeframe, from, to) -> [Bar]` (paginated internally, rate-limit aware)
- `subscribe(symbols, timeframe) -> Stream<Tick | BarUpdate>`
- Capabilities declared per provider: supported timeframes, max history per timeframe, delay, needs key.

Symbols are namespaced as `PROVIDER:TICKER` (e.g. `BINANCE:BTCUSDT`, `ALPACA:AAPL`, `YAHOO:ES=F`), with a display alias layer (`NASDAQ:AAPL` → resolves to the configured provider).
