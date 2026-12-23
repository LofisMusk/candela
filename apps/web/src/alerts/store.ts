// The user's alerts: the list (GET /alerts, then kept current by the WebSocket's
// alert notices), in-app toasts for triggers, the actions behind the panel and
// the chart lines, and the requests that open the create/edit dialog.
import { createEffect, createRoot, createSignal, onCleanup } from "solid-js";
import { currentUser } from "../auth/session";
import { marketStream } from "../market/stream";
import { blockedByReplay, visibleQuote } from "../chart/replay";
import { chartSeries } from "../chart/series";
import { chartIndicators, indicatorTitle, pineEngine } from "../pine/store";
import { setSymbol, setTimeframe, symbol, timeframe } from "../state/workspace";
import type { Alert, AlertTrigger, CreateAlert, UpdateAlert } from "../api/types";
import * as rest from "./api";
import {
  conditionText,
  createToUpdate,
  reduceAlerts,
  upsertAlert,
  type AlertsMessage,
  type FormSeed,
  type PineNames,
} from "./model";

// ---------- labels ----------

const namesCache = new Map<string, PineNames | null>();

/** Script and alertcondition() titles of a Pine source (compiled once per source). */
export function pineNames(source: string): PineNames | undefined {
  const engine = pineEngine();
  if (!engine) return undefined;
  let names = namesCache.get(source);
  if (names === undefined) {
    const info = engine.compilePine(source);
    names = info.ok
      ? {
          title: info.shortTitle || info.title,
          conditions: info.alertConditions.map((c) => ({ id: c.id, title: c.title })),
        }
      : null;
    if (namesCache.size > 200) namesCache.clear();
    namesCache.set(source, names);
  }
  return names ?? undefined;
}

/** The condition of an alert in words, with Pine titles. */
export function alertText(a: Alert): string {
  const c = a.condition;
  return conditionText(c, c.type === "pine" ? pineNames(c.source) : undefined);
}

// ---------- list ----------

export type ListStatus = "idle" | "loading" | "ready" | "error";

const [alerts, setAlerts] = createSignal<Alert[]>([]);
const [status, setStatus] = createSignal<ListStatus>("idle");
const [loadError, setLoadError] = createSignal<string>();
export { alerts, status as alertsStatus, loadError as alertsLoadError };

let loadSeq = 0;
let lastLoad = 0;

/** (Re)loads the list; a newer call wins over an older one still in flight. */
export async function loadAlerts(): Promise<void> {
  const seq = ++loadSeq;
  lastLoad = Date.now();
  if (status() !== "ready") setStatus("loading");
  try {
    const list = await rest.listAlerts();
    if (seq !== loadSeq) return;
    setAlerts(list);
    setLoadError(undefined);
    setStatus("ready");
  } catch (err) {
    if (seq !== loadSeq) return;
    setLoadError(err instanceof Error ? err.message : String(err));
    setStatus("error");
  }
}

const put = (a: Alert) => setAlerts((list) => upsertAlert(list, a));

// ---------- live notices and toasts ----------

export interface AlertToast {
  key: number;
  alertId: string;
  title: string;
  body: string;
  symbol?: string;
  timeframe?: string;
}

const [toasts, setToasts] = createSignal<AlertToast[]>([]);
export { toasts as alertToasts };
let toastKey = 0;
const TOAST_MS = 10_000;
const MAX_TOASTS = 4;

export function dismissToast(key: number): void {
  setToasts((t) => t.filter((x) => x.key !== key));
}

function showToast(alert: Alert | undefined, trigger: AlertTrigger) {
  const key = ++toastKey;
  const title = alert
    ? alert.name || `${alert.symbol.split(":").pop()}: ${alertText(alert)}`
    : "Alert triggered";
  setToasts((t) =>
    [
      ...t,
      {
        key,
        alertId: trigger.alert_id,
        title,
        body: trigger.message,
        symbol: alert?.symbol,
        timeframe: alert?.timeframe,
      },
    ].slice(-MAX_TOASTS),
  );
  setTimeout(() => dismissToast(key), TOAST_MS);
}

/** The latest trigger seen on the WebSocket (the Log tab puts it on top). */
const [liveTrigger, setLiveTrigger] = createSignal<AlertTrigger>();
export { liveTrigger };

export function onAlertsMessage(msg: AlertsMessage): void {
  // The first `alerts_subscribed` follows the initial load; skip a second fetch.
  if (msg.type === "alerts_subscribed" && Date.now() - lastLoad < 2000) return;
  const r = reduceAlerts(alerts(), msg);
  setAlerts(r.list);
  if (r.triggered) {
    showToast(r.triggered.alert, r.triggered.trigger);
    setLiveTrigger(r.triggered.trigger);
  }
  if (r.reload) void loadAlerts();
}

