// Feeds the chart's order and position lines from the selected paper account
// and carries out what the user does to them (see lines.ts for the mapping and
// the "confirm by setting" rule). Used by ChartView; `poll` runs after every
// rendered frame.
import { createEffect, createSignal, onCleanup, type Accessor } from "solid-js";
import { errorText } from "../api";
import type { MountedChart } from "../chart/engine";
import { replay } from "../chart/replay";
import { quotes } from "../market/quotes";
import { symbol } from "../state/workspace";
import { currentUser } from "../auth/session";
import * as rest from "./api";
import {
  accountLines,
  lineAction,
  optimisticPrice,
  withOrder,
  withoutOrder,
  type TradingLineEvent,
} from "./lines";
import { loadAccounts, paper, putAccount, selectedAccount } from "./store";
import { chartAlertLines, handleAlertLineEvent } from "../alerts/lines";
import { isAlertLine } from "../alerts/model";

const PREFS_KEY = "candela.chart-trading.v1";

function readShowLines(): boolean {
  try {
    const v = JSON.parse(localStorage.getItem(PREFS_KEY) ?? "null") as {
      lines?: unknown;
    } | null;
    return typeof v?.lines === "boolean" ? v.lines : true;
  } catch {
    return true;
  }
}

const [showTradingLines, setShow] = createSignal(readShowLines());
export { showTradingLines };

/** The setting "Show orders and positions on the chart". */
export function setShowTradingLines(on: boolean): void {
  setShow(on);
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ version: 1, lines: on }));
  } catch {
    // ignore
  }
}

const [lineError, setLineError] = createSignal<string>();
export { lineError };
let errorTimer: ReturnType<typeof setTimeout> | undefined;
function showError(msg: string) {
  setLineError(msg);
  clearTimeout(errorTimer);
  errorTimer = setTimeout(() => setLineError(undefined), 6000);
}

/** Binds the lines to a mounted chart; returns the per-frame poll. */
export function useTradingLines(mounted: Accessor<MountedChart | undefined>): () => void {
  /** Prices of lines the user moved, while the request is in flight. */
  const [pending, setPending] = createSignal<ReadonlyMap<string, number>>(new Map());
  const setPendingPrice = (id: string, price: number | undefined) =>
    setPending((m) => {
      const next = new Map(m);
      if (price === undefined) next.delete(id);
      else next.set(id, price);
      return next;
    });

  // Accounts load with the trading panel; the lines need them too.
  createEffect(() => {
    if (showTradingLines() && currentUser() && paper.status === "idle")
      void loadAccounts();
  });

  // Tick size for snapping drags (else the script context's mintick).
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    const tick = quotes[symbol()]?.tickSize;
    m.chart.setTickSize(tick && tick > 0 ? tick : null);
  });

  let last = "";
  /** Forces the next set (a line the host did not move must snap back). */
  const [resyncs, setResyncs] = createSignal(0);
  const resync = () => {
    last = "";
    setResyncs((n) => n + 1);
  };
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    resyncs();
    // Price alerts share the chart's one set of trading lines (src/alerts/lines.ts);
    // "Show on chart" hides only orders and positions.
    // They belong to the live market, so a replay shows none.
    const lines = replay.active()
      ? []
      : [
          ...(showTradingLines()
            ? accountLines(selectedAccount(), symbol(), pending())
            : []),
          ...chartAlertLines(symbol()),
        ];
    const json = JSON.stringify(lines);
    if (json === last) return;
    try {
      m.chart.setTradingLines(json);
      last = json;
    } catch (err) {
      console.error("setTradingLines failed", err);
    }
    m.invalidate();
  });
  onCleanup(() => {
    last = "";
  });

  const handle = async (e: TradingLineEvent) => {
    const acc = selectedAccount();
    const action = lineAction(acc, e);
    if (action.type === "none" || !acc) {
      // The line snaps back on the next set; say why if the user acted on it.
      if (action.type === "none") showError(action.reason);
      last = "";
      setPending((m) => new Map(m));
      return;
    }
    const opt = optimisticPrice(e, action);
    if (opt) setPendingPrice(opt[0], opt[1]);
    try {
      switch (action.type) {
        case "modify": {
          const order = await rest.modifyOrder(acc.id, action.orderId, action.body);
          const now = selectedAccount();
          if (now?.id === acc.id) putAccount(withOrder(now, order));
          break;
        }
        case "cancel": {
          await rest.cancelOrder(acc.id, action.orderId);
          const now = selectedAccount();
          if (now?.id === acc.id) putAccount(withoutOrder(now, action.orderId));
          break;
        }
        case "close":
          await rest.closePosition(acc.id, action.symbol);
          break;
        case "createExit": {
          const order = await rest.placeOrder(acc.id, action.order);
          const now = selectedAccount();
          if (now?.id === acc.id) putAccount(withOrder(now, order));
          break;
        }
      }
    } catch (err) {
      showError(errorText(err));
      // A failed move snaps back: re-set even if the state did not change.
      last = "";
    } finally {
      if (opt) setPendingPrice(opt[0], undefined);
      else setPending((m) => new Map(m));
    }
  };

  return () => {
    const m = mounted();
    if (!m) return;
    let events: TradingLineEvent[];
    try {
      events = m.chart.takeTradingLineEvents();
    } catch {
      return;
    }
    for (const e of events) {
      if (isAlertLine(e.id)) void handleAlertLineEvent(e, showError).finally(resync);
      else void handle(e);
    }
  };
}
