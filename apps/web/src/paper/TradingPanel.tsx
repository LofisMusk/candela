// Desktop bottom panel "Paper Trading": account bar with the summary, and tabs
// Positions / Orders / History (fills) / Account summary.
import { For, Match, Show, Switch, createEffect, createSignal, onMount } from "solid-js";
import { errorText } from "../api";
import type { PaperAccount, PaperOrder, PaperSide } from "../api/types";
import { journalFromFill } from "../journal/actions";
import { formatPercent, splitSymbol } from "../market/format";
import Icon from "../ui/Icon";
import AccountControls from "./AccountControls";
import { formatDecimal, formatMoney, formatQty, fromNumber, toneOf } from "./decimal";
import { ModifyOrderDialog } from "./dialogs";
import { formatSymbolPrice, pnlPercent } from "./format";
import { kindLabel, limitPrice, orderLabel, stopPrice } from "./reducer";
import { fillHistory, loadAccounts, loadFills, paper } from "./store";
import DeskView from "./DeskView";
import PracticeControls from "./PracticeControls";
import type { TradingDesk } from "./desk";
import { setShowTradingLines, showTradingLines } from "./linesSync";
import "./paper.css";

type Tab = "positions" | "orders" | "history" | "summary";

export interface TradingPanelProps {
  onTicket: (side: PaperSide) => void;
  onSymbol: (symbol: string) => void;
}

export default function TradingPanel(props: TradingPanelProps) {
  return <DeskView>{(desk) => <AccountPanel {...props} desk={desk} />}</DeskView>;
}

