// What a bar replay asks and tells about its practice account: before it goes where the
// account cannot follow, when the chart shows another symbol than the open position, and
// how it went once the replay is over. The bar under the chart renders them.
import { For, Match, Show, Switch, type JSX } from "solid-js";
import { formatDateTime } from "../chart/dateInput";
import { splitSymbol } from "../market/format";
import { replayChart } from "../chart/replay";
import { chartList } from "../state/workspace";
import Modal, { Confirm } from "../ui/Modal";
import { formatDecimal, formatMoney, formatQty, toneOf } from "./decimal";
import { formatSymbolPrice } from "./format";
import type { PracticeReport } from "./practice";
import { practice } from "./practiceStore";
import "./paper.css";

const ticker = (symbol: string) => splitSymbol(symbol).ticker;
/** The replayed chart shows `symbol` again; another chart may be the active one. */
const backTo = (symbol: string) => chartList.setSymbol(symbol, replayChart());

export default function ReplayDialogs(props: { touch?: boolean }) {
  const mode = () => (props.touch ? "sheet" : "dialog");
  return (
    <Switch>
      <Match when={practice.report()}>
        {(r) => <Summary report={r()} touch={props.touch} />}
      </Match>
      <Match when={practice.question()?.kind === "back"}>
        <Confirm
          title="Go back in time"
          mode={mode()}
          message={
            <p>
              The replay account starts over: its trades, positions and orders are
              dropped.
            </p>
          }
          confirm="Go back and reset"
          danger
          onConfirm={() => practice.answer(true)}
          onClose={() => practice.answer(false)}
        />
      </Match>
      <Match when={practice.question()?.kind === "gap"}>
        <Confirm
          title="Close positions first"
          mode={mode()}
          message={
            <p>
              The bars between here and there are not loaded, so open positions and orders
              cannot be followed. Close the positions at the last price, cancel the orders
              and go on?
            </p>
          }
          confirm="Close and go"
          onConfirm={() => practice.answer(true)}
          onClose={() => practice.answer(false)}
        />
      </Match>
      <Match when={practice.conflict()}>
        {(symbol) => (
          <Modal
            title="Close positions first"
            mode={mode()}
            width={400}
            onClose={() => backTo(symbol())}
            footer={
              <>
                <button type="button" class="pd-btn" onClick={() => backTo(symbol())}>
                  Back to {ticker(symbol())}
                </button>
                <button
                  type="button"
                  class="pd-btn primary"
                  onClick={() => practice.flatten()}
                >
                  Close and switch
                </button>
              </>
            }
          >
            <div class="md-text">
              <p>
                The replay account has a position or orders in {ticker(symbol())}. The
                replay follows one symbol at a time, so they have to go before another one
                can be replayed: positions are closed at the last price, orders cancelled.
              </p>
            </div>
          </Modal>
        )}
      </Match>
    </Switch>
  );
}

/** UTC, which the table's head says. */
function when(ms: number): string {
  const { date, time } = formatDateTime(ms);
  return `${date} ${time}`;
}

function Summary(props: { report: PracticeReport; touch?: boolean }) {
  const r = () => props.report;
  const percent = (v: string | null, sign = false) =>
    v === null ? "—" : `${formatDecimal(v, { decimals: 2, sign })} %`;
  const open = () => r().trades.filter((t) => t.exit_time === null).length;
  const Row = (p: { label: string; children: JSX.Element; tone?: string }) => (
    <div>
      <dt>{p.label}</dt>
      <dd class={p.tone}>{p.children}</dd>
    </div>
  );
  return (
    <Modal
      title="Replay results"
      mode={props.touch ? "full" : "dialog"}
      width={800}
      onClose={() => practice.closeReport()}
      footer={
        <button
          type="button"
          class="pd-btn primary"
          onClick={() => practice.closeReport()}
        >
          Close
        </button>
      }
    >
      <dl class="rs-kpis">
        <Row label="Net P&L" tone={toneOf(r().net_profit)}>
          {formatMoney(r().net_profit, true)} {r().currency}{" "}
          <small>{percent(r().net_profit_percent, true)}</small>
        </Row>
        <Row label="Trades">
          {r().closed_trades}
          <Show when={open()}>
            {" "}
            <small>+ {open()} open</small>
          </Show>
        </Row>
        <Row label="Win rate">{percent(r().win_rate)}</Row>
        <Row label="Profit factor">
          {r().profit_factor === null
            ? "—"
            : formatDecimal(r().profit_factor, { decimals: 2 })}
        </Row>
        <Row label="Largest drawdown">
          {formatMoney(r().max_drawdown)}{" "}
          <small>{percent(r().max_drawdown_percent)}</small>
        </Row>
        <Row label="Commission">{formatMoney(r().commission)}</Row>
      </dl>
      <div class="rs-trades">
        <table class="pt-table">
          <thead>
            <tr>
              <th class="n">#</th>
              <th>Symbol</th>
              <th>Side</th>
              <th class="n">Qty</th>
              <th>Entry (UTC)</th>
              <th class="n">Price</th>
              <th>Exit (UTC)</th>
              <th class="n">Price</th>
              <th class="n">P&L</th>
            </tr>
          </thead>
          <tbody>
            <For each={r().trades}>
              {(t, i) => (
                <tr>
                  <td class="n muted">{i() + 1}</td>
                  <td>{ticker(t.symbol)}</td>
                  <td class={t.side === "buy" ? "up" : "down"}>
                    {t.side === "buy" ? "Long" : "Short"}
                  </td>
                  <td class="n">{formatQty(t.quantity)}</td>
                  <td class="muted">{when(t.entry_time)}</td>
                  <td class="n">{formatSymbolPrice(t.symbol, t.entry_price)}</td>
                  <td class="muted">
                    {t.exit_time === null
                      ? "Open"
                      : `${when(t.exit_time)}${t.liquidated ? " · liquidated" : ""}`}
                  </td>
                  <td class="n">
                    {t.exit_price === null
                      ? "—"
                      : formatSymbolPrice(t.symbol, t.exit_price)}
                  </td>
                  <td class={`n ${toneOf(t.profit)}`}>{formatMoney(t.profit, true)}</td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
      <p class="fm-hint">
        P&L is after commission; an open position counts at the last replayed price.
        Drawdown is measured at bar closes. These results are not saved.
      </p>
    </Modal>
  );
}
