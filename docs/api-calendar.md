# Event calendar API (client contract)

Scheduled economic releases, central bank meetings and company earnings. The endpoint is under `/api/v1`, needs `Authorization: Bearer <access token>` and is in the OpenAPI document (tag `calendar`). Errors are problem documents as in [api-auth.md](api-auth.md#errors). Sources, their terms and the yearly renewal of the built-in lists: [data-providers.md](data-providers.md#event-calendar).

## `GET /calendar`

| Query | Meaning |
|---|---|
| `from`, `to` | `YYYY-MM-DD`, both included, at most 62 days |
| `kinds` | Comma-separated: `macro` (statistics and central banks), `speeches` (Fed speeches and testimony), `earnings`. Default `macro,earnings` |

```json
{
  "from": "2027-01-25", "to": "2027-01-31",
  "events": [
    { "id": "bea:gdp:2027-01-28", "kind": "release", "title": "GDP", "detail": null, "region": "us",
      "importance": "high", "time": 1801143000000, "date": "2027-01-28", "source": "bea" }
  ],
  "sources": [
    { "id": "bls", "name": "U.S. Bureau of Labor Statistics", "url": "https://www.bls.gov/schedule/", "state": "ok",
      "updated_at": 1797897600000, "failing_since": null, "covers_until": "2027-12-16", "ends_soon": false }
  ],
  "earnings": {
    "state": "ok", "source_name": "Finnhub", "source_url": "https://finnhub.io", "updated_at": 1801000000000,
    "items": [
      { "symbol": "AAPL", "date": "2027-01-28", "session": "after_close", "year": 2027, "quarter": 1,
        "eps_estimate": 2.7, "eps_actual": null, "revenue_estimate": 138000000000, "revenue_actual": null }
    ]
  }
}
```

(The figures are made up.) Wrong or missing parameters give `422 validation_failed` (`from`, `to`, `kinds`) or `400 bad_request`. The answer has `Cache-Control: private, no-store`. **A source that fails never fails the request**: show what there is and say what is missing.

### Events

- `time` is UTC milliseconds, or `null` when the source gives only a date. `date` is the date at the source (New York for US sources). **Group events with a `time` by the user's own timezone**, the others by `date`. An event late in the day can move to the next day for the user, so ask for one day more on both sides.
- `kind`: `release` (statistics), `policy` (central bank decisions, press conferences, minutes, reports), `speech`.
- `detail`: the period or meeting it is about, or a speech's subject.
- **No forecasts, previous values or results**: none of the sources has them, so there are no fields for them.
- Dates change. `id` stays the same for one release on one day; a postponed release gets a new one.

### Sources

`sources` has every source of `events` (empty when only earnings were asked for). Their terms ask to be named: show `name`, with a link to `url`, next to the events.

| `state` | Meaning |
|---|---|
| `ok` | Up to date |
| `stale` | The last refresh failed; its events are from `updated_at`, failing since `failing_since` |
| `unavailable` | Never loaded; its events are missing |
| `loading` | First fetch on its way: ask again in a few seconds |
| `off` | Switched off on this server (`CANDELA_CALENDAR_SOURCES=false`) |

`covers_until` is the last date of a list built into the server (`bls`, `ecb`, and the meetings of `fed`); later dates are missing, not free of events. `ends_soon` is true from 60 days before: tell the user that the server needs an update.

### Earnings

Fetched with the **caller's own Finnhub key** and never shown to another user. `null` when `kinds` has no `earnings`.

| `state` | Meaning |
|---|---|
| `ok` | Complete, as far as the server can tell |
| `no_key` | The user has no key: Settings → Data providers ([api-market.md](api-market.md#provider-keys-settings--data-providers)) |
| `key_rejected` | Finnhub refuses the stored key |
| `rate_limited` | Too many requests; `items` may be incomplete, try again in a minute |
| `unavailable` | Finnhub does not answer; `items` may be old or incomplete |

- `symbol` is a US ticker without an exchange (`BRK.B`). `date` is a day in New York; `session` is `before_open`, `during_market`, `after_close`, or `null` when not known.
- Every figure can be `null`. Amounts are US dollars; EPS and revenue are non-GAAP (says Finnhub).
- The free plan reaches about one month back.
- Finnhub documents no limit on the rows of an answer. The server asks again day by day when a week's answer is long or has a round number of rows; a single day that is cut cannot be noticed.

## What is shown, and its importance

Sources publish far more than traders look at, so the server keeps a fixed list (`server/src/calendar/releases.rs`; change it together with this table). The importance is Candela's own judgement of how much a release usually moves markets, not the source's.

| Source | High | Medium | Low |
|---|---|---|---|
| Federal Reserve | FOMC rate decision; FOMC press conference | FOMC minutes; Industrial production | Beige Book; Consumer credit; Fed balance sheet (H.4.1); Money stock (H.6); Senior loan officer survey; Financial accounts (Z.1) |
| BEA | GDP; Personal income and outlays (PCE) | International trade | Corporate profits; International transactions |
| BLS | Employment situation (payrolls); Consumer price index (CPI) | Producer price index (PPI); Job openings (JOLTS); Employment cost index | Import and export prices; Productivity and costs, preliminary; Productivity and costs, revised |
| Eurostat | Inflation, flash estimate (HICP); GDP, preliminary flash estimate | Inflation (HICP); GDP and employment, flash estimate; Unemployment; Industrial production; Retail trade | GDP main aggregates and employment; Industrial producer prices; International trade in goods; Labour cost index; Production in construction; Services production |
| ECB | ECB rate decision | – | – |

Speeches and testimony (Federal Reserve) are always low.
