// Strategy Tester (desktop bottom tab; phones: More → Strategy Tester): the
// report of the active strategy in four tabs, Overview (headline numbers and
// the equity curve), Performance summary, List of trades and Properties.
import { For, Match, Show, Switch, createMemo, createSignal } from "solid-js";
import { quotes } from "../market/quotes";
import { splitSymbol, timeframeLabel } from "../market/format";
import { indicatorTitle } from "../pine/store";
import EquityChart from "./EquityChart";
import {
  count,
  dateTime,
  diagnosticText,
  overviewMetrics,
  performanceRows,
  propertyRows,
  tradeRows,
  type Cell,
  type Metric,
} from "./format";
import { activeStrategy, chartStrategies, selectStrategy, testerResult } from "./store";
import "../paper/paper.css";
import "./strategy.css";

type Tab = "overview" | "performance" | "trades" | "properties";
const TABS: [Tab, string][] = [
  ["overview", "Overview"],
  ["performance", "Performance summary"],
  ["trades", "List of trades"],
  ["properties", "Properties"],
];

const toneClass = (t: -1 | 0 | 1) => (t > 0 ? "up" : t < 0 ? "down" : "");

function CellView(props: { cell: Cell }) {
  return (
    <>
      <span class={toneClass(props.cell.tone)}>{props.cell.value}</span>
      <Show when={props.cell.sub}>
        <span class="st-sub">{props.cell.sub}</span>
      </Show>
    </>
  );
}

function Metrics(props: { items: Metric[] }) {
  return (
    <dl class="st-metrics">
      <For each={props.items}>
        {(m) => (
          <div>
            <dt>{m.label}</dt>
            <dd>
              <span class={toneClass(m.tone)}>{m.value}</span>
              <Show when={m.sub}>
                <span class="st-sub">{m.sub}</span>
              </Show>
            </dd>
          </div>
        )}
      </For>
    </dl>
  );
}

export interface StrategyTesterProps {
  /** Phones: 44 px targets, no settings button. */
  touch?: boolean;
  /** Opens the inputs form of the strategy (an indicator uid). */
  onSettings?: (uid: string) => void;
  /** Opens the indicators dialog at its Strategies section. */
  onAddStrategy?: () => void;
}

