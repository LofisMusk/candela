// Pure alert logic (docs/api-alerts.md), tested in model.test.ts: the dialog's
// form and its mapping to and from the API, client-side validation, labels,
// the list reducer for WebSocket notices, filters, and the on-chart alert lines.
import type {
  Alert,
  AlertCondition,
  AlertFrequency,
  AlertTrigger,
  CreateAlert,
  FieldError,
  NotificationChannel,
  NotificationSettings,
  UpdateAlert,
} from "../api/types";
import type { PineValue } from "../pine/types";
import type { TradingLineEvent, TradingLineJson } from "../paper/lines";
import { priceString } from "../paper/lines";

// ---------- labels ----------

export type PriceOp = Exclude<AlertCondition["type"], "pine">;

export const PRICE_OPS: { id: PriceOp; label: string }[] = [
  { id: "crossing", label: "Crossing" },
  { id: "crossing_up", label: "Crossing Up" },
  { id: "crossing_down", label: "Crossing Down" },
  { id: "greater_than", label: "Greater Than" },
  { id: "less_than", label: "Less Than" },
  { id: "entering_channel", label: "Entering Channel" },
  { id: "exiting_channel", label: "Exiting Channel" },
  { id: "moving_up", label: "Moving Up %" },
  { id: "moving_down", label: "Moving Down %" },
];

export const FREQUENCIES: { id: AlertFrequency; label: string; hint: string }[] = [
  { id: "once", label: "Only once", hint: "Fires the first time, then stops" },
  { id: "once_per_bar", label: "Once per bar", hint: "At most once in each bar" },
  {
    id: "once_per_bar_close",
    label: "Once per bar close",
    hint: "When a bar closes with the condition true",
  },
  { id: "once_per_minute", label: "Once per minute", hint: "At most once a minute" },
];

export const CHANNELS: NotificationChannel[] = [
  "ntfy",
  "web_push",
  "unified_push",
  "email",
];

/** The kind of operand a price operator needs. */
export function opKind(op: PriceOp): "value" | "channel" | "move" {
  if (op === "entering_channel" || op === "exiting_channel") return "channel";
  if (op === "moving_up" || op === "moving_down") return "move";
  return "value";
}

const opLabel = (op: PriceOp) => PRICE_OPS.find((o) => o.id === op)?.label ?? op;

/** A number for a condition text: no float noise, no grouping (`100000`, `0.5`). */
export const num = (v: number): string => priceString(v);

/** "Crossing Up 100000", "Entering Channel 90 – 110", "Moving Up 5% in 10 bars", "Pine: RSI". */
/** What a Pine script calls itself and its alertcondition()s (from compilePine). */
export interface PineNames {
  title: string;
  conditions: { id: number; title: string }[];
}

export function conditionText(c: AlertCondition, pine?: PineNames): string {
  switch (c.type) {
    case "entering_channel":
    case "exiting_channel":
      return `${opLabel(c.type)} ${num(c.lower)} – ${num(c.upper)}`;
    case "moving_up":
    case "moving_down":
      return `${c.type === "moving_up" ? "Moving Up" : "Moving Down"} ${num(c.percent)}% in ${c.bars} bar${c.bars === 1 ? "" : "s"}`;
    case "pine": {
      const t = c.trigger;
      const what =
        t.type === "any_alert_call"
          ? "any alert() call"
          : pine?.conditions.find((x) => x.id === t.id)?.title || `condition ${t.id + 1}`;
      return `${pine?.title || "Pine"}: ${what}`;
    }
    default:
      return `${opLabel(c.type)} ${num(c.value)}`;
  }
}

/** The state shown in the list: a paused alert with an error is "error". */
export type DisplayState = Alert["state"] | "error";

export function displayState(a: Pick<Alert, "state" | "error">): DisplayState {
  return a.state === "paused" && a.error ? "error" : a.state;
}

export const STATE_LABELS: Record<DisplayState, string> = {
  active: "Active",
  paused: "Paused",
  triggered: "Triggered",
  expired: "Expired",
  error: "Error",
};

/** What the row's main action does: pause an active alert, resume a paused one, restart the others. */
export function primaryAction(a: Pick<Alert, "state">): "pause" | "resume" | "restart" {
  if (a.state === "active") return "pause";
  if (a.state === "paused") return "resume";
  return "restart";
}

