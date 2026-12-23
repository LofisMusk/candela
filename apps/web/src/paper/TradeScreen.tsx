// Phone "Trade" tab: account switcher and summary, positions / orders / history
// lists (tap a row for its actions) and Buy / Sell opening the order ticket sheet.
import { For, Match, Show, Switch, createEffect, createSignal, onMount } from "solid-js";
import { errorText } from "../api";
import type { PaperFill, PaperOrder, PaperPosition, PaperSide } from "../api/types";
import { formatPercent, splitSymbol } from "../market/format";
import { symbol } from "../state/workspace";
import Modal from "../ui/Modal";
import AccountControls from "./AccountControls";
import { setShowTradingLines, showTradingLines } from "./linesSync";
import { formatMoney, formatQty, toneOf } from "./decimal";
import { ModifyOrderDialog } from "./dialogs";
import { formatSymbolPrice, pnlPercent } from "./format";
import { PickStart } from "./DeskView";
import PracticeControls from "./PracticeControls";
import { currentDesk, type TradingDesk } from "./desk";
import OrderTicket from "./OrderTicket";
import { limitPrice, orderLabel, stopPrice } from "./reducer";
import { fillHistory, loadAccounts, loadFills, paper } from "./store";
import { journalFromFill } from "../journal/actions";
import "./paper.css";
import "./trade-screen.css";

type Tab = "positions" | "orders" | "history";
type Sheet =
  | { kind: "ticket"; side: PaperSide }
  | { kind: "position"; p: PaperPosition }
  | { kind: "order"; o: PaperOrder }
  | { kind: "fill"; f: PaperFill };

interface TradeScreenProps {
  onChart: (symbol: string) => void;
}

export default function TradeScreen(props: TradeScreenProps) {
  return (
    <Show
      when={currentDesk()}
      keyed
      fallback={
        <div class="tr">
          <header class="ms-top">
            <h1>Trade</h1>
          </header>
          <PickStart />
        </div>
      }
    >
      {(desk) => <Screen {...props} desk={desk} />}
    </Show>
  );
}

