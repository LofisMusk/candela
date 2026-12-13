// The Alerts panel: the user's alerts (state, pause/resume/restart, edit,
// delete, filter) and the Log of triggers across alerts with the per-channel
// delivery results. Right panel on desktop, the Alerts tab on phones.
import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
} from "solid-js";
import { errorText } from "../api";
import type { Alert, AlertTrigger } from "../api/types";
import { splitSymbol, timeframeLabel, formatPrice } from "../market/format";
import { reportLine, reportTone } from "../notifications/model";
import { formatAgo } from "../settings/model";
import Icon from "../ui/Icon";
import { Confirm } from "../ui/Modal";
import { alertLog } from "./api";
import {
  STATE_LABELS,
  displayState,
  filterAlerts,
  formatIn,
  mergeTriggers,
  prependTrigger,
  primaryAction,
  type StateFilter,
} from "./model";
import {
  alerts,
  alertText,
  alertsLoadError,
  alertsStatus,
  deleteAlert,
  editAlert,
  liveTrigger,
  loadAlerts,
  openCreateAlert,
  pauseAlert,
  resumeAlert,
} from "./store";
import "./alerts.css";

export interface AlertsPanelProps {
  /** 44 px rows and sheets (phones). */
  touch?: boolean;
  /** Show the alert's symbol on the chart. */
  onOpen?: (a: Alert) => void;
  /** Highlight this alert (e.g. opened from a notification). */
  highlight?: string;
  /** Rendered in the panel header (e.g. a close button). */
  headerExtra?: import("solid-js").JSX.Element;
}

type Tab = "alerts" | "log";

function useNow(ms = 30_000) {
  const [now, setNow] = createSignal(Date.now());
  const t = setInterval(() => setNow(Date.now()), ms);
  onCleanup(() => clearInterval(t));
  return now;
}

export default function AlertsPanel(props: AlertsPanelProps) {
  const [tab, setTab] = createSignal<Tab>("alerts");
  return (
    <div class="al-panel" classList={{ touch: props.touch }}>
      <div class="al-head">
        <div class="al-tabs" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={tab() === "alerts"}
            classList={{ on: tab() === "alerts" }}
            onClick={() => setTab("alerts")}
          >
            Alerts
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab() === "log"}
            classList={{ on: tab() === "log" }}
            onClick={() => setTab("log")}
          >
            Log
          </button>
        </div>
        <span class="al-spacer" />
        <button
          type="button"
          class="al-icon"
          aria-label="Create alert"
          title="Create alert (Alt+A)"
          onClick={() => openCreateAlert()}
        >
          <Icon name="plus" />
        </button>
        {props.headerExtra}
      </div>
      <Show when={tab() === "alerts"} fallback={<AlertLog touch={props.touch} />}>
        <AlertList {...props} />
      </Show>
    </div>
  );
}