createRoot(() => {
  createEffect(() => {
    const user = currentUser();
    if (!user) {
      loadSeq++;
      setAlerts([]);
      setToasts([]);
      setStatus("idle");
      return;
    }
    void loadAlerts();
    onCleanup(marketStream.subscribeAlerts(onAlertsMessage));
  });
});

// ---------- actions ----------

export async function createAlert(body: CreateAlert): Promise<Alert> {
  const a = await rest.createAlert(body);
  put(a);
  return a;
}

/** Saves an edit: every field of the form (missing expiry = removed). */
export async function saveAlert(id: string, body: CreateAlert): Promise<Alert> {
  const a = await rest.updateAlert(id, createToUpdate(body));
  put(a);
  return a;
}

export async function patchAlert(id: string, body: UpdateAlert): Promise<Alert> {
  const a = await rest.updateAlert(id, body);
  put(a);
  return a;
}

export async function pauseAlert(id: string): Promise<Alert> {
  const a = await rest.pauseAlert(id);
  put(a);
  return a;
}

/** Resumes a paused alert, or restarts a triggered or expired one. */
export async function resumeAlert(id: string): Promise<Alert> {
  const a = await rest.resumeAlert(id);
  put(a);
  return a;
}

export async function deleteAlert(id: string): Promise<void> {
  await rest.deleteAlert(id);
  setAlerts((list) => list.filter((a) => a.id !== id));
}

// ---------- dialog and panel requests ----------

export type AlertDialogRequest =
  { kind: "create"; seed: FormSeed } | { kind: "edit"; alert: Alert };

const [dialog, setDialog] = createSignal<AlertDialogRequest>();
export { dialog as alertDialog };

export const closeAlertDialog = () => setDialog(undefined);
export const editAlert = (alert: Alert) => {
  if (!blockedByReplay("Alerts watch")) setDialog({ kind: "edit", alert });
};

/** The chart's last price: the live quote (not in a replay), else the last bar's close. */
export function lastPrice(sym = symbol()): number | undefined {
  const q = visibleQuote(sym)?.last;
  if (q !== undefined && Number.isFinite(q)) return q;
  if (chartSeries.symbol === sym && chartSeries.length) {
    const bars = chartSeries.bars();
    return bars[bars.length - 2];
  }
  return undefined;
}

/** The seed for a Pine alert on a chart indicator (legend menu "Add alert on …"). */
export function pineSeed(uid: string): FormSeed["pine"] | undefined {
  const ind = chartIndicators().find((i) => i.uid === uid);
  if (!ind) return undefined;
  const source =
    ind.ref.kind === "builtin"
      ? pineEngine()?.builtinIndicatorSource(ind.ref.id)
      : ind.ref.source;
  if (!source) return undefined;
  return { source, inputs: { ...ind.inputs }, title: indicatorTitle(ind) };
}

/** Opens the create dialog for the chart's symbol and timeframe. */
export function openCreateAlert(
  opts: { price?: number; indicatorUid?: string } = {},
): void {
  if (blockedByReplay("Alerts watch")) return;
  const seed: FormSeed = { symbol: symbol(), timeframe: timeframe() };
  if (opts.indicatorUid) seed.pine = pineSeed(opts.indicatorUid);
  else seed.price = opts.price ?? lastPrice();
  setDialog({ kind: "create", seed });
}

/** Asks the shell to show the Alerts panel (desktop) or tab (phones), e.g. from a toast. */
const [panelRequest, setPanelRequest] = createSignal<{ alertId?: string; n: number }>();
export { panelRequest as alertsPanelRequest };
let requests = 0;
export function showAlertsPanel(alertId?: string): void {
  // A plain counter: reading the signal here would subscribe a calling effect.
  setPanelRequest({ alertId, n: ++requests });
}

/** What a click on a toast or a notification does, like the link in a push message. */
export function showAlert(a: { id: string; symbol?: string; timeframe?: string }): void {
  if (a.symbol) setSymbol(a.symbol);
  if (a.timeframe) setTimeframe(a.timeframe);
  showAlertsPanel(a.id);
}

let claimed = 0;
/**
 * The pending panel request, once: a shell that mounts after the request
 * (a notification link at startup) still sees it, and a remount does not.
 * Read inside an effect so the shell follows later requests.
 */
export function claimAlertsPanelRequest(): { alertId?: string } | undefined {
  const req = panelRequest();
  if (!req || req.n <= claimed) return undefined;
  claimed = req.n;
  return req;
}
