// The user's recent alert triggers: symbol, message, time. Opening the panel reads them;
// what was new then stays marked until it is closed. Right panel on desktop, a page over
// the Alerts tab on phones. Deliveries per channel are in the Alerts panel's Log.
import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import { alerts, alertText, showAlert } from "../alerts/store";
import type { AlertTrigger } from "../api/types";
import { splitSymbol, timeframeLabel } from "../market/format";
import { formatAgo } from "../settings/model";
import "../alerts/alerts.css";
import {
  inbox,
  inboxError,
  inboxStatus,
  loadOlder,
  readAll,
  reloadInbox,
} from "./inboxStore";
import "./notifications.css";

export default function NotificationsPanel(props: {
  /** 44 px rows (phones). */
  touch?: boolean;
  /** An entry was opened on the chart. */
  onOpen?: () => void;
}) {
  const byId = createMemo(() => new Map(alerts().map((a) => [a.id, a])));
  const [now, setNow] = createSignal(Date.now());
  const clock = setInterval(() => setNow(Date.now()), 30_000);

  /** Read before the panel was opened; undefined until the list has loaded. */
  const [readBefore, setReadBefore] = createSignal(inbox().read);
  const [visible, setVisible] = createSignal(document.visibilityState === "visible");
  const onVisibility = () => setVisible(document.visibilityState === "visible");
  document.addEventListener("visibilitychange", onVisibility);
  onCleanup(() => {
    clearInterval(clock);
    document.removeEventListener("visibilitychange", onVisibility);
  });
  createEffect(() => {
    const { read } = inbox();
    if (readBefore() === undefined) setReadBefore(read);
    if (visible()) readAll();
  });

  const Row = (row: { trigger: AlertTrigger }) => {
    const t = row.trigger;
    const alert = () => byId().get(t.alert_id);
    const isNew = () => t.id > (readBefore() ?? Infinity);
    return (
      <li class="nt-row" classList={{ new: isNew() }}>
        <button
          type="button"
          class="al-main"
          title="Show the chart and the alert"
          disabled={!alert()}
          onClick={() => {
            showAlert(alert()!);
            props.onOpen?.();
          }}
        >
          <span class="al-line1">
            <Show when={isNew()}>
              <span class="nt-dot" role="img" aria-label="New" />
            </Show>
            <Show when={alert()} fallback={<b>Alert</b>}>
              {(a) => (
                <>
                  <b>{splitSymbol(a().symbol).ticker}</b>
                  <span class="muted">{timeframeLabel(a().timeframe)}</span>
                  <span class="nt-name muted">{a().name || alertText(a())}</span>
                </>
              )}
            </Show>
            <time
              class="nt-time muted"
              datetime={new Date(t.fired_at).toISOString()}
              title={new Date(t.fired_at).toLocaleString()}
            >
              {formatAgo(t.fired_at, now())}
            </time>
          </span>
          <span class="al-pre nt-message">{t.message}</span>
        </button>
      </li>
    );
  };

  return (
    <div class="al-body" classList={{ "nt-touch": props.touch }}>
      <Show when={inboxError()}>
        <div class="al-banner" role="alert">
          Could not load notifications: {inboxError()}{" "}
          <button type="button" class="pd-btn" onClick={() => void reloadInbox()}>
            Retry
          </button>
        </div>
      </Show>
      <Show
        when={inbox().entries.length}
        fallback={
          <Show when={!inboxError()}>
            <div class="al-empty">
              <Show when={inboxStatus() === "ready"} fallback={<p>Loading…</p>}>
                <p>No notifications yet. Alerts that trigger are listed here.</p>
              </Show>
            </div>
          </Show>
        }
      >
        <ul class="al-list">
          <For each={inbox().entries}>{(t) => <Row trigger={t} />}</For>
        </ul>
        <Show when={inbox().next !== null}>
          <div class="al-more">
            <button
              type="button"
              class="pd-btn"
              disabled={inboxStatus() === "loading"}
              onClick={loadOlder}
            >
              {inboxStatus() === "loading" ? "Loading…" : "Load older"}
            </button>
          </div>
        </Show>
      </Show>
    </div>
  );
}