function AccountPanel(props: TradingPanelProps & { desk: TradingDesk }) {
  const { desk } = props;
  const [tab, setTab] = createSignal<Tab>("positions");
  const [modify, setModify] = createSignal<PaperOrder>();
  const [actionError, setActionError] = createSignal<string>();
  const [pending, setPending] = createSignal<Record<string, boolean>>({});
  onMount(() => void loadAccounts());

  const acc = desk.account;
  const cur = () => acc()?.config.currency ?? "";
  const run = async (key: string, fn: () => Promise<unknown>) => {
    setActionError(undefined);
    setPending({ ...pending(), [key]: true });
    try {
      await fn();
    } catch (err) {
      setActionError(errorText(err));
    } finally {
      const { [key]: _, ...rest } = pending();
      setPending(rest);
    }
  };

  createEffect(() => {
    const a = acc();
    if (a && !desk.replay && tab() === "history" && !fillHistory(a.id)?.loaded)
      void loadFills(a.id);
  });

  const tabs = (): { id: Tab; label: string }[] => [
    {
      id: "positions",
      label: `Positions${acc()?.positions.length ? ` ${acc()!.positions.length}` : ""}`,
    },
    {
      id: "orders",
      label: `Orders${acc()?.orders.length ? ` ${acc()!.orders.length}` : ""}`,
    },
    { id: "history", label: "History" },
    { id: "summary", label: "Account summary" },
  ];

  const Sym = (p: { symbol: string }) => (
    <button type="button" class="pt-sym" onClick={() => props.onSymbol(p.symbol)}>
      {splitSymbol(p.symbol).ticker}
    </button>
  );

  return (
    <div class="pt">
      <div class="pt-bar">
        <Show when={desk.replay} fallback={<AccountControls />}>
          <PracticeControls />
        </Show>
        <Show when={acc()}>
          {(a) => (
            <dl class="pt-kpis">
              <dt>Balance</dt>
              <dd>{formatMoney(a().summary.balance)}</dd>
              <dt>Equity</dt>
              <dd>{formatMoney(a().summary.equity)}</dd>
              <dt>Unrealized P&L</dt>
              <dd class={toneOf(a().summary.unrealized_pnl)}>
                {formatMoney(a().summary.unrealized_pnl, true)}
              </dd>
              <dt>Margin</dt>
              <dd>{formatMoney(a().summary.margin_used)}</dd>
              <dt>Free margin</dt>
              <dd>{formatMoney(a().summary.free_margin)}</dd>
              <dd class="muted">{cur()}</dd>
            </dl>
          )}
        </Show>
        <span class="ds-spacer" />
        <Show when={!desk.replay && paper.liveError}>
          <span class="down small" title={paper.liveError}>
            Live updates failed
          </span>
        </Show>
        <button type="button" class="pt-buy" onClick={() => props.onTicket("buy")}>
          Buy
        </button>
        <button type="button" class="pt-sell" onClick={() => props.onTicket("sell")}>
          Sell
        </button>
      </div>
      <div class="pt-tabs" role="tablist">
        <For each={tabs()}>
          {(t) => (
            <button
              type="button"
              role="tab"
              aria-selected={tab() === t.id}
              classList={{ current: tab() === t.id }}
              onClick={() => setTab(t.id)}
            >
              {t.label}
            </button>
          )}
        </For>
        <label
          class="pt-check"
          title="Draw this account's orders and positions on the chart; drag them to modify"
        >
          <input
            type="checkbox"
            checked={showTradingLines()}
            onChange={(e) => setShowTradingLines(e.currentTarget.checked)}
          />
          Show on chart
        </label>
        <Show when={actionError()}>
          <span class="pt-error" role="alert">
            {actionError()}
            <button type="button" aria-label="Dismiss" onClick={() => setActionError()}>
              <Icon name="close" size={14} />
            </button>
          </span>
        </Show>
      </div>
      <div class="pt-body" role="tabpanel">
        <Switch>
          <Match when={desk.replay && !acc()}>
            <p class="muted pt-empty">Loading bars…</p>
          </Match>
          <Match
            when={!desk.replay && (paper.status === "loading" || paper.status === "idle")}
          >
            <p class="muted pt-empty">Loading accounts…</p>
          </Match>
          <Match when={!desk.replay && paper.status === "error"}>
            <p class="pt-empty">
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
            <p class="muted pt-empty">
              No paper account yet. Create one with your own balance, commission and
              leverage.
            </p>
          </Match>
          <Match when={tab() === "positions"}>
            <Show
              when={acc()!.positions.length}
              fallback={<p class="muted pt-empty">No open positions.</p>}
            >
              <table class="pt-table">
                <thead>
                  <tr>
                    <th>Symbol</th>
                    <th>Side</th>
                    <th class="n">Qty</th>
                    <th class="n">Avg price</th>
                    <th class="n">Last</th>
                    <th class="n">Unrealized P&L</th>
                    <th class="n">P&L %</th>
                    <th class="n">Notional</th>
                    <th class="n">Margin</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  <For each={acc()!.positions}>
                    {(p) => {
                      const long = () => !p.position.quantity.startsWith("-");
                      const pct = () =>
                        pnlPercent(
                          p.unrealized_pnl,
                          p.position.average_price,
                          p.position.quantity,
                        );
                      const key = () => `close:${p.position.symbol}`;
                      return (
                        <tr>
                          <td>
                            <Sym symbol={p.position.symbol} />
                          </td>
                          <td class={long() ? "up" : "down"}>
                            {long() ? "Long" : "Short"}
                          </td>
                          <td class="n">
                            {formatQty(p.position.quantity.replace("-", ""))}
                          </td>
                          <td class="n">
                            {formatSymbolPrice(
                              p.position.symbol,
                              p.position.average_price,
                            )}
                          </td>
                          <td class="n">
                            {formatSymbolPrice(p.position.symbol, p.mark_price)}
                          </td>
                          <td class={`n ${toneOf(p.unrealized_pnl)}`}>
                            {formatMoney(p.unrealized_pnl, true)}
                          </td>
                          <td class={`n ${toneOf(p.unrealized_pnl)}`}>
                            {pct() === undefined ? "—" : formatPercent(pct()!)}
                          </td>
                          <td class="n">{formatMoney(p.notional)}</td>
                          <td class="n">{formatMoney(p.margin)}</td>
                          <td class="pt-actions">
                            <button
                              type="button"
                              class="pt-act"
                              disabled={pending()[key()]}
                              title="Close the position with a market order"
                              onClick={() =>
                                void run(key(), () =>
                                  desk.closePosition(acc()!.id, p.position.symbol),
                                )
                              }
                            >
                              Close
                            </button>
                          </td>
                        </tr>
                      );
                    }}
                  </For>
                </tbody>
              </table>
            </Show>
          </Match>
          <Match when={tab() === "orders"}>
            <Show
              when={acc()!.orders.length}
              fallback={<p class="muted pt-empty">No open orders.</p>}
            >
              <table class="pt-table">
                <thead>
                  <tr>
                    <th class="n">#</th>
                    <th>Symbol</th>
                    <th>Side</th>
                    <th>Type</th>
                    <th class="n">Qty</th>
                    <th class="n">Filled</th>
                    <th class="n">Limit</th>
                    <th class="n">Stop</th>
                    <th>TIF</th>
                    <th>Status</th>
                    <th>Placed</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  <For each={acc()!.orders}>
                    {(o) => {
                      const key = () => `cancel:${o.id}`;
                      return (
                        <tr>
                          <td class="n muted">{o.id}</td>
                          <td>
                            <Sym symbol={o.symbol} />
                          </td>
                          <td class={o.side === "buy" ? "up" : "down"}>
                            {o.side === "buy" ? "Buy" : "Sell"}
                          </td>
                          <td title={o.tag ?? undefined}>
                            {orderLabel(o)}
                            <Show when={o.leg}>
                              <span class="muted"> · {kindLabel(o.kind)}</span>
                            </Show>
                            <Show when={o.reduce_only && !o.leg}>
                              <span class="muted"> · reduce-only</span>
                            </Show>
                          </td>
                          <td class="n">{formatQty(o.quantity)}</td>
                          <td class="n">{formatQty(o.filled_quantity)}</td>
                          <td class="n">
                            {formatSymbolPrice(o.symbol, limitPrice(o.kind))}
                          </td>
                          <td class="n">
                            {formatSymbolPrice(o.symbol, stopPrice(o.kind))}
                          </td>
                          <td>{o.time_in_force === "day" ? "Day" : "GTC"}</td>
                          <td class="muted">
                            {o.triggered
                              ? "Triggered"
                              : o.filled_quantity !== "0"
                                ? "Partly filled"
                                : o.parent
                                  ? `Bracket of #${o.parent}`
                                  : o.oco_group
                                    ? "OCO"
                                    : "Working"}
                          </td>
                          <td class="muted">{desk.time(o.created_at)}</td>
                          <td class="pt-actions">
                            <button
                              type="button"
                              class="pt-act"
                              onClick={() => setModify(o)}
                            >
                              Modify
                            </button>
                            <button
                              type="button"
                              class="pt-act"
                              disabled={pending()[key()]}
                              onClick={() =>
                                void run(key(), () => desk.cancelOrder(acc()!.id, o.id))
                              }
                            >
                              Cancel
                            </button>
                          </td>
                        </tr>
                      );
                    }}
                  </For>
                </tbody>
              </table>
            </Show>
          </Match>
          <Match when={tab() === "history"}>
            <FillsTable
              desk={desk}
              accountId={acc()!.id}
              currency={cur()}
              onSymbol={props.onSymbol}
            />
          </Match>
          <Match when={tab() === "summary"}>
            <AccountSummary account={acc()!} />
          </Match>
        </Switch>
      </div>
      <Show when={modify()}>
        {(o) => (
          <ModifyOrderDialog
            desk={desk}
            accountId={acc()!.id}
            order={o()}
            onClose={() => setModify()}
          />
        )}
      </Show>
    </div>
  );
}

