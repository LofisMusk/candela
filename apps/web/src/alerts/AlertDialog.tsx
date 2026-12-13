// Create or edit an alert (docs/api-alerts.md): condition on the symbol's price
// or on a script on the chart, trigger frequency, expiry, name, message with a
// live preview, and the notification channels. A dialog on desktop, a full
// sheet on phones. Mapping and validation live in model.ts.
import {
  For,
  Show,
  createEffect,
  createMemo,
  createResource,
  createSignal,
  onCleanup,
} from "solid-js";
import { createStore, unwrap } from "solid-js/store";
import { useNavigate } from "@solidjs/router";
import { errorText, isApiError } from "../api";
import type { Alert, NotificationChannel } from "../api/types";
import { TIMEFRAMES, splitSymbol, timeframeLabel } from "../market/format";
import { quotes, watchQuote } from "../market/quotes";
import { chartSeries } from "../chart/series";
import { getSettings } from "../notifications/api";
import { CHANNEL_LABELS } from "../notifications/model";
import { chartIndicators, pineEngine } from "../pine/store";
import Modal from "../ui/Modal";
import {
  FREQUENCIES,
  MESSAGE_MAX,
  NAME_MAX,
  PLACEHOLDERS,
  PRICE_OPS,
  defaultMessage,
  formCondition,
  formFromAlert,
  formToCreate,
  hasAlertCalls,
  newForm,
  num,
  opKind,
  previewPlaceholders,
  withoutBarValues,
  readyChannels,
  serverErrors,
  type AlertForm,
  type FormErrors,
  type FormSeed,
  type PriceOp,
} from "./model";
import { closeAlertDialog, createAlert, pineSeed, saveAlert } from "./store";
import "../ui/modal.css";
import "./alerts.css";

export interface AlertDialogProps {
  /** Edit this alert; create one from `seed` without it. */
  alert?: Alert;
  seed?: FormSeed;
  sheet?: boolean;
  onClose: () => void;
}

/** A script on the chart that can drive an alert. */
interface ScriptChoice {
  key: string;
  title: string;
  source: string;
  inputs: Record<string, unknown>;
}

const THIS_SCRIPT = "this";