function Screen(props: TradeScreenProps & { desk: TradingDesk }) {
  const { desk } = props;
  const [tab, setTab] = createSignal<Tab>("positions");
  const [sheet, setSheet] = createSignal<Sheet>();
  const [modify, setModify] = createSignal<PaperOrder>();
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  onMount(() => void loadAccounts());
  const acc = desk.account;

  createEffect(() => {
    const a = acc();
    if (a && !desk.replay && tab() === "history" && !fillHistory(a.id)?.loaded)
      void loadFills(a.id);
  });

  const act = async (fn: () => Promise<unknown>) => {
    setError(undefined);
    setBusy(true);
    try {
      await fn();
      setSheet(undefined);
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const ticker = (s: string) => splitSymbol(s).ticker;

  return (
    <div class="tr">
      <header class="ms-top">
        <h1>Trade</h1>
        <span class="ms-spacer" />
        <Show when={desk.replay} fallback={<AccountControls touch />}>
          <PracticeControls touch />
        </Show>
      </header>
      <main class="ms-scroll tr-main">
        <Switch>
          <Match when={desk.replay && !acc()}>
            <p class="muted tr-note">Open the chart to load the replay's bars.</p>
          </Match>
          <Match
            when={!desk.replay && (paper.status === "loading" || paper.status === "idle")}
          >
            <p class="muted tr-note">Loading accounts…</p>
          </Match>
          <Match when={!desk.replay && paper.status === "error"}>
            <p class="tr-note">
              <span class="down">{paper.error}</span>{" "}
              <button
                type="button"
                class="pt-link"
                onClick={() => void loadAccounts(true)}
              >
                Retry
              </button>
            </p>
          </Match>
          <Match when={!acc()}>
            <p class="muted tr-note">
              Create a paper account to trade with your own balance, commission and
              leverage.
            </p>
          </Match>
          <Match when={acc()}>
            {(a) => (
              <>
                <section class="tr-summary" aria-label="Account summary">
                  <div class="tr-equity">
                    <span class="muted">Equity</span>
                    <b>
                      {formatMoney(a().summary.equity)}{" "}
                      <small>{a().config.currency}</small>
                    </b>
                  </div>
                  <dl>
                    <dt>Balance</dt>
                    <dd>{formatMoney(a().summary.balance)}</dd>
                    <dt>Unrealized P&L</dt>
                    <dd class={toneOf(a().summary.unrealized_pnl)}>
                      {formatMoney(a().summary.unrealized_pnl, true)}
                    </dd>
                    <dt>Margin</dt>
                    <dd>{formatMoney(a().summary.margin_used)}</dd>
                    <dt>Free margin</dt>
                    <dd>{formatMoney(a().summary.free_margin)}</dd>
                  </dl>
                  <label class="tr-toggle">
                    <span>Orders and positions on the chart</span>
                    <input
                      type="checkbox"
                      checked={showTradingLines()}
                      onChange={(e) => setShowTradingLines(e.currentTarget.checked)}
                    />
                  </label>
                </section>
                <div class="seg tr-tabs" role="tablist">
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab() === "positions"}
                    classList={{ on: tab() === "positions" }}
                    onClick={() => setTab("positions")}
                  >
                    Positions {a().positions.length || ""}
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab() === "orders"}
                    classList={{ on: tab() === "orders" }}
                    onClick={() => setTab("orders")}
                  >
                    Orders {a().orders.length || ""}
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab() === "history"}
                    classList={{ on: tab() === "history" }}
                    onClick={() => setTab("history")}
                  >
                    History
                  </button>
                </div>
                <Show when={!desk.replay && paper.liveError}>
                  <p class="down tr-note">Live updates failed: {paper.liveError}</p>
                </Show>
                <Switch>
                  <Match when={tab() === "positions"}>
                    <Show
                      when={a().positions.length}
                      fallback={<p class="muted tr-note">No open positions.</p>}
                    >
                      <ul class="tr-list">
                        <For each={a().positions}>
                          {(p) => {
                            const long = () => !p.position.quantity.startsWith("-");
                            const pct = () =>
                              pnlPercent(
                                p.unrealized_pnl,
                                p.position.average_price,
                                p.position.quantity,
                              );
                            return (
                              <li>
                                <button
                                  type="button"
                                  onClick={() => setSheet({ kind: "position", p })}
                                >
                                  <span class="tr-l">
                                    <b>{ticker(p.position.symbol)}</b>
                                    <span class={long() ? "up" : "down"}>
                                      {long() ? "Long" : "Short"}{" "}
                                      {formatQty(p.position.quantity.replace("-", ""))}
                                    </span>
                                    <span class="muted">
                                      @{" "}
                                      {formatSymbolPrice(
                                        p.position.symbol,
                                        p.position.average_price,
                                      )}
                                    </span>
                                  </span>
                                  <span class={`tr-r ${toneOf(p.unrealized_pnl)}`}>
                                    <b>{formatMoney(p.unrealized_pnl, true)}</b>
                                    <span>
                                      {pct() === undefined ? "" : formatPercent(pct()!)}
                                    </span>
                                  </span>
                                </button>
                              </li>
                            );
                          }}
                        </For>
                      </ul>
                    </Show>
                  </Match>
                  <Match when={tab() === "orders"}>
                    <Show
                      when={a().orders.length}
                      fallback={<p class="muted tr-note">No open orders.</p>}
                    >
                      <ul class="tr-list">
                        <For each={a().orders}>
                          {(o) => (
                            <li>
                              <button
                                type="button"
                                onClick={() => setSheet({ kind: "order", o })}
                              >
                                <span class="tr-l">
                                  <b>{ticker(o.symbol)}</b>
                                  <span class={o.side === "buy" ? "up" : "down"}>
                                    {o.side === "buy" ? "Buy" : "Sell"}{" "}
                                    {formatQty(o.quantity)}
                                  </span>
                                  <span class="muted">{orderLabel(o)}</span>
                                </span>
                                <span class="tr-r">
                                  <b>
                                    {formatSymbolPrice(
                                      o.symbol,
                                      limitPrice(o.kind) ?? stopPrice(o.kind),
                                    )}
                                  </b>
                                  <span class="muted">
                                    {o.time_in_force === "day" ? "Day" : "GTC"}
                                  </span>
                                </span>
                              </button>
                            </li>
                          )}
                        </For>
                      </ul>
                    </Show>
                  </Match>
                  <Match when={tab() === "history"}>
                    <Show
                      when={desk.fills()?.items.length}
                      fallback={
                        <p class="muted tr-note">
                          {desk.fills()?.loaded ? "No fills yet." : "Loading…"}
                        </p>
                      }
                    >
                      <ul class="tr-list">
                        <For each={desk.fills()!.items}>
                          {(f) => (
                            <li>
                              <button
                                type="button"
                                onClick={() => setSheet({ kind: "fill", f })}
                              >
                                <span class="tr-l">
                                  <b>{ticker(f.fill.symbol)}</b>
                                  <span class={f.fill.side === "buy" ? "up" : "down"}>
                                    {f.fill.side === "buy" ? "Buy" : "Sell"}{" "}
                                    {formatQty(f.fill.quantity)}
                                  </span>
                                  <span class="muted">
                                    @ {formatSymbolPrice(f.fill.symbol, f.fill.price)}
                                  </span>
                                </span>
                                <span class="tr-r">
                                  <b class={toneOf(f.fill.realized_pnl)}>
                                    {f.fill.realized_pnl === "0"
                                      ? ""
                                      : formatMoney(f.fill.realized_pnl, true)}
                                  </b>
                                  <span class="muted">
                                    {f.fill.imported ? "Imported · " : ""}
                                    {desk.time(f.time)}
                                  </span>
                                </span>
                              </button>
                            </li>
                          )}
                        </For>
                      </ul>
                      <Show when={!desk.replay && fillHistory(a().id)?.next}>
                        <button
                          type="button"
                          class="tr-more"
                          onClick={() => void loadFills(a().id, true)}
                        >
                          Load older fills
                        </button>
                      </Show>
                    </Show>
                  </Match>
                </Switch>
              </>
            )}
          </Match>
        </Switch>
      </main>
      <div class="tr-actions">
        <button
          type="button"
          class="pt-buy"
          disabled={!acc()}
          onClick={() => setSheet({ kind: "ticket", side: "buy" })}
        >
          Buy {ticker(symbol())}
        </button>
        <button
          type="button"
          class="pt-sell"
          disabled={!acc()}
          onClick={() => setSheet({ kind: "ticket", side: "sell" })}
        >
          Sell {ticker(symbol())}
        </button>
      </div>

      <Show when={sheet()}>
        {(s) => (
          <Switch>
            <Match when={s().kind === "ticket" && (s() as { side: PaperSide })}>
              {(t) => (
                <Modal
                  title={`${ticker(symbol())} · ${desk.replay ? "Replay" : "Paper"} order`}
                  mode="sheet"
                  onClose={() => setSheet(undefined)}
                >
                  <OrderTicket touch symbol={symbol()} side={t().side} />
                </Modal>
              )}
            </Match>
            <Match when={s().kind === "position" && (s() as { p: PaperPosition })}>
              {(x) => (
                <Modal
                  title={ticker(x().p.position.symbol)}
                  mode="sheet"
                  onClose={() => setSheet(undefined)}
                >
                  <div class="tr-sheet">
                    <button
                      type="button"
                      class="danger"
                      disabled={busy()}
                      onClick={() =>
                        void act(() =>
                          desk.closePosition(acc()!.id, x().p.position.symbol),
                        )
                      }
                    >
                      Close position at market
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setSheet(undefined);
                        props.onChart(x().p.position.symbol);
                      }}
                    >
                      Open chart
                    </button>
                    <Show when={error()}>
                      <p class="md-error">{error()}</p>
                    </Show>
                  </div>
                </Modal>
              )}
            </Match>
            <Match when={s().kind === "order" && (s() as { o: PaperOrder })}>
              {(x) => (
                <Modal
                  title={`${orderLabel(x().o)} #${x().o.id} · ${ticker(x().o.symbol)}`}
                  mode="sheet"
                  onClose={() => setSheet(undefined)}
                >
                  <div class="tr-sheet">
                    <button
                      type="button"
                      onClick={() => {
                        setModify(x().o);
                        setSheet(undefined);
                      }}
                    >
                      Modify order
                    </button>
                    <button
                      type="button"
                      class="danger"
                      disabled={busy()}
                      onClick={() =>
                        void act(() => desk.cancelOrder(acc()!.id, x().o.id))
                      }
                    >
                      Cancel order
                    </button>
                    <Show when={error()}>
                      <p class="md-error">{error()}</p>
                    </Show>
                  </div>
                </Modal>
              )}
            </Match>
            <Match when={s().kind === "fill" && (s() as { f: PaperFill })}>
              {(x) => (
                <Modal
                  title={`Fill #${x().f.fill.id} · ${ticker(x().f.fill.symbol)}`}
                  mode="sheet"
                  onClose={() => setSheet(undefined)}
                >
                  <div class="tr-sheet">
                    <dl class="tr-kv">
                      <dt>Time</dt>
                      <dd>
                        {desk.replay
                          ? desk.time(x().f.time)
                          : new Date(x().f.time).toLocaleString()}
                      </dd>
                      <dt>Price</dt>
                      <dd>{formatSymbolPrice(x().f.fill.symbol, x().f.fill.price)}</dd>
                      <dt>Commission</dt>
                      <dd>{formatMoney(x().f.fill.commission)}</dd>
                      <dt>Position after</dt>
                      <dd>{formatQty(x().f.fill.position_after)}</dd>
                      <Show when={x().f.fill.imported}>
                        <dt>Source</dt>
                        <dd>Imported from a file</dd>
                      </Show>
                    </dl>
                    <Show when={!desk.replay}>
                      <button
                        type="button"
                        onClick={() => {
                          journalFromFill(acc()!.id, x().f);
                          setSheet(undefined);
                        }}
                      >
                        Add to journal
                      </button>
                    </Show>
                  </div>
                </Modal>
              )}
            </Match>
          </Switch>
        )}
      </Show>
      <Show when={modify()}>
        {(o) => (
          <ModifyOrderDialog
            sheet
            desk={desk}
            accountId={acc()!.id}
            order={o()}
            onClose={() => setModify(undefined)}
          />
        )}
      </Show>
    </div>
  );
}