// ---------- the form ----------

export type SourceKind = "price" | "pine";
/** `"any"` = any alert() call, else an alertcondition id. */
export type PineTriggerChoice = "any" | number;

export interface AlertForm {
  symbol: string;
  timeframe: string;
  source: SourceKind;
  op: PriceOp;
  value: string;
  lower: string;
  upper: string;
  percent: string;
  bars: string;
  pineSource: string;
  pineInputs: Record<string, PineValue>;
  /** Display name of the script (not sent). */
  pineTitle: string;
  trigger: PineTriggerChoice;
  frequency: AlertFrequency;
  /** Whether the alert expires, and when (`datetime-local` value, local time). */
  expires: boolean;
  expiresAt: string;
  name: string;
  message: string;
  channels: NotificationChannel[];
}

export const NAME_MAX = 100;
export const MESSAGE_MAX = 2000;
export const PINE_SOURCE_MAX = 64 * 1024;

const pad = (n: number) => String(n).padStart(2, "0");

/** UTC ms → `datetime-local` value in local time (`2026-12-14T09:30`). */
export function toLocalInput(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** `datetime-local` value (local time) → UTC ms, or undefined. */
export function fromLocalInput(s: string): number | undefined {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2}))?$/.exec(s.trim());
  if (!m) return undefined;
  const [y, mo, d, h, mi, sec] = m.slice(1).map((x) => Number(x ?? 0)) as number[];
  const t = new Date(y!, mo! - 1, d!, h!, mi!, sec ?? 0).getTime();
  return Number.isFinite(t) ? t : undefined;
}

/** Default expiry offered when the box is ticked: a month from now. */
export const DEFAULT_EXPIRY_MS = 30 * 24 * 3600_000;

export interface FormSeed {
  symbol: string;
  timeframe: string;
  /** Price for a price alert (context menu, last price). */
  price?: number;
  /** A script on the chart (legend menu "Add alert on …"). */
  pine?: { source: string; inputs: Record<string, PineValue>; title: string };
}

/** The form for a new alert. `channels`: the user's channels that are set up. */
export function newForm(
  seed: FormSeed,
  channels: NotificationChannel[],
  now: number,
): AlertForm {
  return {
    symbol: seed.symbol,
    timeframe: seed.timeframe,
    source: seed.pine ? "pine" : "price",
    op: "crossing",
    value: seed.price !== undefined && Number.isFinite(seed.price) ? num(seed.price) : "",
    lower: "",
    upper: "",
    percent: "",
    bars: "1",
    pineSource: seed.pine?.source ?? "",
    pineInputs: seed.pine?.inputs ?? {},
    pineTitle: seed.pine?.title ?? "",
    trigger: "any",
    frequency: "once",
    expires: false,
    expiresAt: toLocalInput(now + DEFAULT_EXPIRY_MS),
    name: "",
    message: "",
    channels: channels.filter((c) => c !== "email"),
  };
}

/** The form for editing `a`. */
export function formFromAlert(a: Alert, now: number, pineTitle = ""): AlertForm {
  const f = newForm({ symbol: a.symbol, timeframe: a.timeframe }, [], now);
  f.frequency = a.frequency;
  f.name = a.name;
  f.message = a.message;
  f.channels = [...a.channels];
  if (a.expires_at != null) {
    f.expires = true;
    f.expiresAt = toLocalInput(a.expires_at);
  }
  const c = a.condition;
  if (c.type === "pine") {
    f.source = "pine";
    f.pineSource = c.source;
    f.pineInputs = { ...((c.inputs ?? {}) as Record<string, PineValue>) };
    f.pineTitle = pineTitle;
    f.trigger = c.trigger.type === "alert_condition" ? c.trigger.id : "any";
    return f;
  }
  f.source = "price";
  f.op = c.type;
  switch (c.type) {
    case "entering_channel":
    case "exiting_channel":
      f.lower = num(c.lower);
      f.upper = num(c.upper);
      break;
    case "moving_up":
    case "moving_down":
      f.percent = num(c.percent);
      f.bars = String(c.bars);
      break;
    default:
      f.value = num(c.value);
  }
  return f;
}

