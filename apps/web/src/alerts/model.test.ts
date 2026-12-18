import { describe, expect, it } from "vitest";
import type { Alert, AlertTrigger, NotificationSettings } from "../api/types";
import {
  alertLineAction,
  alertLineId,
  alertLines,
  conditionText,
  createToUpdate,
  displayState,
  filterAlerts,
  formFromAlert,
  formatIn,
  formToCreate,
  fromLocalInput,
  hasAlertCalls,
  mergeTriggers,
  newForm,
  parseAlertLineId,
  parseNumber,
  prependTrigger,
  primaryAction,
  readyChannels,
  reduceAlerts,
  serverErrors,
  toLocalInput,
  upsertAlert,
  withoutBarValues,
} from "./model";

const NOW = Date.UTC(2026, 11, 13, 12, 0, 0);

const alert = (over: Partial<Alert> = {}): Alert => ({
  id: "a1",
  name: "",
  symbol: "BINANCE:BTCUSDT",
  timeframe: "60",
  condition: { type: "crossing_up", value: 100000 },
  frequency: "once_per_bar",
  message: "",
  channels: ["ntfy", "web_push"],
  libraries: [],
  state: "active",
  error: null,
  expires_at: null,
  trigger_count: 0,
  last_triggered_at: null,
  created_at: 1000,
  updated_at: 1000,
  ...over,
});

const trigger = (over: Partial<AlertTrigger> = {}): AlertTrigger => ({
  id: 1,
  alert_id: "a1",
  fired_at: 5000,
  bar_time: 3600_000,
  price: 100012.5,
  message: "Crossing Up 100000 at 100012.5",
  delivery: null,
  ...over,
});

const seed = { symbol: "BINANCE:BTCUSDT", timeframe: "60" };

describe("form → CreateAlert", () => {
  it("maps a price alert and starts with every set-up channel, email included", () => {
    const f = newForm({ ...seed, price: 100000.5 }, ["ntfy", "email"], NOW);
    expect(f.value).toBe("100000.5");
    expect(f.channels).toEqual(["ntfy", "email"]);
    f.op = "crossing_down";
    f.frequency = "once_per_bar_close";
    f.name = "  BTC dip  ";
    const { request, errors } = formToCreate(f, NOW);
    expect(errors).toEqual({});
    expect(request).toEqual({
      symbol: "BINANCE:BTCUSDT",
      timeframe: "60",
      condition: { type: "crossing_down", value: 100000.5 },
      frequency: "once_per_bar_close",
      name: "BTC dip",
      message: "",
      channels: ["ntfy", "email"],
      expires_at: null,
    });
  });

  it("maps channels and moves", () => {
    const f = newForm(seed, [], NOW);
    f.op = "exiting_channel";
    f.lower = "90 000";
    f.upper = "110000";
    expect(formToCreate(f, NOW).request?.condition).toEqual({
      type: "exiting_channel",
      lower: 90000,
      upper: 110000,
    });
    f.op = "moving_up";
    f.percent = "2,5";
    f.bars = "10";
    expect(formToCreate(f, NOW).request?.condition).toEqual({
      type: "moving_up",
      percent: 2.5,
      bars: 10,
    });
  });

  it("validates operands", () => {
    const f = newForm(seed, [], NOW);
    expect(formToCreate(f, NOW).errors).toEqual({ value: "Enter a price" });
    f.op = "entering_channel";
    f.lower = "110";
    f.upper = "100";
    expect(formToCreate(f, NOW).errors).toEqual({
      upper: "Must be above the lower bound",
    });
    f.op = "moving_down";
    f.percent = "0";
    f.bars = "1.5";
    expect(formToCreate(f, NOW).errors).toEqual({
      percent: "More than 0",
      bars: "1 to 1000 bars",
    });
    f.bars = "1001";
    expect(formToCreate(f, NOW).errors.bars).toBe("1 to 1000 bars");
  });

  it("validates name, message and expiry", () => {
    const f = newForm({ ...seed, price: 1 }, [], NOW);
    f.name = "x".repeat(101);
    f.message = "y".repeat(2001);
    f.expires = true;
    f.expiresAt = toLocalInput(NOW - 60_000);
    expect(formToCreate(f, NOW).errors).toEqual({
      name: "At most 100 characters",
      message: "At most 2000 characters",
      expiresAt: "Must be in the future",
    });
    f.name = "";
    f.message = "";
    f.expiresAt = "nonsense";
    expect(formToCreate(f, NOW).errors).toEqual({ expiresAt: "Enter a date and time" });
    f.expiresAt = toLocalInput(NOW + 3600_000);
    expect(formToCreate(f, NOW).request?.expires_at).toBe(NOW + 3600_000);
  });

  it("maps Pine alerts with inputs and the trigger choice", () => {
    const f = newForm(
      {
        ...seed,
        pine: { source: "//@version=6\n...", inputs: { "0": 14 }, title: "RSI" },
      },
      [],
      NOW,
    );
    expect(f.source).toBe("pine");
    expect(formToCreate(f, NOW, { hasAlertCalls: false }).errors).toEqual({
      trigger: "This script has no alert() calls",
    });
    expect(formToCreate(f, NOW, { hasAlertCalls: true }).request?.condition).toEqual({
      type: "pine",
      source: "//@version=6\n...",
      inputs: { "0": 14 },
      trigger: { type: "any_alert_call" },
    });
    f.trigger = 1;
    expect(formToCreate(f, NOW, { conditionIds: [0] }).errors).toEqual({
      trigger: "Pick a condition",
    });
    expect(
      formToCreate(f, NOW, { conditionIds: [0, 1] }).request?.condition,
    ).toMatchObject({
      trigger: { type: "alert_condition", id: 1 },
    });
    f.pineSource = " ";
    expect(formToCreate(f, NOW).errors.pine).toBe("Pick a script");
  });

  it("round-trips an alert through the form", () => {
    const cases: Alert["condition"][] = [
      { type: "crossing", value: 0.30000000000000004 },
      { type: "entering_channel", lower: 1.5, upper: 2 },
      { type: "moving_down", percent: 3, bars: 7 },
      {
        type: "pine",
        source: "src",
        inputs: { "1": "x" } as never,
        trigger: { type: "alert_condition", id: 2 },
      },
    ];
    for (const condition of cases) {
      const a = alert({
        condition,
        name: "n",
        message: "m {{close}}",
        frequency: "once_per_minute",
        channels: ["email"],
        expires_at: NOW + 86_400_000,
      });
      const f = formFromAlert(a, NOW);
      const { request } = formToCreate(f, NOW);
      const expected =
        condition.type === "crossing" ? { type: "crossing", value: 0.3 } : condition;
      expect(request).toEqual({
        symbol: a.symbol,
        timeframe: a.timeframe,
        condition: expected,
        frequency: "once_per_minute",
        name: "n",
        message: "m {{close}}",
        channels: ["email"],
        expires_at: NOW + 86_400_000,
      });
    }
  });

  it("builds a full PATCH body that removes the expiry", () => {
    const f = formFromAlert(alert({ expires_at: NOW + 1000 }), NOW);
    f.expires = false;
    const body = createToUpdate(formToCreate(f, NOW).request!);
    expect(body.expires_at).toBeNull();
    expect(body.condition).toEqual({ type: "crossing_up", value: 100000 });
    expect(Object.keys(body).sort()).toEqual([
      "channels",
      "condition",
      "expires_at",
      "frequency",
      "message",
      "name",
      "symbol",
      "timeframe",
    ]);
  });
});

