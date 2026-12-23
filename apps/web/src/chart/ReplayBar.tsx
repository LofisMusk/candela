// The controls of the bar replay, a row under the chart. It is there from the moment the
// start is being picked until the user leaves, so it also says that the chart is not live.
import { For, Show, createSignal } from "solid-js";
import { formatMoney, toneOf } from "../paper/decimal";
import ReplayDialogs from "../paper/ReplayDialogs";
import { practice } from "../paper/practiceStore";
import Icon from "../ui/Icon";
import GoToDate from "./GoToDate";
import { REPLAY_SPEEDS } from "./replayControl";
import { replay, replayChart } from "./replay";
import { chartList } from "../state/workspace";
import { splitSymbol } from "../market/format";
import { screenshotTime } from "./screenshot";
import "./replay.css";

export default function ReplayBar(props: { touch?: boolean }) {
  return (
    <>
      <Bar touch={props.touch} />
      <ReplayDialogs touch={props.touch} />
    </>
  );
}

function Bar(props: { touch?: boolean }) {
  const [dateDialog, setDateDialog] = createSignal(false);
  const running = () => replay.time() !== undefined;
  return (
    <Show when={replay.active()}>
      <div
        class="rp-bar"
        classList={{ touch: props.touch }}
        role="toolbar"
        aria-label="Bar replay"
      >
        <span class="rp-tag">Replay</span>
        <Show
          when={!replay.picking()}
          fallback={
            <span class="rp-text" role="status">
              {props.touch ? "Tap" : "Click"} the bar to start from
            </span>
          }
        >
          <button
            type="button"
            class="rp-btn"
            aria-label={replay.playing() ? "Pause" : "Play"}
            title={`${replay.playing() ? "Pause" : "Play"} (Shift+↓)`}
            disabled={replay.atEnd()}
            onClick={() => replay.toggle()}
          >
            <Icon name={replay.playing() ? "pause" : "play"} />
          </button>
          <button
            type="button"
            class="rp-btn"
            aria-label="Next bar"
            title="Next bar (Shift+→)"
            disabled={replay.atEnd()}
            onClick={() => replay.step()}
          >
            <Icon name="step" />
          </button>
          <select
            class="rp-speed"
            aria-label="Speed"
            title="Speed"
            value={replay.speed()}
            onChange={(e) => replay.setSpeed(Number(e.currentTarget.value))}
          >
            <For each={REPLAY_SPEEDS}>
              {(s) => <option value={s.ms}>{s.label}</option>}
            </For>
          </select>
          <button
            type="button"
            class="rp-btn"
            aria-label="Pick another bar"
            title="Pick another bar on the chart"
            onClick={() => replay.pick(true)}
          >
            <Icon name="pick-bar" />
          </button>
        </Show>
        <button
          type="button"
          class="rp-btn"
          aria-label="Pick a date"
          title="Pick a date"
          onClick={() => setDateDialog(true)}
        >
          <Icon name="cal-search" />
        </button>
        <Show when={!replay.picking() && replay.time()}>
          {(time) => (
            <span class="rp-text" role="status">
              {screenshotTime(time())}
              <Show when={replay.atEnd()}>
                <span class="muted"> · latest closed bar</span>
              </Show>
            </span>
          )}
        </Show>
        <Show when={!replay.picking() && practice.account()}>
          {(a) => (
            <span
              class="rp-account"
              title="The practice account of this replay. Your paper accounts are not touched."
            >
              <Show when={!props.touch && chartList.shown().length > 1}>
                {splitSymbol(replayChart().symbol()).ticker}{" "}
              </Show>
              {formatMoney(a().summary.equity)}
              <span class="rp-currency"> {a().config.currency}</span>
              <Show when={a().positions.length}>
                {" "}
                <span class={toneOf(a().summary.unrealized_pnl)}>
                  {formatMoney(a().summary.unrealized_pnl, true)}
                </span>
              </Show>
            </span>
          )}
        </Show>
        <span class="rp-note muted">
          Orders go to a practice account, alerts stay on the live market
        </span>
        <button
          type="button"
          class="rp-btn rp-exit"
          onClick={() =>
            replay.picking() && running() ? replay.pick(false) : exitReplay()
          }
        >
          {replay.picking() ? "Cancel" : "Exit"}
        </button>
      </div>
      <Show when={dateDialog()}>
        <GoToDate replay sheet={props.touch} onClose={() => setDateDialog(false)} />
      </Show>
    </Show>
  );
}

function exitReplay() {
  replay.pick(false);
  replay.leave();
}

/** In place of what trades, until the start of the replay is picked. */
export function ReplayGuard(props: { text: string }) {
  return (
    <div class="rp-guard" role="note">
      <p>
        <b>Bar replay is on.</b> {props.text}
      </p>
      <div>
        <button type="button" class="pd-btn primary" onClick={exitReplay}>
          Exit replay
        </button>
      </div>
    </div>
  );
}

/** In the ticket of a chart whose symbol the replay account does not trade. */
export function ReplayElsewhere() {
  const ticker = () => splitSymbol(replayChart().symbol()).ticker;
  return (
    <div class="rp-guard" role="note">
      <p>
        <b>The replay account trades {ticker()}.</b> A replay follows one symbol: that of
        the chart it was started on.
      </p>
      <div>
        <button
          type="button"
          class="pd-btn primary"
          onClick={() => chartList.activate(replayChart())}
        >
          Go to {ticker()}
        </button>
      </div>
    </div>
  );
}