/** Parses a number the user typed (`1 234,5` → 1234.5; spaces and a comma decimal allowed). */
export function parseNumber(s: string): number | undefined {
  let t = s.trim().replace(/[\s  ]/g, "");
  if (!t) return undefined;
  if (/^-?\d+,\d+$/.test(t)) t = t.replace(",", ".");
  if (!/^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(t)) return undefined;
  const v = Number(t);
  return Number.isFinite(v) ? v : undefined;
}

/** Form field keys that can carry an error. */
export type FormField =
  | "symbol"
  | "timeframe"
  | "value"
  | "lower"
  | "upper"
  | "percent"
  | "bars"
  | "pine"
  | "trigger"
  | "expiresAt"
  | "name"
  | "message"
  | "form";

export type FormErrors = Partial<Record<FormField, string>>;

export interface ConditionInfo {
  /** alertcondition() ids of the script (for validation of the choice). */
  conditionIds?: number[];
  /** Whether the script calls alert(). */
  hasAlertCalls?: boolean;
}

/** The condition from the form, or errors. */
export function formCondition(
  f: AlertForm,
  info: ConditionInfo = {},
): { condition?: AlertCondition; errors: FormErrors } {
  const errors: FormErrors = {};
  if (f.source === "pine") {
    if (!f.pineSource.trim()) errors.pine = "Pick a script";
    else if (f.pineSource.length > PINE_SOURCE_MAX)
      errors.pine = "The script is larger than 64 KiB";
    if (f.trigger === "any") {
      if (info.hasAlertCalls === false)
        errors.trigger = "This script has no alert() calls";
    } else if (info.conditionIds && !info.conditionIds.includes(f.trigger)) {
      errors.trigger = "Pick a condition";
    }
    if (Object.keys(errors).length) return { errors };
    return {
      errors,
      condition: {
        type: "pine",
        source: f.pineSource,
        inputs: f.pineInputs as Record<string, never>,
        trigger:
          f.trigger === "any"
            ? { type: "any_alert_call" }
            : { type: "alert_condition", id: f.trigger },
      },
    };
  }
  switch (opKind(f.op)) {
    case "value": {
      const value = parseNumber(f.value);
      if (value === undefined) {
        errors.value = "Enter a price";
        return { errors };
      }
      return { errors, condition: { type: f.op, value } as AlertCondition };
    }
    case "channel": {
      const lower = parseNumber(f.lower);
      const upper = parseNumber(f.upper);
      if (lower === undefined) errors.lower = "Enter a price";
      if (upper === undefined) errors.upper = "Enter a price";
      if (lower !== undefined && upper !== undefined && !(lower < upper))
        errors.upper = "Must be above the lower bound";
      if (Object.keys(errors).length) return { errors };
      return {
        errors,
        condition: { type: f.op, lower: lower!, upper: upper! } as AlertCondition,
      };
    }
    case "move": {
      const percent = parseNumber(f.percent);
      const bars = parseNumber(f.bars);
      if (percent === undefined || percent <= 0) errors.percent = "More than 0";
      if (bars === undefined || !Number.isInteger(bars) || bars < 1 || bars > 1000)
        errors.bars = "1 to 1000 bars";
      if (Object.keys(errors).length) return { errors };
      return {
        errors,
        condition: { type: f.op, percent: percent!, bars: bars! } as AlertCondition,
      };
    }
  }
}

/** Validates the whole form; returns the create request when it is valid. */
export function formToCreate(
  f: AlertForm,
  now: number,
  info: ConditionInfo = {},
): { request?: CreateAlert; errors: FormErrors } {
  const { condition, errors } = formCondition(f, info);
  if (!f.symbol.trim()) errors.symbol = "Pick a symbol";
  if (!f.timeframe.trim()) errors.timeframe = "Pick a timeframe";
  const name = f.name.trim();
  if ([...name].length > NAME_MAX) errors.name = `At most ${NAME_MAX} characters`;
  if ([...f.message].length > MESSAGE_MAX)
    errors.message = `At most ${MESSAGE_MAX} characters`;
  let expires_at: number | null = null;
  if (f.expires) {
    const t = fromLocalInput(f.expiresAt);
    if (t === undefined) errors.expiresAt = "Enter a date and time";
    else if (t <= now) errors.expiresAt = "Must be in the future";
    else expires_at = t;
  }
  if (Object.keys(errors).length || !condition) return { errors };
  return {
    errors,
    request: {
      symbol: f.symbol.trim(),
      timeframe: f.timeframe.trim(),
      condition,
      frequency: f.frequency,
      name,
      message: f.message,
      channels: CHANNELS.filter((c) => f.channels.includes(c)),
      expires_at,
    },
  };
}