export default function AlertDialog(props: AlertDialogProps) {
  const navigate = useNavigate();
  const now = Date.now();
  const initial = props.alert
    ? formFromAlert(props.alert, now)
    : newForm(props.seed ?? { symbol: "", timeframe: "60" }, [], now);
  const [form, setForm] = createStore<AlertForm>(initial);
  const [errors, setErrors] = createSignal<FormErrors>({});
  const [busy, setBusy] = createSignal(false);
  const [help, setHelp] = createSignal(false);
  const editing = () => !!props.alert;

  // Channels: offer those set up in Settings → Notifications (and any already on the alert).
  const [settings] = createResource(() => getSettings().catch(() => undefined));
  let channelsTouched = !!props.alert;
  const ready = createMemo(() => readyChannels(settings()));
  createEffect(() => {
    // A new alert starts with the push channels that are set up (email is opt-in).
    if (!channelsTouched && settings())
      setForm(
        "channels",
        ready().filter((c) => c !== "email"),
      );
  });
  const offered = createMemo<NotificationChannel[]>(() => {
    const set = new Set<NotificationChannel>([
      ...ready(),
      ...(props.alert?.channels ?? []),
    ]);
    return (["ntfy", "web_push", "unified_push", "email"] as const).filter((c) =>
      set.has(c),
    );
  });
  const toggleChannel = (c: NotificationChannel, on: boolean) => {
    channelsTouched = true;
    setForm("channels", (list) => (on ? [...list, c] : list.filter((x) => x !== c)));
  };

  // Scripts on the chart with alertcondition() or alert() calls.
  const scripts = createMemo<ScriptChoice[]>(() => {
    const engine = pineEngine();
    const out: ScriptChoice[] = [];
    for (const ind of chartIndicators()) {
      const seed = pineSeed(ind.uid);
      if (!seed) continue;
      const info = engine?.compilePine(seed.source);
      const conds = info?.ok ? info.alertConditions.length : 0;
      if (conds || hasAlertCalls(seed.source))
        out.push({
          key: ind.uid,
          title: seed.title,
          source: seed.source,
          inputs: seed.inputs,
        });
    }
    return out;
  });
  const scriptKey = () => {
    if (!form.pineSource) return "";
    const s = scripts().find(
      (x) =>
        x.source === form.pineSource &&
        JSON.stringify(x.inputs) === JSON.stringify(unwrap(form.pineInputs)),
    );
    return s?.key ?? THIS_SCRIPT;
  };
  const pickScript = (key: string) => {
    const s = scripts().find((x) => x.key === key);
    if (!s) return;
    setForm({
      pineSource: s.source,
      pineInputs: { ...(s.inputs as AlertForm["pineInputs"]) },
      pineTitle: s.title,
    });
    const c = compiled();
    setForm("trigger", c.conditions.length ? c.conditions[0]!.id : "any");
  };
  const compiled = createMemo(() => {
    const src = form.pineSource;
    const info = src ? pineEngine()?.compilePine(src) : undefined;
    return {
      ok: info?.ok ?? false,
      title: info?.ok ? info.shortTitle || info.title : "",
      conditions: info?.ok ? info.alertConditions : [],
      calls: src ? hasAlertCalls(src) : false,
      error: info && !info.ok ? info.diagnostics[0]?.message : undefined,
    };
  });
  // A new Pine alert starts on the script's first alertcondition() (if any).
  if (!props.alert && form.source === "pine") {
    const c = compiled();
    if (c.conditions.length && form.trigger === "any")
      setForm("trigger", c.conditions[0]!.id);
  }
  const setSource = (kind: "price" | "pine") => {
    setForm("source", kind);
    if (kind === "pine" && !form.pineSource && scripts()[0])
      pickScript(scripts()[0]!.key);
  };

  // Message preview: the template with this bar's values.
  const lastBar = () => {
    if (chartSeries.symbol !== form.symbol || chartSeries.timeframe !== form.timeframe)
      return undefined;
    const b = chartSeries.bars();
    const n = b.length;
    if (n < 6) return undefined;
    return {
      time: b[n - 6]!,
      open: b[n - 5]!,
      high: b[n - 4]!,
      low: b[n - 3]!,
      close: b[n - 2]!,
      volume: b[n - 1]!,
    };
  };
  // The chart may not be mounted (the Alerts tab on phones): keep a live price.
  createEffect(() => onCleanup(watchQuote(form.symbol)));
  const preview = createMemo(() => {
    const q = quotes[form.symbol];
    const { provider, ticker } = splitSymbol(form.symbol);
    const bar = lastBar();
    const close = bar?.close ?? q?.last;
    // An empty message: the alertcondition()'s own message, else the generated text.
    let template = form.message;
    if (!template.trim()) {
      const t = form.trigger;
      const cond =
        form.source === "pine" && t !== "any"
          ? compiled().conditions.find((c) => c.id === t)
          : undefined;
      if (cond) template = cond.message || cond.title;
      else {
        const { condition } = formCondition(form, {});
        return defaultMessage(condition, close !== undefined ? num(close) : "…");
      }
    }
    // No price yet: say so instead of the engine's NaN.
    if (close === undefined) template = withoutBarValues(template);
    const engine = pineEngine();
    if (!engine) return template;
    try {
      return engine.formatAlertMessage(
        template,
        previewPlaceholders({
          ticker,
          exchange: q?.exchange || provider,
          interval: form.timeframe,
          bar:
            bar ??
            (close !== undefined
              ? {
                  time: Date.now(),
                  open: close,
                  high: close,
                  low: close,
                  close,
                  volume: 0,
                }
              : undefined),
          now: Date.now(),
        }),
      );
    } catch {
      return template;
    }
  });

  const timeframes = () => {
    const list: string[] = [...TIMEFRAMES];
    if (!list.includes(form.timeframe)) list.push(form.timeframe);
    return list;
  };

  const save = async (e?: Event) => {
    e?.preventDefault();
    const c = compiled();
    const { request, errors: errs } = formToCreate(
      form,
      Date.now(),
      form.source === "pine"
        ? {
            conditionIds: c.ok ? c.conditions.map((x) => x.id) : undefined,
            hasAlertCalls: c.calls,
          }
        : {},
    );
    if (form.source === "pine" && c.error) errs.pine = c.error;
    setErrors(errs);
    if (!request || Object.keys(errs).length) return;
    setBusy(true);
    try {
      if (props.alert) await saveAlert(props.alert.id, request);
      else await createAlert(request);
      props.onClose();
    } catch (err) {
      if (isApiError(err) && err.fieldErrors.length)
        setErrors(serverErrors(err.fieldErrors));
      else setErrors({ form: errorText(err) });
    } finally {
      setBusy(false);
    }
  };

  const err = (k: keyof FormErrors) => (
    <Show when={errors()[k]}>
      <span class="al-err" role="alert">
        {errors()[k]}
      </span>
    </Show>
  );

  const numInput = (
    key: "value" | "lower" | "upper" | "percent" | "bars",
    label: string,
  ) => (
    <input
      type="text"
      inputmode="decimal"
      autocomplete="off"
      aria-label={label}
      placeholder={label}
      value={form[key]}
      aria-invalid={!!errors()[key]}
      onInput={(e) => setForm(key, e.currentTarget.value)}
    />
  );

  return (
    <Modal
      title={
        editing() ? "Edit alert" : `Create alert on ${splitSymbol(form.symbol).ticker}`
      }
      mode={props.sheet ? "full" : "dialog"}
      width={500}
      onClose={props.onClose}
      class="al-dialog"
      footer={
        <>
          <button type="button" class="pd-btn" onClick={() => props.onClose()}>
            Cancel
          </button>
          <button type="submit" form="al-form" class="pd-btn primary" disabled={busy()}>
            {editing() ? "Save" : "Create"}
          </button>
        </>
      }
    >
      <form id="al-form" class="fm al-form" onSubmit={save} novalidate>
        <div class="fm-row">
          <span class="fm-label">Symbol</span>
          <div class="al-inline">
            <b>{form.symbol}</b>
            <select
              aria-label="Timeframe"
              value={form.timeframe}
              onChange={(e) => setForm("timeframe", e.currentTarget.value)}
            >
              <For each={timeframes()}>
                {(tf) => <option value={tf}>{timeframeLabel(tf)}</option>}
              </For>
            </select>
          </div>
        </div>

        <div class="fm-row">
          <span class="fm-label">Condition</span>
          <select
            aria-label="Condition source"
            value={form.source === "pine" ? scriptKey() || "pine" : "price"}
            onChange={(e) => {
              const v = e.currentTarget.value;
              if (v === "price") setSource("price");
              else if (v !== THIS_SCRIPT) {
                setSource("pine");
                pickScript(v);
              }
            }}
          >
            <option value="price">Price</option>
            <For each={scripts()}>{(s) => <option value={s.key}>{s.title}</option>}</For>
            <Show when={form.source === "pine" && scriptKey() === THIS_SCRIPT}>
              <option value={THIS_SCRIPT}>
                {form.pineTitle || compiled().title || "This alert's script"}
              </option>
            </Show>
          </select>
        </div>
        <Show when={form.source === "price" && !scripts().length}>
          <div class="fm-row">
            <span />
            <span class="fm-hint">
              Scripts on the chart with alertcondition() or alert() calls are listed here
              too.
            </span>
          </div>
        </Show>

        <Show
          when={form.source === "price"}
          fallback={
            <>
              <div class="fm-row">
                <span class="fm-label">Alert on</span>
                <select
                  aria-label="Pine trigger"
                  value={String(form.trigger)}
                  aria-invalid={!!errors().trigger}
                  onChange={(e) => {
                    const v = e.currentTarget.value;
                    setForm("trigger", v === "any" ? "any" : Number(v));
                  }}
                >
                  <For each={compiled().conditions}>
                    {(c) => (
                      <option value={String(c.id)}>
                        {c.title || `Condition ${c.id + 1}`}
                      </option>
                    )}
                  </For>
                  <Show when={compiled().calls || form.trigger === "any"}>
                    <option value="any">Any alert() function call</option>
                  </Show>
                </select>
              </div>
              <div class="fm-row">
                <span />
                <span class="fm-hint">
                  The script runs on the server with the inputs it has on the chart.
                </span>
              </div>
              <Show when={errors().pine || errors().trigger}>
                <div class="fm-row">
                  <span />
                  <span>
                    {err("pine")}
                    {err("trigger")}
                  </span>
                </div>
              </Show>
            </>
          }
        >
          <div class="fm-row">
            <span class="fm-label">Operator</span>
            <select
              aria-label="Operator"
              value={form.op}
              onChange={(e) => setForm("op", e.currentTarget.value as PriceOp)}
            >
              <For each={PRICE_OPS}>{(o) => <option value={o.id}>{o.label}</option>}</For>
            </select>
          </div>
          <div class="fm-row">
            <span class="fm-label">
              {opKind(form.op) === "channel"
                ? "Lower / upper"
                : opKind(form.op) === "move"
                  ? "Percent / bars"
                  : "Value"}
            </span>
            <div>
              <Show when={opKind(form.op) === "value"}>{numInput("value", "Price")}</Show>
              <Show when={opKind(form.op) === "channel"}>
                <div class="fm-pair">
                  {numInput("lower", "Lower bound")}
                  {numInput("upper", "Upper bound")}
                </div>
              </Show>
              <Show when={opKind(form.op) === "move"}>
                <div class="fm-pair">
                  {numInput("percent", "Percent")}
                  {numInput("bars", "Within bars")}
                </div>
              </Show>
              {err("value")}
              {err("lower")}
              {err("upper")}
              {err("percent")}
              {err("bars")}
            </div>
          </div>
        </Show>

        <div class="fm-row">
          <span class="fm-label">Trigger</span>
          <div class="al-freq" role="radiogroup" aria-label="Frequency">
            <For each={FREQUENCIES}>
              {(f) => (
                <label title={f.hint}>
                  <input
                    type="radio"
                    name="al-frequency"
                    checked={form.frequency === f.id}
                    onChange={() => setForm("frequency", f.id)}
                  />
                  {f.label}
                </label>
              )}
            </For>
          </div>
        </div>

        <div class="fm-row">
          <span class="fm-label">Expiration</span>
          <div class="al-inline">
            <label class="fm-check">
              <input
                type="checkbox"
                checked={form.expires}
                onChange={(e) => setForm("expires", e.currentTarget.checked)}
              />
              {form.expires ? "" : "Open-ended"}
            </label>
            <Show when={form.expires}>
              <input
                type="datetime-local"
                aria-label="Expires at"
                value={form.expiresAt}
                aria-invalid={!!errors().expiresAt}
                onInput={(e) => setForm("expiresAt", e.currentTarget.value)}
              />
            </Show>
          </div>
        </div>
        <Show when={errors().expiresAt}>
          <div class="fm-row">
            <span />
            {err("expiresAt")}
          </div>
        </Show>

        <div class="fm-row">
          <label for="al-name">Alert name</label>
          <div>
            <input
              id="al-name"
              type="text"
              maxlength={NAME_MAX}
              autocomplete="off"
              placeholder="Generated from the condition"
              value={form.name}
              onInput={(e) => setForm("name", e.currentTarget.value)}
            />
            {err("name")}
          </div>
        </div>

        <div class="fm-row al-top">
          <label for="al-message">Message</label>
          <div>
            <textarea
              id="al-message"
              class="al-message"
              maxlength={MESSAGE_MAX}
              placeholder="Generated from the condition"
              value={form.message}
              onInput={(e) => setForm("message", e.currentTarget.value)}
            />
            <div class="al-msg-foot">
              <button
                type="button"
                class="pd-text-btn al-link"
                onClick={() => setHelp(!help())}
              >
                {help() ? "Hide placeholders" : "Placeholders"}
              </button>
              <span class="fm-hint">
                {[...form.message].length} / {MESSAGE_MAX}
              </span>
            </div>
            <Show when={help()}>
              <ul class="al-placeholders">
                <For each={PLACEHOLDERS}>
                  {(p) => (
                    <li>
                      <button
                        type="button"
                        class="al-token"
                        title="Insert"
                        onClick={() =>
                          setForm(
                            "message",
                            (m) =>
                              `${m}${m && !m.endsWith(" ") ? " " : ""}${p.token.split(" ")[0]}`,
                          )
                        }
                      >
                        {p.token}
                      </button>
                      <span class="muted">{p.text}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <div class="al-preview" aria-live="polite">
              <span class="fm-hint">Preview</span>
              <p>{preview()}</p>
            </div>
            <Show when={form.source === "pine" && form.trigger === "any"}>
              <span class="fm-hint">
                alert() messages are sent as the script makes them.
              </span>
            </Show>
            {err("message")}
          </div>
        </div>

        <div class="fm-row al-top">
          <span class="fm-label">Notifications</span>
          <div class="al-channels">
            <Show
              when={offered().length}
              fallback={
                <span class="fm-hint">
                  {settings.loading
                    ? "Loading your notification settings…"
                    : "No notification channels are set up. The alert still shows here and in the log."}
                </span>
              }
            >
              <For each={offered()}>
                {(c) => (
                  <label class="fm-check">
                    <input
                      type="checkbox"
                      checked={form.channels.includes(c)}
                      onChange={(e) => toggleChannel(c, e.currentTarget.checked)}
                    />
                    {CHANNEL_LABELS[c]}
                    <Show when={!ready().includes(c)}>
                      <span class="fm-hint">(off in settings)</span>
                    </Show>
                  </label>
                )}
              </For>
            </Show>
            <button
              type="button"
              class="pd-text-btn al-link al-settings-link"
              onClick={() => {
                closeAlertDialog();
                navigate("/settings/notifications", { state: { inApp: true } });
              }}
            >
              Notification settings
            </button>
          </div>
        </div>

        <Show when={errors().form}>
          <p class="md-error" role="alert">
            {errors().form}
          </p>
        </Show>
      </form>
    </Modal>
  );
}