function AlertList(props: AlertsPanelProps) {
  const [text, setText] = createSignal("");
  const [state, setState] = createSignal<StateFilter>("all");
  const [busy, setBusy] = createSignal<string>();
  const [error, setError] = createSignal<string>();
  const [confirmDelete, setConfirmDelete] = createSignal<Alert>();
  const now = useNow();
  const shown = createMemo(() => filterAlerts(alerts(), text(), state(), alertText));

  const act = async (id: string, fn: () => Promise<unknown>) => {
    setBusy(id);
    setError(undefined);
    try {
      await fn();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(undefined);
    }
  };

  return (
    <>
      <div class="al-filter">
        <input
          type="search"
          placeholder="Filter"
          aria-label="Filter alerts"
          value={text()}
          onInput={(e) => setText(e.currentTarget.value)}
        />
        <div class="seg" role="radiogroup" aria-label="State">
          <For each={["all", "active", "inactive"] as StateFilter[]}>
            {(s) => (
              <button
                type="button"
                role="radio"
                aria-checked={state() === s}
                classList={{ on: state() === s }}
                onClick={() => setState(s)}
              >
                {s === "all" ? "All" : s === "active" ? "Active" : "Inactive"}
              </button>
            )}
          </For>
        </div>
      </div>
      <Show when={error()}>
        <p class="al-banner" role="alert">
          {error()}
        </p>
      </Show>
      <div class="al-body">
        <Show
          when={alertsStatus() !== "error"}
          fallback={
            <div class="al-empty">
              <p>Could not load alerts: {alertsLoadError()}</p>
              <button type="button" class="pd-btn" onClick={() => void loadAlerts()}>
                Retry
              </button>
            </div>
          }
        >
          <Show
            when={shown().length}
            fallback={
              <div class="al-empty">
                <Show when={alertsStatus() === "ready"} fallback={<p>Loading…</p>}>
                  <Show
                    when={alerts().length}
                    fallback={
                      <>
                        <p>No alerts yet.</p>
                        <button
                          type="button"
                          class="pd-btn primary"
                          onClick={() => openCreateAlert()}
                        >
                          Create alert
                        </button>
                      </>
                    }
                  >
                    <p>No alerts match the filter.</p>
                  </Show>
                </Show>
              </div>
            }
          >
            <ul class="al-list">
              <For each={shown()}>
                {(a) => {
                  const ds = () => displayState(a);
                  const action = () => primaryAction(a);
                  return (
                    <li
                      class="al-row"
                      classList={{ highlight: props.highlight === a.id }}
                      data-state={ds()}
                    >
                      <button
                        type="button"
                        class="al-main"
                        title="Show on the chart"
                        onClick={() => props.onOpen?.(a)}
                      >
                        <span class="al-line1">
                          <b>{splitSymbol(a.symbol).ticker}</b>
                          <span class="muted">{timeframeLabel(a.timeframe)}</span>
                          <span class={`al-state ${ds()}`}>{STATE_LABELS[ds()]}</span>
                        </span>
                        <span class="al-line2">{a.name || alertText(a)}</span>
                        <Show when={a.name}>
                          <span class="al-line3 muted">{alertText(a)}</span>
                        </Show>
                        <Show when={a.error}>
                          <span class="al-line3 down">{a.error}</span>
                        </Show>
                        <span class="al-line3 muted">
                          {a.last_triggered_at
                            ? `Triggered ${a.trigger_count}× · last ${formatAgo(a.last_triggered_at, now())}`
                            : "Not triggered yet"}
                          {a.expires_at
                            ? ` · expires ${formatIn(a.expires_at, now())}`
                            : ""}
                        </span>
                      </button>
                      <div class="al-actions">
                        <button
                          type="button"
                          class="al-icon"
                          disabled={busy() === a.id}
                          aria-label={
                            action() === "pause"
                              ? "Pause"
                              : action() === "resume"
                                ? "Resume"
                                : "Restart"
                          }
                          title={
                            action() === "pause"
                              ? "Pause"
                              : action() === "resume"
                                ? "Resume"
                                : "Restart"
                          }
                          onClick={() =>
                            void act(a.id, () =>
                              action() === "pause" ? pauseAlert(a.id) : resumeAlert(a.id),
                            )
                          }
                        >
                          <Icon
                            name={
                              action() === "pause"
                                ? "pause"
                                : action() === "resume"
                                  ? "play"
                                  : "refresh"
                            }
                          />
                        </button>
                        <button
                          type="button"
                          class="al-icon"
                          aria-label="Edit"
                          title="Edit"
                          onClick={() => editAlert(a)}
                        >
                          <Icon name="edit" />
                        </button>
                        <button
                          type="button"
                          class="al-icon"
                          aria-label="Delete"
                          title="Delete"
                          onClick={() => setConfirmDelete(a)}
                        >
                          <Icon name="trash" />
                        </button>
                      </div>
                    </li>
                  );
                }}
              </For>
            </ul>
          </Show>
        </Show>
      </div>
      <Show when={confirmDelete()}>
        {(a) => (
          <Confirm
            title="Delete alert"
            mode={props.touch ? "sheet" : "dialog"}
            message={
              <p>
                Delete the alert “{a().name || alertText(a())}” on{" "}
                {splitSymbol(a().symbol).ticker}? Its trigger log is deleted too.
              </p>
            }
            confirm="Delete"
            danger
            busy={busy() === a().id}
            error={error()}
            onClose={() => setConfirmDelete(undefined)}
            onConfirm={() =>
              void act(a().id, () => deleteAlert(a().id)).then(() => {
                if (!error()) setConfirmDelete(undefined);
              })
            }
          />
        )}
      </Show>
    </>
  );
}