/** The PATCH body for an edit: every field, `expires_at: null` removes the expiry. */
export function createToUpdate(r: CreateAlert): UpdateAlert {
  return {
    symbol: r.symbol,
    timeframe: r.timeframe,
    condition: r.condition,
    frequency: r.frequency ?? "once",
    name: r.name ?? "",
    message: r.message ?? "",
    channels: r.channels ?? [],
    expires_at: r.expires_at ?? null,
  };
}

const SERVER_FIELDS: Record<string, FormField> = {
  symbol: "symbol",
  timeframe: "timeframe",
  name: "name",
  message: "message",
  expires_at: "expiresAt",
  "condition.value": "value",
  "condition.lower": "lower",
  "condition.upper": "upper",
  "condition.percent": "percent",
  "condition.bars": "bars",
  "condition.source": "pine",
  "condition.inputs": "pine",
  "condition.trigger": "trigger",
  "condition.trigger.id": "trigger",
};

/** `422` field errors → form errors (several Pine diagnostics are joined). */
export function serverErrors(fields: readonly FieldError[]): FormErrors {
  const out: FormErrors = {};
  for (const fe of fields) {
    const key = SERVER_FIELDS[fe.field] ?? "form";
    out[key] = out[key] ? `${out[key]}\n${fe.message}` : fe.message;
  }
  return out;
}

/** Channels that are set up in the user's notification settings, in display order. */
export function readyChannels(
  s: NotificationSettings | undefined,
): NotificationChannel[] {
  if (!s) return [];
  return CHANNELS.filter((c) => s[c].available && s[c].enabled);
}

// ---------- Pine ----------