function FillsTable(props: {
  desk: TradingDesk;
  accountId: string;
  currency: string;
  onSymbol: (s: string) => void;
}) {
  const h = () => props.desk.fills();
  /** Pages and the journal are the server's. */
  const older = () => (props.desk.replay ? undefined : fillHistory(props.accountId));
  return (
    <Show
      when={h()?.items.length}
      fallback={
        <p class="muted pt-empty">
          {h()?.error ? (
            <span class="down">{h()!.error}</span>
          ) : h()?.loaded ? (
            "No fills yet."
          ) : (
            "Loading…"
          )}
        </p>
      }
    >
      <table class="pt-table">
        <thead>
          <tr>
            <th>Time</th>
            <th>Symbol</th>
            <th>Side</th>
            <th class="n">Qty</th>
            <th class="n">Price</th>
            <th class="n">Commission</th>
            <th class="n">Realized P&L</th>
            <th class="n">Position after</th>
            <th class="n">Order</th>
            <th />
          </tr>
        </thead>
        <tbody>
          <For each={h()!.items}>
            {(f) => (
              <tr>
                <td class="muted">{props.desk.time(f.time)}</td>
                <td>
                  <button
                    type="button"
                    class="pt-sym"
                    onClick={() => props.onSymbol(f.fill.symbol)}
                  >
                    {splitSymbol(f.fill.symbol).ticker}
                  </button>
                </td>
                <td class={f.fill.side === "buy" ? "up" : "down"}>
                  {f.fill.side === "buy" ? "Buy" : "Sell"}
                  <Show when={f.fill.liquidation}>
                    <span class="down"> · liquidation</span>
                  </Show>
                  <Show when={f.fill.imported}>
                    <span class="muted"> · imported</span>
                  </Show>
                </td>
                <td class="n">{formatQty(f.fill.quantity)}</td>
                <td class="n">{formatSymbolPrice(f.fill.symbol, f.fill.price)}</td>
                <td class="n">{formatMoney(f.fill.commission)}</td>
                <td class={`n ${toneOf(f.fill.realized_pnl)}`}>
                  {f.fill.realized_pnl === "0"
                    ? "—"
                    : formatMoney(f.fill.realized_pnl, true)}
                </td>
                <td class="n">{formatDecimal(f.fill.position_after)}</td>
                <td class="n muted">{f.fill.order_id ?? "—"}</td>
                <td class="pt-actions">
                  <Show when={!props.desk.replay}>
                    <button
                      type="button"
                      class="pt-act"
                      title="Write a journal entry linked to this fill"
                      onClick={() => journalFromFill(props.accountId, f)}
                    >
                      Add to journal
                    </button>
                  </Show>
                </td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <div class="pt-more">
        <Show when={older() && older()!.next !== null}>
          <button
            type="button"
            class="pt-link"
            disabled={older()!.loading}
            onClick={() => void loadFills(props.accountId, true)}
          >
            {older()!.loading ? "Loading…" : "Load older fills"}
          </button>
        </Show>
      </div>
    </Show>
  );
}

/** Every number of the account: valuation, lifetime stats and settings. */
function AccountSummary(props: { account: PaperAccount }) {
  return (
    <Show when={props.account}>
      {(a) => {
        const s = () => a().summary;
        const c = () => a().config;
        const lvl = () =>
          s().margin_level
            ? `${formatDecimal(fromNumber(Number(s().margin_level) * 100), { decimals: 0 })} %`
            : "—";
        return (
          <div class="pt-summary">
            <section>
              <h3>Valuation ({s().currency})</h3>
              <dl>
                <dt>Balance</dt>
                <dd>{formatMoney(s().balance)}</dd>
                <dt>Unrealized P&L</dt>
                <dd class={toneOf(s().unrealized_pnl)}>
                  {formatMoney(s().unrealized_pnl, true)}
                </dd>
                <dt>Equity</dt>
                <dd>{formatMoney(s().equity)}</dd>
                <dt>Margin used</dt>
                <dd>{formatMoney(s().margin_used)}</dd>
                <dt>Maintenance margin</dt>
                <dd>{formatMoney(s().maintenance_margin)}</dd>
                <dt>Free margin</dt>
                <dd>{formatMoney(s().free_margin)}</dd>
                <dt>Margin level</dt>
                <dd>{lvl()}</dd>
              </dl>
            </section>
            <section>
              <h3>Since opening or last reset</h3>
              <dl>
                <dt>Realized P&L</dt>
                <dd class={toneOf(s().stats.realized_pnl)}>
                  {formatMoney(s().stats.realized_pnl, true)}
                </dd>
                <dt>Commission paid</dt>
                <dd>{formatMoney(s().stats.commission)}</dd>
                <dt>Net deposits</dt>
                <dd>{formatMoney(s().stats.net_deposits, true)}</dd>
                <dt>Fills</dt>
                <dd>{s().stats.fills}</dd>
                <dt>Liquidations</dt>
                <dd>{s().stats.liquidations}</dd>
              </dl>
            </section>
            <section>
              <h3>Settings</h3>
              <dl>
                <dt>Starting balance</dt>
                <dd>{formatMoney(c().starting_balance)}</dd>
                <dt>Leverage</dt>
                <dd>{formatDecimal(c().leverage ?? "1")}×</dd>
                <dt>Commission</dt>
                <dd>{commissionText(a().config.commission)}</dd>
                <dt>Maintenance</dt>
                <dd>{formatDecimal(c().maintenance_margin ?? "0.5")}</dd>
                <dt>Short selling</dt>
                <dd>{c().allow_short === false ? "Off" : "On"}</dd>
                <dt>Slippage</dt>
                <dd>
                  {c().slippage?.type === "ticks"
                    ? `${(c().slippage as { ticks: number }).ticks} ticks`
                    : c().slippage?.type === "percent"
                      ? `${(c().slippage as { percent: string }).percent} %`
                      : "None"}
                </dd>
              </dl>
            </section>
          </div>
        );
      }}
    </Show>
  );
}

function commissionText(
  c: { per_order?: string; percent?: string; per_unit?: string } | null | undefined,
): string {
  const parts: string[] = [];
  if (c?.per_order && Number(c.per_order))
    parts.push(`${formatDecimal(c.per_order)} per order`);
  if (c?.percent && Number(c.percent)) parts.push(`${formatDecimal(c.percent)} %`);
  if (c?.per_unit && Number(c.per_unit))
    parts.push(`${formatDecimal(c.per_unit)} per unit`);
  return parts.join(" + ") || "None";
}
