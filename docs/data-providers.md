# Market data providers

Candela uses **free** data. Each user enters their **own** API keys in Settings → Data providers. Keys are stored encrypted on the server, which uses them to fetch data for that user. Shared server-wide keys are **not** the default: exchange data licenses usually forbid redistribution. The one exception is [Databento](#databento-server-wide-history), a paid source of CME futures and US stock history the operator may enable with one server-wide key and a monthly budget.

## v1 providers (decided; Coinbase follows)

| Provider | Markets | Key needed | Real-time | History | Notes |
|---|---|---|---|---|---|
| **Binance** | Crypto spot + USDⓈ-M perpetual and dated futures | No (public market data) | Yes (WebSocket) | Full, all intervals | Not available in some regions (e.g. binance.com in the US); fall back to Coinbase there. Perpetuals are `BINANCE:BTCUSDT.P`. |
| **Coinbase** (Advanced Trade) | Crypto spot | No for public market data | Yes | Candles with pagination | Planned after v1. |
| **Alpaca** (free "Basic" plan) | US stocks and ETFs | Yes (free account) | Yes, IEX exchange only (not the full consolidated tape) | Since 2016; we request the IEX feed | Volume reflects IEX only. One stream connection per key. |
| **Databento** (server-wide, optional) | CME futures, US stocks and ETFs | One server-wide key in `.env` (paid, monthly budget) | No (recent bars and live from Yahoo) | Minute bars bought on demand and cached; see [below](#databento-server-wide-history) | Off without `CANDELA_DATABENTO_API_KEY`. |
| **Yahoo Finance** (unofficial) | Stocks worldwide, indices, futures (CME/CBOT/NYMEX/COMEX), FX | No | Delayed (often 10–20 min for futures); polled every 15 s | Daily: decades; intraday: 1m ≈ 30 days, ≤ 30m ≈ 60 days, 60m ≈ 2 years | Unofficial and may break or rate-limit at any time; best-effort fallback only. |

Candidates for later: Twelve Data, Tiingo, Polygon/Massive free tiers, Kraken, Bybit, OKX.

## What "free" means in practice

- **US futures (CME group):** there is no official free real-time or delayed API. Yahoo is the practical option (delayed).
- **US stocks real-time:** IEX-only prices via Alpaca. Accurate enough for charting, but not the full consolidated market.
- **History:** better than expected: daily bars go back decades (Yahoo), intraday stocks to 2016 (Alpaca), crypto to listing (Binance).

## Exchange symbols (one symbol per market)

Users pick **markets**, not providers: `CME:NQ1!` is the Nasdaq-100 E-mini front month whichever provider serves it. Decided by the owner (Dec 2026): futures and US stocks get exchange symbols; the provider symbols stay available and are listed after them in search.

- **Names.** Futures: `<EXCHANGE>:<ROOT><n>!`, the n-th continuous contract (calendar roll): `CME:NQ1!` front month, `CME:NQ2!` the next, `COMEX:GC1!`, `NYMEX:CL1!`, `CBOT:ZN1!`. The prefix must be the product's exchange (`CME:GC1!` is unknown: gold is COMEX); roots and exchanges come from the Databento catalog. US stocks and ETFs: `NASDAQ:AAPL`, `NYSE:BRK.B`, `ARCA:SPY`, `AMEX:…`, `BATS:…` (Nasdaq-style share classes). Any of these prefixes names the same stock; search uses the listing exchange. Code: `candela_market::exchange`.
- **Recent bars and live data** come from the provider with the freshest free data: Yahoo for front-month futures (`NQ=F`, delayed); for stocks the user's own Alpaca keys when stored, else Yahoo. That provider's stream also carries the live updates, labelled with the exchange symbol.
- **Older bars** come from [Databento](#databento-server-wide-history), where the recent provider's history of the requested timeframe ends: Yahoo keeps 1m bars for about 30 days, ≤ 30m and 90m for 60, 60m for 730 (`Capabilities::history_start`). The switch happens a day inside that window, at the open of the bar containing that instant, so no bar is built from two sources. Daily and longer bars have no age limit on Yahoo or Alpaca and never switch. A server without a Databento key serves exchange symbols from the free provider alone (as deep as it goes).
- **Second and later months** (`NQ2!`) have no Yahoo series: they come from Databento alone (history only, no live updates) and are refused (`422 unsupported`) and not offered in search without a Databento key.
- **Metadata** (`GET /symbols/resolve`): futures take the catalog's (real tick size, Chicago time, Globex or grains hours, name "E-mini Nasdaq-100 Futures"); stocks the serving provider's, renamed to the exchange symbol and exchange.

## Databento (server-wide history)

[Databento](https://databento.com) sells exchange-grade history by the byte. Candela uses it for **history only**, for CME futures and US stocks/ETFs, so that everyone on the server gets real minute bars where Yahoo has only weeks of intraday data. Crypto stays on Binance/Coinbase. Decided by the owner (Dec 2026).

- **One server-wide key** (`CANDELA_DATABENTO_API_KEY` in the server's `.env`): a deliberate exception to "each user brings their own keys", because it is paid per request and a small group shares one account. No key = the provider is off (`DATABENTO:` symbols answer `422 unsupported`, nothing else changes). The key is never logged or returned.
- **Monthly budget** (`CANDELA_DATABENTO_MONTHLY_BUDGET_USD`, default 10, UTC calendar months). Before every billable request the server asks `metadata.get_cost` (free) and refuses when the quote is more than what is left; the web app then shows "Databento budget for this month used up" (`402 databento_budget_exceeded`). Every purchase is recorded (`databento_requests`: quote, actual cost, bytes, user), and admins (`CANDELA_ADMINS`) see the month-to-date spend in Settings → Account (`GET /api/v1/admin/databento`).
- **Datasets.** CME Globex futures: `GLBX.MDP3`. US stocks and ETFs: `EQUS.MINI` (configurable with `CANDELA_DATABENTO_EQUITY_DATASET`). Why `EQUS.MINI`: it is Databento's consolidated US equities product with `ohlcv-1m` bars, and the cheapest one that covers every US venue. `EQUS.SUMMARY` has daily bars only (stamped by UTC date, which we cannot use), `XNAS.ITCH` goes back further (May 2018) but holds Nasdaq trades only, and `EQUS.SIP` is the full tape at a higher price with gaps before mid-2026. The catch: `EQUS.MINI` history is shorter (it starts around 2023; check Databento's dataset page, not verified here), so older equity bars still come from Alpaca/Yahoo. An operator who wants Nasdaq-only history back to 2018 can set `XNAS.ITCH`.
- **Only `ohlcv-1m` is bought.** Every other timeframe is resampled on the server from those minutes with the instrument's regular session: CME bars roll at 17:00 Chicago time (Globex `1700-1600`, grains `1900-0745,0830-1320`), US equities use 09:30–16:00 New York; daily bars follow the [bar time conventions](#bar-time-conventions). Databento's own `ohlcv-1d` is stamped by UTC date, so it is never used.
- **Cache.** Minutes are cached in `bars_cache` like any other source and shared by everyone; whole UTC days are marked complete (days without trades too, so holidays are never bought twice). A gap is bought in day-aligned chunks of at most 31 days; concurrent requests for one symbol wait for a single purchase. Only closed days are bought: up to the start of the UTC day in which the dataset's available range ends (`metadata.get_dataset_range`).
- **Lookback cap per request**, so one scroll cannot spend the budget: 14 days of minutes for ≤ 5-minute charts, 62 days for ≤ 30-minute, 400 days for other intraday, 2 years for daily and 4 years for weekly/monthly before the request's `to`. Scrolling further back buys the next page. Chosen by the implementer; tell the owner if they hurt.
- **Recent bars and live data come from Yahoo** (the "companion"): `ES=F` for front-month continuous contracts, `ESZ26.CME` for outrights, the stock ticker for equities. So **futures are live only as Yahoo's delayed quote** (often 10–20 min, polled every 15 s); Databento's live feed is out of scope. Non-front continuous contracts (`ES.c.1`) have history only. Equities use Yahoo rather than the user's Alpaca keys, because Alpaca allows one stream per key and that stream already serves `ALPACA:` symbols.

Symbols: `DATABENTO:ES.c.0` (front month, calendar roll), `DATABENTO:ES.v.0` (volume roll), `DATABENTO:ES.n.0` (open-interest roll), `DATABENTO:ESZ6` (an outright, one-digit year), `DATABENTO:AAPL`, `DATABENTO:BRK.B`. The futures catalog (ES, MES, NQ, MNQ, RTY, M2K, YM, MYM, CL, MCL, NG, RB, HO, GC, MGC, SI, HG, PL, the Treasury futures, grains, the FX majors, BTC, MBT, ETH) lives in `crates/market/src/databento/catalog.rs` with tick sizes and hours.

**Search and routing order.** `GET /symbols` lists [exchange symbols](#exchange-symbols-one-symbol-per-market) first: futures matching the query (`NQ1!`, a root or a name) plus one per market behind the providers' hits (Yahoo `NQ=F`, Databento `NQ.c.0`, Yahoo or Alpaca US stocks on a known exchange), exact matches first. Then come the providers' own symbols: Binance, Alpaca (with keys), Yahoo, then Databento (when configured), exact ticker matches first. Databento adds the continuous front contracts (`ES.c.0`, `ES.v.0`) for a matching root or name, an outright for a contract code (`ESZ6`), and a US equity ticker after `symbology.resolve` confirms it (free, cached a day). Provider symbols are not re-routed: `ALPACA:AAPL`, `YAHOO:ES=F` and `DATABENTO:ES.c.0` each use only their own provider (plus the Yahoo companion for Databento's recent bars).

## Logos

Coins and companies get their logo in the watchlist and the symbol search. Decided by the owner (Dec 2026): the **server** fetches logos and caches them, and browsers contact no third party, **with one exception: Elbstream** (decided later the same month, after seeing the trade-offs below); without a logo the letter stays. Indices and US Treasuries get [badges drawn by us](#drawn-badges). No TradingView logos. API: [api-market.md](api-market.md#logos); operator settings: [self-hosting.md](self-hosting.md#logos).

| Source | For | Key | Terms (read 2026-12-22) |
|---|---|---|---|
| [web3icons](https://github.com/0xa3k5/web3icons) | Coins (about 1,800) | No | MIT, notice below. The server downloads single files of the npm package `@web3icons/core` (a fixed version) from jsDelivr, which is [free for any use without a request limit](https://www.jsdelivr.com/terms/terms-of-use). |
| [logo.dev](https://www.logo.dev) | US and foreign stocks, ETFs, coins web3icons lacks | `CANDELA_LOGO_DEV_SECRET_KEY`, optional | Storing logos on one's own server is [allowed on every plan through its API](https://www.logo.dev/docs/platform/self-hosting) (not by copying its image CDN). [Not allowed](https://www.logo.dev/docs/platform/fair-use): offering a logo service or proxying its API to others, hence the sign-in on our endpoint. [Attribution](https://www.logo.dev/docs/platform/attribution) is asked of commercial projects on the free plan only; Candela is non-commercial. [Terms](https://www.logo.dev/legal/terms). |
| [Elbstream](https://elbstream.com/logos), free plan | US and foreign stocks, ETFs, currency pairs, futures on one commodity or currency | No | Loaded by the **browser**, straight from `api.elbstream.com`: the free plan allows no proxy and no copies. A visible link "Logos by Elbstream" of at least 12 pt on every page with such a logo. Read 2026-12-23: [docs](https://elbstream.com/docs); open points [below](#elbstream). |

- Order: web3icons for coins, then logo.dev if the operator set its key, then Elbstream. While logo.dev may still have a logo, Elbstream is not used.
- CME futures on a coin (`CME:BTC1!`, `CME:MBT1!`, `CME:ETH1!`, Yahoo's `BTC=F`, `MET=F`, …) show the coin's logo.
- Index and rate futures and most indices have a [drawn badge](#drawn-badges). Grain futures and the other indices have no logo. Tokenised stocks and many new coins have none in web3icons.
- Logos stay trademarks of their owners; Candela only uses them to tell symbols apart.
- **Credits:** logo.dev's free plan has 500 API credits a month, a logo costs 2, so about 250 new logos a month for the whole server; unknown tickers are free, and an empty account answers `402`, never a bill. A logo is bought once per company and kept for 90 days. Search results cost nothing unless a ticker typed in full stays for a second.
- **What web3icons and logo.dev see:** the server's address, `candela-server/<version>` and the ticker of a coin or company. Nothing about users.
- **Updating web3icons:** change the version in `WEB3ICONS_URL` (`server/src/config.rs`) and check a few coins; files are JavaScript modules with one SVG string, which the server cuts out as text. The GitHub repository is not used: it is larger than jsDelivr accepts, so some files answer `403`.

### Drawn badges

White digits on a coloured disc, drawn for this project (no font, nothing traced). They need no request and no credit. All contracts, micros and the index itself look the same.

| Badge | Market | Futures | Yahoo |
|---|---|---|---|
| 500, red | S&P 500 | `ES`, `MES` | `^GSPC`, `^SPX` |
| 100, blue | Nasdaq-100 | `NQ`, `MNQ` | `^NDX` |
| 30, teal | Dow Jones Industrial Average | `YM`, `MYM` | `^DJI` |
| 2K, purple | Russell 2000 (four digits do not fit) | `RTY`, `M2K` | `^RUT` |
| 225, magenta | Nikkei 225 | `NKD` (Yahoo only) | `^N225` |
| 40, ochre | DAX | | `^GDAXI` |
| 50, indigo | Euro Stoxx 50 | | `^STOXX50E` |
| 200, green | S&P/ASX 200 | | `^AXJO` |
| 2Y, 5Y, 10Y, 30Y, slate | US Treasuries, by the years of the bond | `ZT`; `ZF`; `ZN`, `TN`; `ZB`, `UB` | `^FVX`, `^TNX`, `^TYX` (yields) |

- **One number, one index.** The FTSE 100, CAC 40, Nifty 50 and Sensex 30 keep the letter, because their number already means another index here. `^IXIC` is the Nasdaq Composite, not the 100, and keeps it too.
- **Grains** (`ZC`, `ZS`, `ZW`, `ZL`, `ZM`) keep the letter: they have no number, and pictures of them are not told apart at 18 px.
- **Where it is decided:** `apps/web/src/ui/marketBadge.ts`, not the server: an answer from there would come after the letter, and only while the server can be reached. Nor in a crate for now: the web app has its Rust engine only once the chart has loaded. The file has no imports, so a native app can generate its tables and drawings from it, as `apps/linux/scripts/generate.mjs` does for the icons; the rules for spellings are the four patterns in `CONTRACT`, and `marketBadge.test.ts` lists symbols to check them with.

### Elbstream

- **What Elbstream sees:** each user's IP address and browser, and the tickers on their screen while they look at them. No referrer, no account, nothing else from Candela. The web app loads a logo only when its row is in view.
- **Only certain matches** (`server/src/logos/elbstream.rs`), because a wrong logo is worse than a letter. A bare ticker is not certain: `SAN` gives Sanofi, `MC` LVMH, `CON` Continental. So US stocks are asked for with their exchange (`SAN?exchange=NYSE`), foreign ones with Yahoo's suffix (`SAP.DE`), and whatever has neither keeps the letter. Checked on 2026-12-23 against the pictures Elbstream has for the ISIN: 28 of 29 US tickers (the last one is another picture of the same company) and 22 of 22 foreign ones were the same.
- **Open risks:**
  - The [terms](https://elbstream.com/terms) say the service is "intended for business customers only", while the pricing page offers the free plan "for websites, side projects". Candela is a private, non-commercial project. The owner accepted this; nobody has asked Elbstream.
  - The pricing page asks banks, brokers and fintechs for a licence in customer-facing apps. Candela has paper trading only and no customers. A public or commercial server should ask Elbstream first or switch it off.
  - The `exchange` parameter works but is not in their documentation. If it went away, a bare US ticker could show a company of the same ticker abroad. The documented ways to name a US company, ISIN and CIK, need a table that Candela does not have.
- **On by default** (provisional). `CANDELA_ELBSTREAM_LOGOS=false` switches off only Elbstream, `CANDELA_LOGOS=false` all logos: [self-hosting.md](self-hosting.md#logos).

Not chosen: `spothq/cryptocurrency-icons` (CC0, but not updated since 2022: most coins since then are missing), AllInvestView (a visible link on every page, domain lookup only), `nvstly/icons` and `davidepalazzo/ticker-logos` (no clear licence), `Cryptofonts/cryptoicons` (GPL).

web3icons licence notice:

> MIT License. Copyright (c) 2024 0xa3k5
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## Event calendar

Economic releases, central bank meetings and company earnings. Decided by the owner (Dec 2026). API: [api-calendar.md](api-calendar.md); operator settings: [self-hosting.md](self-hosting.md#event-calendar).

| Source | For | How | Terms (read 2026-12-23) |
|---|---|---|---|
| Federal Reserve Board | FOMC, statistics, speeches | [`calendar.json`](https://www.federalreserve.gov/json/calendar.json), once a day | [Public domain](https://www.federalreserve.gov/disclaimer.htm); cite the Board |
| BEA | US GDP, income, trade | `release_dates.json`, once a day | [Free to use](https://www.bea.gov/help/faq/147); a citation is appreciated |
| Eurostat | EU and euro area statistics | iCalendar feed, once a day | [CC BY 4.0](https://ec.europa.eu/eurostat/help/copyright-notice): name the source and say what was changed |
| BLS | US jobs and prices | **List in the repository**: the site refuses scripts, and we do not work around that | [Public domain](https://www.bls.gov/opub/copyright-information.htm) |
| ECB | Rate decisions | **List in the repository**, read from the [Governing Council calendar](https://www.ecb.europa.eu/press/calendars/mgcgc/html/index.en.html) | [Free use](https://www.ecb.europa.eu/services/using-our-site/disclaimer/html/index.en.html) if the information stays accurate, the ECB is cited, and changes are stated |
| [Finnhub](https://finnhub.io) | Company earnings | API, **each user's own free key** | [Personal use, no sharing with others; delete the data when the subscription ends](https://finnhub.io/terms-of-service) |

- The app names the sources under the list and says that selection, titles and importance are Candela's.
- **Public sources** are fetched by the server about once a day and shared by all users. The last good copy is kept in `$CANDELA_DATA_DIR/calendar`; a source that fails is named in the app with the time since when.
- **The Fed's file lists FOMC meetings only some months ahead.** For months without one, the meetings come from a list read from the Fed's [FOMC calendar page](https://www.federalreserve.gov/monetarypolicy/fomccalendars.htm).
- **None of these sources has forecasts, previous values or results of economic releases**, so Candela shows none.
- **Finnhub data belongs to one user.** It is kept in memory only, per user, for an hour at a time, never served to anyone else, and dropped when the key is replaced or removed. Only `/calendar/earnings` is used (not its economic calendar or dividends). A user's cache sends at most 45 of the 60 requests a minute that the free plan allows, and waits after a `429`.
- **Rows per answer:** [Finnhub's documentation](https://finnhub.io/static/swagger.json) names no limit. To be safe, a week whose answer has 500 rows or more, or a multiple of 50, is asked for again day by day. If Finnhub cuts a single day, companies are missing without a notice.
- Finnhub was built against its documented fields and **has not been tried with a real key**.
- **What the services see:** the server's address and `candela-server/<version>`; Finnhub also the user's key (in a header, never in an address).

Not allowed or not chosen: ForexFactory (its terms forbid copying the calendar), FRED (its API terms forbid storing), scraping of any site, anything from TradingView. Dividends and splits (through the user's Alpaca key) are not built.

### Renewing the lists (every year)

`server/src/calendar/data/` has three lists that somebody must renew, best in November or December when the next year is published. From 60 days before a list ends, the server logs a warning and the app shows a note.

| File | Page to read |
|---|---|
| `bls.json` | <https://www.bls.gov/schedule/> (the year's full list) |
| `fomc.json` | <https://www.federalreserve.gov/monetarypolicy/fomccalendars.htm> |
| `ecb.json` | <https://www.ecb.europa.eu/press/calendars/mgcgc/html/index.en.html> |

1. Open the page **in a browser** and read the dates by hand or with an assistant that uses a browser. Do not fetch BLS from code.
2. Add the new dates, drop past years, and set `read_on` to the day you read the page. `name` must be a name from `server/src/calendar/releases.rs`. `time` is New York time (`HH:MM`); leave it out when only the day is known. The text next to a date is the period or meeting.
3. Run `cargo test -p candela-server --lib calendar`. The test of the built-in lists checks a few known dates: update it too.
4. Compare a month with the official pages. This reads the live sources and prints 32 days (no database needed):

   ```bash
   CALENDAR_FROM=2028-01-01 cargo test -p candela-server --lib live_sources -- --ignored --nocapture
   ```

## Provider contract (summary; full spec in `crates/market/AGENTS.md`)

- `search(query) -> [Instrument]`
- `history(symbol, timeframe, from, to) -> [Bar]` (paginated internally, rate-limit aware)
- `subscribe(symbols, trades, quotes, bars) -> Stream<Trade | Quote | Bar{closed}>`
- Capabilities declared per provider: native timeframes, history depth limits, realtime/delay, quotes, needs key.
- Timeframes a provider lacks (2h on Alpaca, 3h on Binance, weekly on Yahoo, …) are resampled on the server from the largest compatible native timeframe.

## Server gateway behaviour

Client contract: [api-market.md](api-market.md).

- **Which instance serves a symbol.** Binance and Yahoo: one shared instance per server. Alpaca: one instance per user key pair. A user without Alpaca keys asking for `ALPACA:X` is served `YAHOO:X` (share classes `BRK.B` → `BRK-B`), and responses name that `source`.
- **Providers that do not answer.** A request fails after at most about 9 s, waiting for the rate limit and retries included. After two attempts without an answer the server stops asking that host for 5 s to 60 s and tells callers at once, then tries again with one request. Binance's spot and futures APIs are separate hosts, so one works while the other is down. Limits and reasons: [crates/market/AGENTS.md](../crates/market/AGENTS.md#slow-and-dead-providers).
- **Symbol lists** of Binance and Alpaca are kept in memory and refreshed in the background; the server loads Binance's when it starts. New listings appear within an hour on Binance and a day on Alpaca.
- **Bar cache.** Closed bars are stored in PostgreSQL per *source* symbol and timeframe, with the time ranges known to be complete, and shared between users. A bar counts as closed once its maximum length (exact for intraday, end of the trading date for daily, generous for multi-day, 31 days per month) plus 2 minutes, plus the feed delay for delayed providers, has passed. Newer bars always come from the provider. Users who fall back to Yahoo never read Alpaca bars that someone else fetched with their key.
- **Real time.** One upstream subscription per symbol (trades, quotes, 1-minute bars), shared by all subscribers; every timeframe is built on the server from it. Second timeframes are built from trades. Alpaca's minute bars arrive after the minute closed, so trades newer than the last minute bar keep the forming bar live in between. A new timeframe is seeded from history (the current bucket's minute bars, or for daily and longer the forming bar; the latter misses at most one minute of volume). Upstream streams that end are re-subscribed with backoff (1 s doubling to 60 s); when the last subscriber leaves, the upstream subscription ends.

## Bar time conventions

Shared by every provider and part of the API (implemented by `candela_model::BarAligner`):

- Intraday bars open at the start of the session they belong to and step by the bar length (a 60-minute US stock bar opens at 09:30, 10:30, …; crypto bars step from UTC midnight). Bars outside the regular session are dropped.
- Daily bars are stamped at 00:00 exchange time of the trading date; for overnight sessions (CME Globex `1700-1600`) the trading date is the day the session closes.
- Weekly bars start on Monday, monthly bars on the 1st, both at 00:00 exchange time.
- Holidays are not modelled: missing days simply have no bar.

Symbols are namespaced as `PROVIDER:TICKER` (e.g. `BINANCE:BTCUSDT`, `ALPACA:AAPL`, `YAHOO:ES=F`), with a display alias layer (`NASDAQ:AAPL` → resolves to the configured provider).