/** Whether a Pine source calls `alert()` (comments and strings ignored). */
export function hasAlertCalls(source: string): boolean {
  const code = source
    .replace(/\/\/[^\n]*/g, "")
    .replace(/"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'/g, '""');
  return /(^|[^\w.])alert\s*\(/.test(code);
}

export const PLACEHOLDERS: { token: string; text: string }[] = [
  { token: "{{ticker}}", text: "symbol, e.g. BTCUSDT" },
  { token: "{{exchange}}", text: "exchange or provider" },
  { token: "{{interval}}", text: "timeframe (60, 1D, …)" },
  { token: "{{close}}", text: "price when it fires" },
  { token: "{{open}} {{high}} {{low}} {{volume}}", text: "the bar's values" },
  { token: "{{time}}", text: "bar open time (UTC)" },
  { token: "{{timenow}}", text: "when it fired (UTC)" },
  { token: "{{plot_0}}", text: "Pine: value of the first plot" },
  { token: '{{plot("RSI")}}', text: "Pine: value of the plot titled RSI" },
];

/** `formatAlertMessage` placeholders from a bar and the symbol. */
export function previewPlaceholders(p: {
  ticker: string;
  exchange: string;
  interval: string;
  bar?: {
    time: number;
    open: number;
    high: number;
    low: number;
    close: number;
    volume: number;
  };
  now: number;
}): string {
  return JSON.stringify({
    ticker: p.ticker,
    exchange: p.exchange,
    interval: p.interval,
    ...(p.bar ?? {}),
    timenow: p.now,
  });
}

/** The template with the bar placeholders shown as "…" (a preview without a price). */
export function withoutBarValues(template: string): string {
  return template.replace(/\{\{\s*(open|high|low|close|volume|time)\s*\}\}/g, "…");
}

/** What a notification would say when the message is left empty (docs/api-alerts.md). */
export function defaultMessage(c: AlertCondition | undefined, price: string): string {
  if (!c) return "";
  if (c.type === "pine")
    return c.trigger.type === "any_alert_call"
      ? "The script's alert() messages"
      : "The alertcondition() message (or its title)";
  return `${conditionText(c)} at ${price}`;
}

// ---------- the list ----------

/** Newest first, as `GET /alerts` returns them. */
const byCreated = (a: Alert, b: Alert) => b.created_at - a.created_at;

/** Replaces or adds an alert (keeps newest-first order). */
export function upsertAlert(list: readonly Alert[], a: Alert): Alert[] {
  const i = list.findIndex((x) => x.id === a.id);
  if (i < 0) return [...list, a].sort(byCreated);
  // A stale notice (older update) must not overwrite a newer answer.
  if (list[i]!.updated_at > a.updated_at) return list.slice();
  const out = list.slice();
  out[i] = a;
  return out;
}

/** WebSocket notices of `alerts_subscribe` (docs/api-alerts.md). */
export type AlertsMessage =
  | { type: "alerts_subscribed"; id?: number }
  | { type: "alerts_unsubscribed"; id?: number }
  | { type: "alert_triggered"; alert_id: string; trigger: AlertTrigger }
  | { type: "alert_state"; alert: Alert }
  | { type: "alert_deleted"; alert_id: string }
  | { type: "alerts_lagged"; dropped: number };

export interface ReduceResult {
  list: Alert[];
  /** Notices were lost or the socket reconnected: reload `GET /alerts`. */
  reload: boolean;
  /** A trigger to show as a toast. */
  triggered?: { alert?: Alert; trigger: AlertTrigger };
}

/** Applies one notice to the list. */
export function reduceAlerts(list: readonly Alert[], msg: AlertsMessage): ReduceResult {
  switch (msg.type) {
    case "alert_state":
      return { list: upsertAlert(list, msg.alert), reload: false };
    case "alert_deleted":
      return { list: list.filter((a) => a.id !== msg.alert_id), reload: false };
    case "alert_triggered": {
      const i = list.findIndex((a) => a.id === msg.alert_id);
      if (i < 0)
        return { list: list.slice(), reload: true, triggered: { trigger: msg.trigger } };
      const a = list[i]!;
      const fired = msg.trigger.fired_at;
      const newer = a.last_triggered_at == null || fired > a.last_triggered_at;
      const next: Alert = newer
        ? { ...a, trigger_count: a.trigger_count + 1, last_triggered_at: fired }
        : a;
      const out = list.slice();
      out[i] = next;
      return {
        list: out,
        reload: false,
        triggered: { alert: next, trigger: msg.trigger },
      };
    }
    case "alerts_lagged":
    case "alerts_subscribed":
      // After every (re)connect notices may have been missed.
      return { list: list.slice(), reload: true };
    default:
      return { list: list.slice(), reload: false };
  }
}

/** "in 5 min", "in 3 h", "in 4 days" (expiry); "now" once passed. */
export function formatIn(ms: number, now: number): string {
  if (ms <= now) return "now";
  const m = Math.round((ms - now) / 60_000);
  if (m < 60) return `in ${m} min`;
  const h = Math.round(m / 60);
  if (h < 48) return `in ${h} h`;
  return `in ${Math.round(h / 24)} days`;
}

export type StateFilter = "all" | "active" | "inactive";

/** Text filter (symbol, name, condition) and state filter. */
export function filterAlerts(
  list: readonly Alert[],
  text: string,
  state: StateFilter,
  describe: (a: Alert) => string = (a) => conditionText(a.condition),
): Alert[] {
  const q = text.trim().toLowerCase();
  return list.filter((a) => {
    if (state === "active" && a.state !== "active") return false;
    if (state === "inactive" && a.state === "active") return false;
    if (!q) return true;
    return [a.symbol, a.name, describe(a), a.timeframe]
      .join(" ")
      .toLowerCase()
      .includes(q);
  });
}

/** Merges a log page into the loaded entries (newest first, no duplicates). */
export function mergeTriggers(
  have: readonly AlertTrigger[],
  page: readonly AlertTrigger[],
): AlertTrigger[] {
  const seen = new Set(have.map((t) => t.id));
  return [...have, ...page.filter((t) => !seen.has(t.id))].sort((a, b) => b.id - a.id);
}

/** A trigger delivered over the WebSocket goes on top of the log (delivery comes later). */
export function prependTrigger(
  have: readonly AlertTrigger[],
  t: AlertTrigger,
): AlertTrigger[] {
  return mergeTriggers([t], have);
}

// ---------- chart lines ----------

const LINE = "alert:";

/** Line ids: `alert:<id>` (value), `alert:<id>:lower` / `:upper` (channels). */
export function alertLineId(id: string, part?: "lower" | "upper"): string {
  return part ? `${LINE}${id}:${part}` : `${LINE}${id}`;
}

export function parseAlertLineId(
  lineId: string,
): { id: string; part?: "lower" | "upper" } | undefined {
  if (!lineId.startsWith(LINE)) return undefined;
  const rest = lineId.slice(LINE.length);
  const m = /^(.*):(lower|upper)$/.exec(rest);
  if (m) return { id: m[1]!, part: m[2] as "lower" | "upper" };
  return rest ? { id: rest } : undefined;
}

export const isAlertLine = (lineId: string) => lineId.startsWith(LINE);

/**
 * Active price alerts of `symbol` as trading lines. The chart has no alert line
 * kind yet, so they are "order" lines (accent colour = `buy`) labelled ALERT; the
 * quantity slot, which the chart always draws, shows the level. `pending`
 * overrides prices of lines being moved.
 */
export function alertLines(
  alerts: readonly Alert[],
  symbol: string,
  pending: ReadonlyMap<string, number> = new Map(),
): TradingLineJson[] {
  const out: TradingLineJson[] = [];
  const line = (lineId: string, price: number, label: string): TradingLineJson => {
    const p = pending.get(lineId) ?? price;
    return {
      id: lineId,
      kind: "order",
      side: "buy",
      price: p,
      qty: Math.abs(p),
      label,
      draggable: true,
      cancellable: true,
    };
  };
  for (const a of alerts) {
    if (a.state !== "active" || a.symbol !== symbol) continue;
    const c = a.condition;
    switch (c.type) {
      case "entering_channel":
      case "exiting_channel":
        out.push(line(alertLineId(a.id, "lower"), c.lower, "ALERT"));
        out.push(line(alertLineId(a.id, "upper"), c.upper, "ALERT"));
        break;
      case "crossing":
      case "crossing_up":
      case "crossing_down":
      case "greater_than":
      case "less_than":
        out.push(line(alertLineId(a.id), c.value, "ALERT"));
        break;
      default:
        break;
    }
  }
  return out;
}

export type LineAlertAction =
  | { type: "update"; id: string; body: UpdateAlert; lineId: string; price: number }
  | { type: "pause"; id: string }
  | { type: "none"; reason: string };

/**
 * What a line event means: a move changes the level (a channel bound that would
 * cross the other is refused), "×" pauses the alert (it can be resumed from the
 * Alerts panel; nothing is lost).
 */
export function alertLineAction(
  alerts: readonly Alert[],
  e: TradingLineEvent,
): LineAlertAction {
  const ref = parseAlertLineId(e.id);
  if (!ref) return { type: "none", reason: "Not an alert line" };
  const a = alerts.find((x) => x.id === ref.id);
  if (!a) return { type: "none", reason: "The alert no longer exists" };
  if (e.type === "cancel") return { type: "pause", id: a.id };
  if (e.type !== "move") return { type: "none", reason: "Not supported for alerts" };
  const price = e.price;
  if (!Number.isFinite(price)) return { type: "none", reason: "Invalid price" };
  const c = a.condition;
  let condition: AlertCondition;
  switch (c.type) {
    case "entering_channel":
    case "exiting_channel": {
      const lower = ref.part === "lower" ? price : c.lower;
      const upper = ref.part === "upper" ? price : c.upper;
      if (!(lower < upper))
        return { type: "none", reason: "The lower bound must stay below the upper one" };
      condition = { ...c, lower, upper };
      break;
    }
    case "crossing":
    case "crossing_up":
    case "crossing_down":
    case "greater_than":
    case "less_than":
      condition = { ...c, value: price };
      break;
    default:
      return { type: "none", reason: "This alert has no price level" };
  }
  return { type: "update", id: a.id, body: { condition }, lineId: e.id, price };
}