describe("helpers", () => {
  it("formats expiries", () => {
    expect(formatIn(NOW - 1, NOW)).toBe("now");
    expect(formatIn(NOW + 5 * 60_000, NOW)).toBe("in 5 min");
    expect(formatIn(NOW + 3 * 3600_000, NOW)).toBe("in 3 h");
    expect(formatIn(NOW + 4 * 86_400_000, NOW)).toBe("in 4 days");
  });

  it("parses numbers leniently", () => {
    expect(parseNumber("1 234.5")).toBe(1234.5);
    expect(parseNumber("0,25")).toBe(0.25);
    expect(parseNumber(".5")).toBe(0.5);
    expect(parseNumber("1e3")).toBe(1000);
    expect(parseNumber("")).toBeUndefined();
    expect(parseNumber("1.2.3")).toBeUndefined();
    expect(parseNumber("abc")).toBeUndefined();
  });

  it("converts datetime-local values both ways", () => {
    const s = toLocalInput(NOW);
    expect(fromLocalInput(s)).toBe(NOW);
    expect(fromLocalInput("2026-02-30")).toBeUndefined();
  });

  it("maps server field errors onto the form", () => {
    expect(
      serverErrors([
        { field: "condition.source", message: "3:5: unknown identifier" },
        { field: "condition.source", message: "4:1: syntax error" },
        { field: "expires_at", message: "must be in the future" },
        { field: "condition.trigger.id", message: "no such condition" },
        { field: "other", message: "?" },
      ]),
    ).toEqual({
      pine: "3:5: unknown identifier\n4:1: syntax error",
      expiresAt: "must be in the future",
      trigger: "no such condition",
      form: "?",
    });
  });

  it("lists channels that are available and turned on", () => {
    const ch = (available: boolean, enabled: boolean) => ({
      available,
      enabled,
      subscriptions: 0,
    });
    const s = {
      ntfy: { ...ch(true, true), topic: "t" },
      web_push: ch(true, false),
      unified_push: ch(false, true),
      email: ch(true, true),
    } as unknown as NotificationSettings;
    expect(readyChannels(s)).toEqual(["ntfy", "email"]);
    expect(readyChannels(undefined)).toEqual([]);
  });

  it("finds alert() calls but not alertcondition() or comments", () => {
    expect(hasAlertCalls('if close > open\n    alert("up", alert.freq_all)')).toBe(true);
    expect(hasAlertCalls("alertcondition(close > open, 'Up')")).toBe(false);
    expect(hasAlertCalls('// alert("x")\nplot(close)')).toBe(false);
    expect(hasAlertCalls('label.new(bar_index, high, "alert(")')).toBe(false);
  });

  it("describes conditions", () => {
    expect(conditionText({ type: "crossing_up", value: 100000 })).toBe(
      "Crossing Up 100000",
    );
    expect(conditionText({ type: "exiting_channel", lower: 1, upper: 2.5 })).toBe(
      "Exiting Channel 1 – 2.5",
    );
    expect(conditionText({ type: "moving_up", percent: 5, bars: 1 })).toBe(
      "Moving Up 5% in 1 bar",
    );
    expect(
      conditionText(
        { type: "pine", source: "", trigger: { type: "alert_condition", id: 0 } },
        { title: "RSI", conditions: [{ id: 0, title: "Oversold" }] },
      ),
    ).toBe("RSI: Oversold");
    expect(
      conditionText({
        type: "pine",
        source: "",
        trigger: { type: "alert_condition", id: 3 },
      }),
    ).toBe("Pine: condition 4");
    expect(
      conditionText(
        { type: "pine", source: "", trigger: { type: "any_alert_call" } },
        { title: "Bar dir", conditions: [] },
      ),
    ).toBe("Bar dir: any alert() call");
  });

  it("shows paused alerts with an error as errors and picks the row action", () => {
    expect(displayState(alert({ state: "paused", error: "Pine runtime error" }))).toBe(
      "error",
    );
    expect(displayState(alert({ state: "paused" }))).toBe("paused");
    expect(primaryAction(alert())).toBe("pause");
    expect(primaryAction(alert({ state: "paused" }))).toBe("resume");
    expect(primaryAction(alert({ state: "triggered" }))).toBe("restart");
    expect(primaryAction(alert({ state: "expired" }))).toBe("restart");
  });
});

