// Feeds a chart's order and position lines from the account in use (desk.ts)
// and carries out what the user does to them (see lines.ts for the mapping and
// the "confirm by setting" rule). Used by ChartView; `poll` runs after every
// rendered frame.
import { createEffect, createSignal, onCleanup } from "solid-js";
import { errorText } from "../api";
import type { PaperAccount } from "../api/types";
import { replay } from "../chart/replay";
import { quotes } from "../market/quotes";
import type { ChartState } from "../state/chartState";
import { currentUser } from "../auth/session";
import { currentDesk } from "./desk";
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
import { applyDraftEvent, draftLines, isDraftLine, ticketDraft } from "./draft";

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

/** Keeps the lines of `chart` while its view is there; returns the per-frame poll. */
export function useTradingLines({ mounted, symbol }: ChartState): () => void {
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
    // Alerts belong to the live market, so a replay shows none.
    const lines = [
      ...(showTradingLines()
        ? accountLines(currentDesk()?.account(), symbol(), pending())
        : []),
      ...(replay.active() ? [] : chartAlertLines(symbol())),
      // The open order ticket's draft, also when "Show on chart" hides the rest.
      ...draftLines(ticketDraft(), symbol()),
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
    const desk = currentDesk();
    const acc = desk?.account();
    const action = lineAction(acc, e);
    if (action.type === "none" || !desk || !acc) {
      // The line snaps back on the next set; say why if the user acted on it.
      if (action.type === "none") showError(action.reason);
      last = "";
      setPending((m) => new Map(m));
      return;
    }
    /** The server's answer, until its next account state; the practice account has it. */
    const confirm = (change: (acc: PaperAccount) => PaperAccount) => {
      const now = selectedAccount();
      if (!desk.replay && now?.id === acc.id) putAccount(change(now));
    };
    const opt = optimisticPrice(e, action);
    if (opt) setPendingPrice(opt[0], opt[1]);
    try {
      switch (action.type) {
        case "modify": {
          const order = await desk.modifyOrder(acc.id, action.orderId, action.body);
          confirm((now) => withOrder(now, order));
          break;
        }
        case "cancel":
          await desk.cancelOrder(acc.id, action.orderId);
          confirm((now) => withoutOrder(now, action.orderId));
          break;
        case "close":
          await desk.closePosition(acc.id, action.symbol);
          break;
        case "createExit": {
          const order = await desk.placeOrder(acc.id, action.order);
          confirm((now) => withOrder(now, order));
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
      if (isDraftLine(e.id)) {
        // The ticket takes the price; re-set so a refused edit snaps back.
        applyDraftEvent(e);
        resync();
      } else if (isAlertLine(e.id))
        void handleAlertLineEvent(e, showError).finally(resync);
      else void handle(e);
    }
  };
}