export default function StrategyTester(props: StrategyTesterProps) {
  const [tab, setTab] = createSignal<Tab>("overview");
  const r = testerResult;
  const report = () => r().report;
  const decimals = () => (r().symbol ? quotes[r().symbol!]?.decimals : undefined);
  const timeZone = () => {
    const z = r().symbol ? quotes[r().symbol!]?.timezone : undefined;
    return z || "UTC";
  };

  const overview = createMemo(() => (report() ? overviewMetrics(report()!) : []));
  const perf = createMemo(() => (report() ? performanceRows(report()!) : undefined));
  const trades = createMemo(() =>
    report() ? tradeRows(report()!, { decimals: decimals(), timeZone: timeZone() }) : [],
  );
  const props_ = createMemo(() => (report() ? propertyRows(report()!) : []));

  const range = () => {
    const x = r();
    if (!x.bars) return "";
    return `${count(x.bars)} bars · ${dateTime(x.firstTime, timeZone())} – ${dateTime(x.lastTime, timeZone())}`;
  };

  return (
    <div class="pt st" classList={{ touch: !!props.touch }}>
      <div class="pt-bar st-bar">
        <Show
          when={activeStrategy()}
          fallback={<span class="muted">No strategy on the chart</span>}
        >
          {(a) => (
            <>
              <Show
                when={chartStrategies().length > 1}
                fallback={<strong class="st-title">{indicatorTitle(a())}</strong>}
              >
                <select
                  class="st-select"
                  aria-label="Strategy"
                  value={a().uid}
                  onChange={(e) => selectStrategy(e.currentTarget.value)}
                >
                  <For each={chartStrategies()}>
                    {(s) => <option value={s.uid}>{indicatorTitle(s)}</option>}
                  </For>
                </select>
              </Show>
              <Show when={r().symbol}>
                <span class="muted st-series">
                  {splitSymbol(r().symbol!).ticker} · {timeframeLabel(r().timeframe!)}
                  <Show when={range()}> · {range()}</Show>
                </span>
              </Show>
              <span class="ds-spacer" />
              <Show when={!a().visible}>
                <span class="muted small">Hidden: trades are not drawn</span>
              </Show>
              <Show when={props.onSettings}>
                <button
                  type="button"
                  class="pt-act"
                  onClick={() => props.onSettings?.(a().uid)}
                >
                  Settings…
                </button>
              </Show>
            </>
          )}
        </Show>
      </div>
      <Show when={activeStrategy()}>
        <div class="pt-tabs" role="tablist" aria-label="Report">
          <For each={TABS}>
            {([id, label]) => (
              <button
                type="button"
                role="tab"
                aria-selected={tab() === id}
                classList={{ current: tab() === id }}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            )}
          </For>
        </div>
      </Show>
      <div class="pt-body st-body" role="tabpanel">
        <Switch>
          <Match when={!activeStrategy()}>
            <div class="pt-empty muted st-empty">
              <p>
                Add a strategy from the Indicators dialog (Strategies) or write one with{" "}
                <code>strategy()</code> in the Pine Editor to backtest it on this chart.
              </p>
              <Show when={props.onAddStrategy}>
                <button
                  type="button"
                  class="pt-act"
                  onClick={() => props.onAddStrategy?.()}
                >
                  Add strategy
                </button>
              </Show>
            </div>
          </Match>
          <Match when={r().status === "error"}>
            <div class="pt-empty st-error" role="alert">
              <p class="down">
                {r().diagnostics ? "The strategy could not run:" : (r().error ?? "Error")}
              </p>
              <Show when={r().diagnostics}>
                <ul>
                  <For each={r().diagnostics}>{(d) => <li>{diagnosticText(d)}</li>}</For>
                </ul>
              </Show>
            </div>
          </Match>
          <Match when={!report()}>
            <p class="pt-empty muted">
              {r().status === "waiting" ? "Waiting for the chart's bars…" : "Running…"}
            </p>
          </Match>
          <Match when={tab() === "overview"}>
            <Metrics items={overview()} />
            <div class="st-chart">
              <EquityChart points={report()!.equity} currency={report()!.currency} />
              <div class="st-legend muted small">
                <span class="st-key eq" /> Equity
                <span class="st-key bh" /> Buy & hold
                <span class="st-key dd" /> Drawdown
              </div>
            </div>
          </Match>
          <Match when={tab() === "performance"}>
            <div class="st-perf">
              <table class="pt-table st-table">
                <thead>
                  <tr>
                    <th />
                    <th class="n">All</th>
                    <th class="n">Long</th>
                    <th class="n">Short</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={perf()!.rows}>
                    {(row) => (
                      <tr>
                        <td>{row.label}</td>
                        <For each={row.cells}>
                          {(c) => (
                            <td class="n">
                              <CellView cell={c} />
                            </td>
                          )}
                        </For>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
              <Metrics items={perf()!.account} />
            </div>
          </Match>
          <Match when={tab() === "trades"}>
            <Show
              when={trades().length}
              fallback={<p class="pt-empty muted">No trades in this range.</p>}
            >
              <table class="pt-table st-table st-trades">
                <thead>
                  <tr>
                    <th class="n">#</th>
                    <th>Type</th>
                    <th>Signal</th>
                    <th>Date/time</th>
                    <th class="n">Price</th>
                    <th class="n">Qty</th>
                    <th class="n">Profit</th>
                    <th class="n">Cum. profit</th>
                    <th class="n">Run-up</th>
                    <th class="n">Drawdown</th>
                    <th class="n">Bars</th>
                  </tr>
                </thead>
                <For each={trades()}>
                  {(t) => (
                    <tbody class="st-trade">
                      <tr>
                        <td class="n" rowSpan={2}>
                          {t.num}
                        </td>
                        <td>
                          Exit {t.direction.toLowerCase()}
                          <Show when={t.open}>
                            <span class="st-open">Open</span>
                          </Show>
                        </td>
                        <td>{t.exit.signal}</td>
                        <td>{t.exit.time}</td>
                        <td class="n">{t.exit.price}</td>
                        <td class="n" rowSpan={2}>
                          {t.qty}
                        </td>
                        <td class="n" rowSpan={2}>
                          <CellView cell={t.profit} />
                        </td>
                        <td class="n" rowSpan={2}>
                          <CellView cell={t.cumulative} />
                        </td>
                        <td class="n" rowSpan={2}>
                          <CellView cell={t.runUp} />
                        </td>
                        <td class="n" rowSpan={2}>
                          <CellView cell={t.drawdown} />
                        </td>
                        <td class="n" rowSpan={2}>
                          {t.bars}
                        </td>
                      </tr>
                      <tr>
                        <td class={t.direction === "Long" ? "up" : "down"}>
                          Entry {t.direction.toLowerCase()}
                        </td>
                        <td>{t.entry.signal}</td>
                        <td>{t.entry.time}</td>
                        <td class="n">{t.entry.price}</td>
                      </tr>
                    </tbody>
                  )}
                </For>
              </table>
            </Show>
          </Match>
          <Match when={tab() === "properties"}>
            <dl class="st-props">
              <For each={props_()}>
                {([k, v]) => (
                  <>
                    <dt>{k}</dt>
                    <dd>{v}</dd>
                  </>
                )}
              </For>
              <dt>Symbol</dt>
              <dd>{r().symbol}</dd>
              <dt>Timeframe</dt>
              <dd>{timeframeLabel(r().timeframe ?? "")}</dd>
              <dt>Trading range</dt>
              <dd>{range()}</dd>
            </dl>
            <p class="muted small st-note">
              Properties come from the script's <code>strategy()</code> call. Times in{" "}
              {timeZone()}.
            </p>
          </Match>
        </Switch>
      </div>
    </div>
  );
}