describe("list reducer (WebSocket notices)", () => {
  const list = [alert({ id: "b", created_at: 2000 }), alert({ id: "a1" })];

  it("adds and replaces alerts, newest first, ignoring stale notices", () => {
    let r = reduceAlerts(list, {
      type: "alert_state",
      alert: alert({ id: "c", created_at: 3000 }),
    });
    expect(r.list.map((a) => a.id)).toEqual(["c", "b", "a1"]);
    r = reduceAlerts(r.list, {
      type: "alert_state",
      alert: alert({ state: "triggered", updated_at: 2000 }),
    });
    expect(r.list.find((a) => a.id === "a1")?.state).toBe("triggered");
    r = reduceAlerts(r.list, {
      type: "alert_state",
      alert: alert({ state: "paused", updated_at: 1500 }),
    });
    expect(r.list.find((a) => a.id === "a1")?.state).toBe("triggered");
    expect(r.reload).toBe(false);
  });

  it("removes deleted alerts", () => {
    expect(
      reduceAlerts(list, { type: "alert_deleted", alert_id: "b" }).list.map((a) => a.id),
    ).toEqual(["a1"]);
  });

  it("counts triggers once and returns the toast", () => {
    const r = reduceAlerts(list, {
      type: "alert_triggered",
      alert_id: "a1",
      trigger: trigger(),
    });
    const a = r.list.find((x) => x.id === "a1")!;
    expect(a.trigger_count).toBe(1);
    expect(a.last_triggered_at).toBe(5000);
    expect(r.triggered?.alert?.id).toBe("a1");
    // The same trigger again (or an older one) does not count twice.
    const r2 = reduceAlerts(r.list, {
      type: "alert_triggered",
      alert_id: "a1",
      trigger: trigger(),
    });
    expect(r2.list.find((x) => x.id === "a1")!.trigger_count).toBe(1);
  });

  it("reloads on lag, on (re)subscribe and for unknown alerts", () => {
    expect(reduceAlerts(list, { type: "alerts_lagged", dropped: 3 }).reload).toBe(true);
    expect(reduceAlerts(list, { type: "alerts_subscribed", id: 1 }).reload).toBe(true);
    const r = reduceAlerts(list, {
      type: "alert_triggered",
      alert_id: "zzz",
      trigger: trigger({ alert_id: "zzz" }),
    });
    expect(r.reload).toBe(true);
    expect(r.triggered?.trigger.alert_id).toBe("zzz");
  });

  it("upserts without mutating", () => {
    const before = list.slice();
    upsertAlert(list, alert({ id: "x", created_at: 0 }));
    expect(list).toEqual(before);
  });

  it("filters by text and state", () => {
    const all = [
      alert({ id: "1", symbol: "BINANCE:ETHUSDT" }),
      alert({ id: "2", state: "paused", name: "Gold breakout" }),
      alert({ id: "3", state: "triggered" }),
    ];
    expect(filterAlerts(all, "eth", "all").map((a) => a.id)).toEqual(["1"]);
    expect(filterAlerts(all, "", "active").map((a) => a.id)).toEqual(["1"]);
    expect(filterAlerts(all, "", "inactive").map((a) => a.id)).toEqual(["2", "3"]);
    expect(filterAlerts(all, "breakout", "inactive").map((a) => a.id)).toEqual(["2"]);
    expect(filterAlerts(all, "crossing up", "all")).toHaveLength(3);
  });

  it("merges log pages and live triggers", () => {
    const page1 = [trigger({ id: 9 }), trigger({ id: 8 })];
    const page2 = [trigger({ id: 8 }), trigger({ id: 5 })];
    expect(mergeTriggers(page1, page2).map((t) => t.id)).toEqual([9, 8, 5]);
    expect(prependTrigger(page1, trigger({ id: 10 })).map((t) => t.id)).toEqual([
      10, 9, 8,
    ]);
  });
});

