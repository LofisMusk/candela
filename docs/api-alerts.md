# Alerts API (client contract)

Alerts run on the server, on live market data, whether or not any client is open. An alert watches one symbol on one timeframe, with either a **price condition** or a **Pine script** (`alertcondition()` or `alert()`), and notifies the user over the channels they pick ([api-notifications.md](api-notifications.md)). REST endpoints are under `/api/v1`, need `Authorization: Bearer <access token>` and are in the OpenAPI document (tag `alerts`). Errors are problem documents as in [api-auth.md](api-auth.md#errors).

There is no limit on the number of alerts per user. Notifications are rate-limited per user (30 in a burst, then one every 6 s); triggers above that are still logged.

## Endpoints

| Request | Success |
|---|---|
| `POST /alerts` `CreateAlert` | `201 Alert`; the alert is `active` at once |
| `GET /alerts` | `200 { alerts: [Alert] }`, newest first |
| `GET /alerts/{id}` | `200 Alert` |
| `PATCH /alerts/{id}` `UpdateAlert` | `200 Alert`; an active alert restarts with the new settings |
| `POST /alerts/{id}/pause` | `200 Alert` (`paused` if it was `active`, otherwise unchanged) |
| `POST /alerts/{id}/resume` | `200 Alert` (`active`, `error` cleared) |
| `DELETE /alerts/{id}` | `204`; the trigger log goes with it |
| `GET /alerts/{id}/triggers?before=&limit=` | `200 { triggers: [Trigger], next_before? }`, newest first |
| `GET /alerts/log?before=&limit=` | the same over all the user's alerts (the "Log" tab) |

Another user's alert is `404 not_found`. `limit` defaults to 50 (1–500); pass `next_before` as `before` for the next, older page.

```json
{
  "id": "5f0c…", "name": "", "symbol": "BINANCE:BTCUSDT", "timeframe": "60",
  "condition": { "type": "crossing_up", "value": 100000 },
  "frequency": "once_per_bar", "message": "",
  "channels": ["ntfy", "web_push", "unified_push"],
  "state": "active", "error": null, "expires_at": null,
  "trigger_count": 0, "last_triggered_at": null,
  "created_at": 1765200000000, "updated_at": 1765200000000
}
```

### Create and update

`CreateAlert`: `{ symbol, timeframe, condition, frequency?, name?, message?, channels?, expires_at? }`. Unknown fields are `400 bad_request`.

- `symbol`: `PROVIDER:TICKER` (canonical form in the response); checked against the provider, so an unknown symbol is `404 unknown_symbol` and a provider failure `502 provider_error`. Data comes from the same source as the user's charts ([api-market.md](api-market.md#symbols-and-data-sources)): their own Alpaca keys, or the Yahoo fallback.
- `timeframe`: Pine notation (`1`, `5`, `60`, `1D`, …). Conditions see the bars of this timeframe (like a chart on it).
- `frequency` (default `once`): see [Frequency](#frequency).
- `name` (≤ 100 characters, trimmed): the notification title. Empty = `SYMBOL: condition` (e.g. `BINANCE:BTCUSDT: Crossing Up 100000`) or, for Pine, `SYMBOL: <alertcondition title or script short title>`.
- `message` (≤ 2000 characters): the notification body, with [placeholders](pine.md#message-placeholders). Empty = generated: `Crossing Up 100000 at 100012.5` for price alerts, the `alertcondition()` message (or its title) for Pine conditions, the `alert()` messages for Pine calls. Pine `alert()` messages are always sent as the script made them.
- `channels`: any of `ntfy`, `web_push`, `unified_push`, `email`. Default: all four, the three push channels and email (owner, Dec 2026). `[]` = no notification; the trigger is still logged and sent over the WebSocket. A channel the user turned off in their notification settings is skipped.
- `expires_at` (UTC ms, in the future): the alert becomes `expired` then.

`UpdateAlert` takes the same fields, all optional; missing fields keep their value, `expires_at: null` removes the expiry. The state does not change (resume a triggered alert explicitly). Every change restarts an active alert: a Pine alert warms up again.

Validation errors are `422 validation_failed` with `field`: `symbol`, `timeframe`, `name`, `message`, `expires_at`, `condition.value`, `condition.lower`, `condition.upper`, `condition.percent`, `condition.bars`, `condition.source`, `condition.inputs`, `condition.trigger`, `condition.trigger.id`.

Pine sources may `import` libraries: the server resolves them when the condition is saved (as the alert's owner may see them) and keeps those sources with the alert; `AlertView.libraries` lists the paths (`[]` without imports). A path that cannot be imported is a `condition.source` error. See [api-scripts.md](api-scripts.md#alerts).

### Conditions

Price conditions compare the bar's `close` (the last price while the bar forms) with fixed levels. "Previous close" is the close of the previous bar of the alert's timeframe, as `ta.crossover` / `ta.crossunder` do in Pine; a bar's ticks are all compared with it.

| `type` | Fields | Holds when |
|---|---|---|
| `crossing` | `value` | `crossing_up` or `crossing_down` |
| `crossing_up` | `value` | `close > value` and previous close `<= value` |
| `crossing_down` | `value` | `close < value` and previous close `>= value` |
| `greater_than` | `value` | `close > value` |
| `less_than` | `value` | `close < value` |
| `entering_channel` | `lower`, `upper` (`lower < upper`) | `close` in `[lower, upper]`, previous close outside |
| `exiting_channel` | `lower`, `upper` | `close` outside `[lower, upper]`, previous close inside |
| `moving_up` | `percent` (> 0), `bars` (1–1000) | `close` is at least `percent` % above the close `bars` bars ago |
| `moving_down` | `percent`, `bars` | `close` is at least `percent` % below the close `bars` bars ago |
| `pine` | `source`, `inputs?`, `trigger` | see below |

Values are numbers (finite). History is loaded when an alert starts, so `crossing` and `moving_*` work from the first update.

**Pine alerts:** `{ "type": "pine", "source": "…", "inputs": { "0": 14 }, "trigger": … }`.

- `source`: Pine v6, at most 64 KiB. It must compile (otherwise `422` with one error per diagnostic, `line:column: message`) and contain an `alertcondition()` or an `alert()` call. Semantics: [pine.md](pine.md#alerts).
- `inputs`: values keyed by input id, exactly as for `compilePine` in the web build (`null` = default). Unknown ids or values of the wrong type are `422` (`condition.inputs`).
- `trigger`: `{ "type": "alert_condition", "id": 0 }` (an id from `compilePine().alertConditions`) or `{ "type": "any_alert_call" }` (any `alert()` call; each call's own `freq` is applied by the script). Several `alert()` calls on one update become one notification, messages joined by newlines.
- The script sees `syminfo.*` and `timeframe.period` as the chart does (same fields as the web app's script context), so it computes the same values. It warms up on the last 1000 bars of the timeframe before going live.
- Limits: the runtime's default limits, with a time budget of 250 ms per update. A script that exceeds them or fails at run time is **paused** with `error` = `Pine runtime error on bar N: …`. Fix the script (`PATCH`) and resume.
- Strategy order-fill alerts are not supported (see [pine.md](pine.md#not-supported-yet)).

### Frequency

| `frequency` | Fires |
|---|---|
| `once` | the first time the condition holds (on a tick or a close); the alert becomes `triggered` |
| `once_per_bar` | at most once per bar, on the first update where it holds |
| `once_per_bar_close` | only when a bar closes with the condition true (closing values) |
| `once_per_minute` | on any update where it holds, at most once per 60 s |

For `any_alert_call` the frequency applies on top of each call's `freq` (e.g. `once_per_minute` throttles a script's `alert.freq_all` calls). The last trigger is remembered across server restarts, so a restart does not fire twice on the same bar or within the minute.

A bar closes when the provider's data shows the next bar has started (as on the chart): in quiet markets the close can come late.

### States

| `state` | Meaning | Leaves it by |
|---|---|---|
| `active` | evaluated on live data | pause, trigger (`once`), expiry, runtime error |
| `paused` | stopped by the user, or by the server with `error` set | resume |
| `triggered` | a `once` alert that fired | resume |
| `expired` | `expires_at` passed | change or remove `expires_at`, then resume |

Resuming an alert whose `expires_at` has passed is `422 validation_failed` (`field: "expires_at"`).

### Triggers

```json
{ "id": 42, "alert_id": "5f0c…", "fired_at": 1765200012345, "bar_time": 1765198800000,
  "price": 100012.5, "message": "Crossing Up 100000 at 100012.5",
  "delivery": { "channels": [ { "channel": "ntfy", "status": "sent", "delivered": 1, "failed": 0, "removed": 0 } ] } }
```

`fired_at` is when it fired, `bar_time` the open time of the bar it fired on, `price` that bar's close at the time. `delivery` is the report of [`POST /notifications/test`](api-notifications.md#test-notification); `null` while the notification is being sent (retries can take some seconds) or when the alert has no channels.

The notification itself: title and body as above, `url` = `/?symbol=<symbol>&interval=<timeframe>&alert=<id>` (open the chart there), `tag` = `alert-<id>` (a newer trigger of the same alert replaces the older notification).

## Real time: WebSocket

On the market socket ([api-market.md](api-market.md#real-time-websocket-apiv1ws)), send `{"op":"alerts_subscribe","id":1}` (answer `{"type":"alerts_subscribed","id":1}`) to get the user's alert notices; `alerts_unsubscribe` stops them (`not_subscribed` if not subscribed).

```json
{"type":"alert_triggered","alert_id":"5f0c…","trigger":{ …Trigger, "delivery": null }}
{"type":"alert_state","alert":{ …Alert }}
{"type":"alert_deleted","alert_id":"5f0c…"}
{"type":"alerts_lagged","dropped":3}
```

- `alert_triggered`: an alert fired (show an in-app toast). Its delivery report is in the trigger log a little later.
- `alert_state`: an alert was created or changed, by any of the user's clients or by the server (`triggered`, `expired`, paused with an `error`); replace it in the list.
- `alerts_lagged`: notices were lost (slow connection): reload `GET /alerts`.