const PAGE = 50;

function AlertLog(props: { touch?: boolean }) {
  const [entries, setEntries] = createSignal<AlertTrigger[]>([]);
  const [next, setNext] = createSignal<number | null>(null);
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [loaded, setLoaded] = createSignal(false);
  const now = useNow();
  const byId = createMemo(() => new Map(alerts().map((a) => [a.id, a])));

  let seq = 0;
  const load = async (before?: number) => {
    const s = ++seq;
    setLoading(true);
    setError(undefined);
    try {
      const page = await alertLog(before, PAGE);
      if (s !== seq) return;
      setEntries((have) =>
        before === undefined ? page.triggers : mergeTriggers(have, page.triggers),
      );
      setNext(page.next_before ?? null);
      setLoaded(true);
    } catch (err) {
      if (s === seq) setError(errorText(err));
    } finally {
      if (s === seq) setLoading(false);
    }
  };
  void load();

  // Triggers arriving live go on top; their delivery report comes with a refresh.
  createEffect(
    on(
      liveTrigger,
      (t) => {
        if (t) setEntries((have) => prependTrigger(have, t));
      },
      { defer: true },
    ),
  );

  const title = (t: AlertTrigger) => {
    const a = byId().get(t.alert_id);
    if (!a) return "Deleted alert";
    return `${splitSymbol(a.symbol).ticker} · ${a.name || alertText(a)}`;
  };

  return (
    <div class="al-body al-log" classList={{ touch: props.touch }}>
      <div class="al-log-bar">
        <span class="muted">Triggers across all alerts, newest first</span>
        <span class="al-spacer" />
        <button
          type="button"
          class="al-icon"
          aria-label="Refresh"
          title="Refresh"
          disabled={loading()}
          onClick={() => void load()}
        >
          <Icon name="refresh" />
        </button>
      </div>
      <Show when={error()}>
        <p class="al-banner" role="alert">
          {error()}
        </p>
      </Show>
      <Show
        when={entries().length}
        fallback={
          <div class="al-empty">
            <p>{loaded() ? "No triggers yet." : "Loading…"}</p>
          </div>
        }
      >
        <ul class="al-list">
          <For each={entries()}>
            {(t) => (
              <li class="al-log-row">
                <div class="al-line1">
                  <b>{title(t)}</b>
                  <span class="al-spacer" />
                  <span class="muted" title={new Date(t.fired_at).toLocaleString()}>
                    {formatAgo(t.fired_at, now())}
                  </span>
                </div>
                <div class="al-line2 al-pre">{t.message}</div>
                <div class="al-line3 muted">
                  Price {formatPrice(t.price)} · bar{" "}
                  {new Date(t.bar_time).toLocaleString()}
                </div>
                <div class="al-delivery">
                  <Show
                    when={t.delivery}
                    fallback={<span class="muted">Sending, or no channels…</span>}
                  >
                    {(d) => (
                      <Show
                        when={d().channels.length}
                        fallback={<span class="muted">No channels</span>}
                      >
                        <For each={d().channels}>
                          {(r) => (
                            <span class={`al-report ${reportTone(r)}`}>
                              {reportLine(r)}
                            </span>
                          )}
                        </For>
                      </Show>
                    )}
                  </Show>
                </div>
              </li>
            )}
          </For>
        </ul>
        <Show when={next() !== null}>
          <div class="al-more">
            <button
              type="button"
              class="pd-btn"
              disabled={loading()}
              onClick={() => void load(next()!)}
            >
              {loading() ? "Loading…" : "Load older"}
            </button>
          </div>
        </Show>
      </Show>
    </div>
  );
}