describe("alert lines", () => {
  const alerts = [
    alert({ id: "v" }),
    alert({ id: "ch", condition: { type: "entering_channel", lower: 90, upper: 110 } }),
    alert({ id: "mv", condition: { type: "moving_up", percent: 1, bars: 3 } }),
    alert({ id: "off", state: "paused" }),
    alert({ id: "other", symbol: "BINANCE:ETHUSDT" }),
  ];

  it("draws active price levels of the symbol", () => {
    const lines = alertLines(
      alerts,
      "BINANCE:BTCUSDT",
      new Map([["alert:ch:upper", 120]]),
    );
    expect(lines.map((l) => [l.id, l.price])).toEqual([
      ["alert:v", 100000],
      ["alert:ch:lower", 90],
      ["alert:ch:upper", 120],
    ]);
    expect(lines[0]).toMatchObject({
      kind: "order",
      label: "ALERT",
      qty: 100000,
      draggable: true,
      cancellable: true,
    });
  });

  it("parses line ids", () => {
    expect(parseAlertLineId(alertLineId("x-1", "lower"))).toEqual({
      id: "x-1",
      part: "lower",
    });
    expect(parseAlertLineId("alert:x-1")).toEqual({ id: "x-1" });
    expect(parseAlertLineId("ord:5")).toBeUndefined();
  });

  it("maps drags to updates and × to pause", () => {
    expect(
      alertLineAction(alerts, { type: "move", id: "alert:v", price: 101000 }),
    ).toEqual({
      type: "update",
      id: "v",
      lineId: "alert:v",
      price: 101000,
      body: { condition: { type: "crossing_up", value: 101000 } },
    });
    expect(
      alertLineAction(alerts, { type: "move", id: "alert:ch:lower", price: 95 }),
    ).toMatchObject({
      body: { condition: { type: "entering_channel", lower: 95, upper: 110 } },
    });
    expect(
      alertLineAction(alerts, { type: "move", id: "alert:ch:lower", price: 115 }),
    ).toEqual({
      type: "none",
      reason: "The lower bound must stay below the upper one",
    });
    expect(alertLineAction(alerts, { type: "cancel", id: "alert:v" })).toEqual({
      type: "pause",
      id: "v",
    });
    expect(
      alertLineAction(alerts, { type: "move", id: "alert:gone", price: 1 }).type,
    ).toBe("none");
  });
});

describe("newForm", () => {
  it("starts empty without a price and with a month of expiry ready", () => {
    const f = newForm(seed, ["web_push"], NOW);
    expect(f.value).toBe("");
    expect(f.expires).toBe(false);
    expect(fromLocalInput(f.expiresAt)).toBe(NOW + 30 * 24 * 3600_000);
    expect(f.channels).toEqual(["web_push"]);
  });
});

describe("withoutBarValues", () => {
  it("replaces bar placeholders and keeps the rest", () => {
    expect(withoutBarValues("{{ticker}} at {{close}}, vol {{ volume }} {{plot_0}}")).toBe(
      "{{ticker}} at …, vol … {{plot_0}}",
    );
  });
});
