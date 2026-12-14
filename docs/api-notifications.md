# Notifications API (client contract)

Candela delivers notifications (alerts, test messages) over four channels. Each user turns them on or off; the alerts engine picks channels per alert and the server sends to every channel that is both requested and turned on. REST endpoints are under `/api/v1`, need `Authorization: Bearer <access token>` (except the VAPID key) and are in the OpenAPI document (tag `notifications`). Errors are problem documents as in [api-auth.md](api-auth.md#errors).

| Channel | How it reaches the user | Default |
|---|---|---|
| `ntfy` | The server publishes to the user's secret topic on the ntfy server configured by the operator. The user subscribes to it in the ntfy app (iOS, Android, desktop) or the ntfy web app. | on (needs `CANDELA_NTFY_URL`) |
| `web_push` | Web Push (RFC 8030 + RFC 8291 + VAPID) to the installed PWA, through the browser's push service. | on (needs a subscription) |
| `unified_push` | The same protocol to the Android app through a UnifiedPush distributor (e.g. the ntfy app). | on (needs a subscription) |
| `email` | A plain-text email to the account's verified address. **Opt-in**, never an automatic fallback. | off |

## Endpoints

| Request | Success |
|---|---|
| `GET /notifications/settings` | `200 NotificationSettings`; creates the user's ntfy topic on the first call |
| `PATCH /notifications/settings` `{ ntfy?, web_push?, unified_push?, email? }` (booleans) | `200 NotificationSettings` |
| `POST /notifications/ntfy/topic` | `200 NotificationSettings` with a new random topic |
| `GET /notifications/vapid-public-key` (no auth) | `200 { public_key }` |
| `GET /notifications/subscriptions` | `200 { subscriptions: [SubscriptionView] }`, oldest first |
| `POST /notifications/subscriptions` `SubscriptionInput` | `201 SubscriptionView` (new) or `200` (endpoint already registered) |
| `DELETE /notifications/subscriptions/{id}` | `204`; `404 not_found` if it is not the caller's |
| `POST /notifications/test` `{ channels? }` (body optional) | `200 Report` |

```json
{
  "ntfy": { "enabled": true, "available": true,
            "server_url": "https://ntfy.example.com",
            "topic": "q3Zb6x0r4yGmVt2kq9C1hS8dLw7pXe5N",
            "subscribe_url": "https://ntfy.example.com/q3Zb6x0r4yGmVt2kq9C1hS8dLw7pXe5N" },
  "web_push": { "enabled": true, "available": true, "subscriptions": 1 },
  "unified_push": { "enabled": true, "available": true, "subscriptions": 0 },
  "email": { "enabled": false, "available": true, "address": "alice@example.com" }
}
```

- `available` says whether the channel can work at all: ntfy needs a server configured by the operator (`server_url` and `subscribe_url` are `null` otherwise); Web Push and UnifiedPush need the server's VAPID keys (see [self-hosting](self-hosting.md#push-notifications)); email needs a verified address on the account.
- `PATCH` changes only the fields it names; unknown fields are `400 bad_request`. Turning `email` on without a verified address is `422 validation_failed` (`field: "email"`).
- **The ntfy topic is a secret**: anyone who knows it can read the user's notifications on that ntfy server. Show it only in the user's own settings, offer a copy button and a QR code of `subscribe_url`, and offer "Generate new topic" (`POST /notifications/ntfy/topic`; the old topic gets nothing more, so the user must subscribe again).

## Web Push from the PWA

1. `GET /notifications/vapid-public-key` and pass the base64url-decoded `public_key` as `applicationServerKey` to `registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey })`. The key does not need authentication, so the service worker can fetch it too.
2. Send the subscription: `POST /notifications/subscriptions` with `{ "kind": "web_push", ...subscription.toJSON(), "label": "Firefox on Linux" }`. `toJSON()` gives `{ endpoint, expirationTime, keys: { p256dh, auth } }`; `expirationTime` is ignored. Keep the returned `id` to unregister later.
3. Registering is idempotent: the same `endpoint` again updates its keys and label and returns `200` with the same `id`. Call it on every app start (cheap) and in the service worker's `pushsubscriptionchange` handler. If the endpoint was registered by another account (same browser, other user), it moves to the caller.
4. If the stored subscription's `applicationServerKey` differs from the current `public_key` (the operator changed the VAPID keys), unsubscribe and subscribe again.
5. To stop: `pushManager` `unsubscribe()` and `DELETE /notifications/subscriptions/{id}`.

The push message body (decrypted by the browser, `event.data.json()` in the service worker) is:

```json
{ "title": "BINANCE:BTCUSDT crossed 100000", "body": "Price 100012.5 crossed above 100000 on 1m",
  "url": "/?symbol=BINANCE:BTCUSDT", "tag": "alert-1" }
```

`url` and `tag` are optional. `url` is a route of the web app (`/?symbol=…`), or an absolute URL: open it on `notificationclick`. Resolve a route against the web app's own base, not the origin root: the app may live below a path (`https://lofismusk.github.io/candela/`). The server sends routes relative so native apps can route them in-app; where it hands out a link to be opened outside an app (the ntfy `click` action, email) it makes it absolute below `CANDELA_WEB_URL`. Use `tag` as the notification's `tag`, so a newer notification replaces the older one. The server also sends it as an RFC 8030 `Topic` (a hash of the tag), so a push service replaces an undelivered older message. Long bodies are cut (with "…") to fit one 4096-byte message.

## UnifiedPush from the Android app

Register the endpoint the distributor gives the app, with `"kind": "unified_push"` and the Web Push keys the UnifiedPush library generates (`p256dh`, `auth`, base64url). Messages are encrypted and VAPID-signed exactly like Web Push, with the same JSON body. The app gets the VAPID key from `GET /notifications/vapid-public-key` if its distributor asks for one.

## Validation and limits

- `endpoint`: an `https` URL with a host, at most 2048 characters, no credentials, not on a private, loopback or link-local address (also checked when the name is resolved at send time; redirects are not followed). The configured ntfy server is exempt, so a self-hosted ntfy works as a UnifiedPush distributor even on a LAN. An operator can turn the check off with `CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS=true`.
- `keys.p256dh`: an uncompressed P-256 point (65 bytes); `keys.auth`: 16 bytes; both base64url (padding and standard base64 are accepted). `label`: at most 100 characters, trimmed. Errors are `422 validation_failed` with `field` `endpoint`, `keys.p256dh`, `keys.auth` or `label`.
- At most **50 subscriptions** per account (`422 limit_reached`); re-registering an existing endpoint always works.
- `SubscriptionView` is `{ id, kind, push_service, label, created_at, last_success_at }` (times in Unix ms). `push_service` is the endpoint's origin (e.g. `https://fcm.googleapis.com`); the full endpoint is never returned or logged, since it lets anyone push to the device.

## Delivery

- Every requested channel and every device is tried concurrently. Transient failures (network errors, timeouts, `408`, `429`, `5xx`) are retried with exponential backoff (3 attempts; a `Retry-After` of up to 10 s is honoured). Other errors fail at once.
- A push service answering `404` or `410` means the subscription is gone: the server deletes it (`removed` in the report). The client registers again next time it starts.
- Web Push / UnifiedPush messages carry `TTL: 86400` (the push service keeps them a day for an offline device) and `Urgency: high`. ntfy messages use priority `high` (4) and `click` = the notification's URL (a route made absolute below `CANDELA_WEB_URL`).
- **Rate limit:** at most 30 notifications per user in a burst, then one every 6 seconds (alerts and tests together). Above that, notifications are dropped and reported as `rate_limited`.

## Test notification

`POST /notifications/test` sends "Candela test notification" to the requested channels (default: all) and answers with the report. It is limited to 5 calls per user, then one every 12 seconds (`429 rate_limited` with `Retry-After`).

```json
{ "channels": [
  { "channel": "ntfy", "status": "sent", "delivered": 1, "failed": 0, "removed": 0 },
  { "channel": "web_push", "status": "partial", "delivered": 1, "failed": 1, "removed": 1,
    "error": "the service answered 400" },
  { "channel": "unified_push", "status": "skipped", "reason": "no_target", "delivered": 0, "failed": 0, "removed": 0 },
  { "channel": "email", "status": "skipped", "reason": "disabled", "delivered": 0, "failed": 0, "removed": 0 }
] }
```

- `status`: `sent` (every target accepted), `partial`, `failed` (none accepted) or `skipped` (not attempted).
- `reason` (only when skipped): `disabled` (turned off by the user), `not_configured` (no ntfy server), `no_target` (no subscription of that kind, no ntfy topic yet, no verified email) or `rate_limited`.
- `delivered`, `failed`, `removed`: counts of targets (devices, the topic, the address). `error` is the last error, never containing endpoints or keys.

## Server-side API (alerts engine)

`push::Notifier` lives in `AppState` (`state.push`). `Notifier::send(user_id, &Notification { title, body, url, tag }, &[Channel])` returns the same `Report` as the test endpoint and fails only when the database cannot be read. Titles are cut to 200 characters (one line), bodies to 2000, tags to 100. The call waits for retries (up to 3 s of backoff plus a 15 s timeout per attempt and target), so the alerts engine should call it from its own task rather than while holding locks.
