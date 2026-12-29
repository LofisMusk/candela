// The order ticket: side, type, quantity, prices, TP/SL bracket, time in force,
// reduce-only, a journal note and an estimate of notional, margin and commission.
// Desktop shows it in the right panel; phones in a bottom sheet.
import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
} from "solid-js";
import { errorText } from "../api";
import type {
  PaperOrderKind,
  PaperPlaceOrder,
  PaperSide,
  PaperTimeInForce,
} from "../api/types";
import { ReplayElsewhere } from "../chart/ReplayBar";
import { replayChart } from "../chart/replay";
import { formatPrice, splitSymbol } from "../market/format";
import { quotes, watchQuote } from "../market/quotes";
import { formatDecimal, formatMoney, fromNumber, parsePositive } from "./decimal";
import DeskView from "./DeskView";
import PracticeControls from "./PracticeControls";
import type { TradingDesk } from "./desk";
import { estimateOrder, marginShortfall } from "./reducer";
import { journalChanged } from "../journal/actions";
import { publishTicketDraft, type DraftEdit } from "./draft";
import "./paper.css";

type Kind = PaperOrderKind["type"];

const KINDS: { id: Kind; label: string }[] = [
  { id: "market", label: "Market" },
  { id: "limit", label: "Limit" },
  { id: "stop", label: "Stop" },
  { id: "stop_limit", label: "Stop limit" },
];

export interface OrderTicketProps {
  symbol: string;
  side?: PaperSide;
  /** Bumped by the parent to switch the side from outside (Shift+B / Shift+S). */
  sideRequest?: { side: PaperSide; n: number };
  /** Phone sheet: 44 px targets. */
  touch?: boolean;
  onPlaced?: () => void;
  onNoAccount?: () => void;
}

export default function OrderTicket(props: OrderTicketProps) {
  return (
    <DeskView>
      {(desk) => (
        <Show
          when={!desk.replay || props.symbol === replayChart().symbol()}
          fallback={<ReplayElsewhere />}
        >
          <OrderForm {...props} desk={desk} />
        </Show>
      )}
    </DeskView>
  );
}

function OrderForm(props: OrderTicketProps & { desk: TradingDesk }) {
  const { desk } = props;
  const selectedAccount = desk.account;
  const [side, setSide] = createSignal<PaperSide>(props.side ?? "buy");
  const [kind, setKind] = createSignal<Kind>("market");
  const [qty, setQty] = createSignal("1");
  const [limit, setLimit] = createSignal("");
  const [stop, setStop] = createSignal("");
  // TP and SL are on from the start, so their lines show on the chart at once. Until
  // the user sets one (typing or dragging its line) it follows the entry price.
  const [tpOn, setTpOn] = createSignal(true);
  const [slOn, setSlOn] = createSignal(true);
  const [tp, setTp] = createSignal("");
  const [sl, setSl] = createSignal("");
  const [tpAuto, setTpAuto] = createSignal(true);
  const [slAuto, setSlAuto] = createSignal(true);
  const [note, setNote] = createSignal("");
  const [tif, setTif] = createSignal<PaperTimeInForce>("gtc");
  const [reduceOnly, setReduceOnly] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [done, setDone] = createSignal<string>();

  createEffect(
    on(
      () => props.sideRequest,
      (r) => r && setSide(r.side),
      { defer: true },
    ),
  );

  createEffect(() => {
    const stopWatch = watchQuote(props.symbol);
    onCleanup(stopWatch);
  });
  const quote = () => quotes[props.symbol];
  const decimals = () => quote()?.decimals ?? 2;
  const last = () => desk.last(props.symbol);
  const fmt = (n: number) => formatPrice(n, decimals()).replaceAll(" ", "");

  // Fill empty price fields from the last price when they appear.
  const prefill = (get: () => string, set: (v: string) => void, offset = 0) => {
    const l = last();
    if (!get() && l !== undefined) set(fmt(l * (1 + offset)));
  };
  createEffect(
    on([kind, () => props.symbol, () => last() !== undefined], () => {
      if (kind() === "limit" || kind() === "stop_limit") prefill(limit, setLimit);
      if (kind() === "stop" || kind() === "stop_limit") prefill(stop, setStop);
    }),
  );
  createEffect(
    on(
      () => props.symbol,
      () => {
        setLimit("");
        setStop("");
        setTp("");
        setSl("");
        setTpAuto(true);
        setSlAuto(true);
        setError(undefined);
      },
      { defer: true },
    ),
  );
  const needsLimit = () => kind() === "limit" || kind() === "stop_limit";
  const needsStop = () => kind() === "stop" || kind() === "stop_limit";

  /** Where the order enters, for the estimate and TP/SL: limit, stop or the last trade. */
  const refPrice = () => {
    const p = needsLimit()
      ? parsePositive(limit())
      : needsStop()
        ? parsePositive(stop())
        : undefined;
    return p !== undefined ? Number(p) : last();
  };
  // TP 2 % and SL 1 % from the entry, on the side's profit and loss sides.
  createEffect(() => {
    const entry = refPrice();
    if (entry === undefined) return;
    const buy = side() === "buy";
    if (tpOn() && tpAuto()) setTp(fmt(entry * (buy ? 1.02 : 0.98)));
    if (slOn() && slAuto()) setSl(fmt(entry * (buy ? 0.99 : 1.01)));
  });

  // The draft on the chart (draft.ts): faint entry, TP and SL lines; dragging them
  // sets the fields here.
  const num = (s: string) => {
    const v = parsePositive(s);
    return v === undefined ? undefined : Number(v);
  };
  const applyDraft = (e: DraftEdit) => {
    const v = e.price === undefined ? undefined : fmt(e.price);
    switch (e.field) {
      case "limit":
        if (v) setLimit(v);
        break;
      case "stop":
        if (v) setStop(v);
        break;
      case "tp":
        if (v) setTp(v);
        setTpAuto(v === undefined);
        setTpOn(v !== undefined);
        break;
      case "sl":
        if (v) setSl(v);
        setSlAuto(v === undefined);
        setSlOn(v !== undefined);
        break;
    }
  };
  createEffect(() => {
    const withdraw = publishTicketDraft(
      {
        symbol: props.symbol,
        side: side(),
        kind: kind(),
        qty: num(qty()) ?? 0,
        limit: needsLimit() ? num(limit()) : undefined,
        stop: needsStop() ? num(stop()) : undefined,
        tp: tpOn() ? num(tp()) : undefined,
        sl: slOn() ? num(sl()) : undefined,
        last: last(),
      },
      applyDraft,
    );
    onCleanup(withdraw);
  });

  const estimate = createMemo(() =>
    estimateOrder(selectedAccount(), Number(parsePositive(qty()) ?? 0), refPrice()),
  );
  const currency = () => selectedAccount()?.config.currency ?? "";
  // What the server would refuse for lack of margin (the engine's own check).
  const shortfall = createMemo(() =>
    marginShortfall(
      selectedAccount(),
      props.symbol,
      side(),
      Number(parsePositive(qty()) ?? 0),
      refPrice(),
      reduceOnly(),
    ),
  );

  const request = (): PaperPlaceOrder | string => {
    const q = parsePositive(qty());
    if (!q) return "Enter a quantity above 0.";
    const lp = parsePositive(limit());
    const sp = parsePositive(stop());
    let k: PaperOrderKind;
    switch (kind()) {
      case "market":
        k = { type: "market" };
        break;
      case "limit":
        if (!lp) return "Enter a limit price.";
        k = { type: "limit", limit_price: lp };
        break;
      case "stop":
        if (!sp) return "Enter a stop price.";
        k = { type: "stop", stop_price: sp };
        break;
      case "stop_limit":
        if (!lp || !sp) return "Enter a stop and a limit price.";
        k = { type: "stop_limit", stop_price: sp, limit_price: lp };
        break;
    }
    const tpv = tpOn() ? parsePositive(tp()) : undefined;
    const slv = slOn() ? parsePositive(sl()) : undefined;
    if (tpOn() && !tpv) return "Enter a take-profit price.";
    if (slOn() && !slv) return "Enter a stop-loss price.";
    return {
      symbol: props.symbol,
      side: side(),
      quantity: q,
      kind: k,
      time_in_force: tif(),
      reduce_only: reduceOnly(),
      bracket: tpv || slv ? { take_profit: tpv ?? null, stop_loss: slv ?? null } : null,
      journal: !desk.replay && note().trim() ? { notes: note().trim() } : undefined,
    };
  };

  let doneTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(doneTimer));

  const submit = async (e?: Event) => {
    e?.preventDefault();
    setError(undefined);
    const acc = selectedAccount();
    if (!acc) {
      if (desk.replay) setError("The chart is still loading bars.");
      else props.onNoAccount?.();
      return;
    }
    const r = request();
    if (typeof r === "string") {
      setError(r);
      return;
    }
    setBusy(true);
    try {
      const o = await desk.placeOrder(acc.id, r);
      const next = desk.replay ? "bar" : "trade";
      const fills = o.kind.type === "market" ? `, fills at the next ${next}` : "";
      const journal = r.journal ? " Added to the journal." : "";
      setDone(`Order #${o.id} accepted${fills}.${journal}`);
      if (r.journal) {
        setNote("");
        journalChanged();
      }
      clearTimeout(doneTimer);
      doneTimer = setTimeout(() => setDone(undefined), 4000);
      props.onPlaced?.();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const priceField = (
    id: string,
    label: string,
    value: () => string,
    set: (v: string) => void,
  ) => (
    <div class="fm-row">
      <label for={`ot-${id}`}>{label}</label>
      <input
        id={`ot-${id}`}
        type="text"
        inputmode="decimal"
        autocomplete="off"
        value={value()}
        onInput={(e) => set(e.currentTarget.value)}
      />
    </div>
  );

  const kindShort = () =>
    ({ market: "MKT", limit: "LMT", stop: "STP", stop_limit: "STP LMT" })[kind()];

  return (
    <form
      class="fm ot"
      classList={{ touch: props.touch }}
      onSubmit={(e) => void submit(e)}
      aria-label="Order ticket"
    >
      <Show when={desk.replay}>
        <PracticeControls touch={props.touch} />
      </Show>
      <div class="ot-sides" role="radiogroup" aria-label="Side">
        <button
          type="button"
          role="radio"
          aria-checked={side() === "buy"}
          class="ot-side buy"
          classList={{ on: side() === "buy" }}
          onClick={() => setSide("buy")}
        >
          <span>Buy</span>
          <small>{last() !== undefined ? fmt(last()!) : "—"}</small>
        </button>
        <button
          type="button"
          role="radio"
          aria-checked={side() === "sell"}
          class="ot-side sell"
          classList={{ on: side() === "sell" }}
          onClick={() => setSide("sell")}
        >
          <span>Sell</span>
          <small>{last() !== undefined ? fmt(last()!) : "—"}</small>
        </button>
      </div>
      <div class="seg" role="radiogroup" aria-label="Order type">
        <For each={KINDS}>
          {(k) => (
            <button
              type="button"
              role="radio"
              aria-checked={kind() === k.id}
              classList={{ on: kind() === k.id }}
              onClick={() => setKind(k.id)}
            >
              {k.label}
            </button>
          )}
        </For>
      </div>
      <div class="fm-row">
        <label for="ot-qty">Quantity</label>
        <input
          id="ot-qty"
          type="text"
          inputmode="decimal"
          autocomplete="off"
          value={qty()}
          onInput={(e) => setQty(e.currentTarget.value)}
        />
      </div>
      <Show when={needsStop()}>{priceField("stop", "Stop price", stop, setStop)}</Show>
      <Show when={needsLimit()}>
        {priceField("limit", "Limit price", limit, setLimit)}
      </Show>
      <div class="ot-bracket">
        <label class="fm-check">
          <input
            type="checkbox"
            checked={tpOn()}
            onChange={(e) => {
              setTpAuto(true);
              setTpOn(e.currentTarget.checked);
            }}
          />
          Take profit
        </label>
        <input
          type="text"
          inputmode="decimal"
          aria-label="Take-profit price"
          disabled={!tpOn()}
          value={tp()}
          onInput={(e) => {
            setTpAuto(false);
            setTp(e.currentTarget.value);
          }}
        />
        <label class="fm-check">
          <input
            type="checkbox"
            checked={slOn()}
            onChange={(e) => {
              setSlAuto(true);
              setSlOn(e.currentTarget.checked);
            }}
          />
          Stop loss
        </label>
        <input
          type="text"
          inputmode="decimal"
          aria-label="Stop-loss price"
          disabled={!slOn()}
          value={sl()}
          onInput={(e) => {
            setSlAuto(false);
            setSl(e.currentTarget.value);
          }}
        />
      </div>
      <div class="fm-row">
        <label for="ot-tif">Time in force</label>
        <select
          id="ot-tif"
          value={tif()}
          onChange={(e) => setTif(e.currentTarget.value as PaperTimeInForce)}
        >
          <option value="gtc">Good till cancelled</option>
          <option value="day">Day</option>
        </select>
      </div>
      <label class="fm-check">
        <input
          type="checkbox"
          checked={reduceOnly()}
          onChange={(e) => setReduceOnly(e.currentTarget.checked)}
        />
        Reduce only
      </label>
      <Show when={!desk.replay}>
        <div class="fm-row ot-journal">
          <label for="ot-journal">Journal</label>
          <textarea
            id="ot-journal"
            rows={2}
            placeholder="Why this trade (optional)"
            value={note()}
            onInput={(e) => setNote(e.currentTarget.value)}
          />
        </div>
      </Show>
      <dl class="ot-est" aria-label="Estimate">
        <dt>Notional</dt>
        <dd>
          {estimate()
            ? `≈ ${formatMoney(fromNumber(estimate()!.notional))} ${currency()}`
            : "—"}
        </dd>
        <dt>Margin</dt>
        <dd>
          {estimate()
            ? `≈ ${formatMoney(fromNumber(estimate()!.margin))} ${currency()}`
            : "—"}
        </dd>
        <dt>Commission</dt>
        <dd>
          {estimate()
            ? `≈ ${formatMoney(fromNumber(estimate()!.commission))} ${currency()}`
            : "—"}
        </dd>
        <dt>Free margin</dt>
        <dd>
          {selectedAccount()
            ? `${formatMoney(selectedAccount()!.summary.free_margin)} ${currency()}`
            : "—"}
        </dd>
      </dl>
      <Show when={shortfall()}>
        {(s) => (
          <p class="ot-warn">
            Not enough margin: this order needs ≈ {formatMoney(fromNumber(s().needed))}{" "}
            {currency()} of margin, the account has {formatMoney(fromNumber(s().equity))}{" "}
            {currency()} of equity.
          </p>
        )}
      </Show>
      <Show when={error()}>
        <p class="md-error" role="alert">
          {error()}
        </p>
      </Show>
      <Show when={done()}>
        <p class="ot-done" role="status">
          {done()}
        </p>
      </Show>
      <button
        type="submit"
        class="ot-submit"
        classList={{ buy: side() === "buy", sell: side() === "sell" }}
        disabled={busy()}
      >
        {side() === "buy" ? "Buy" : "Sell"} {formatDecimal(parsePositive(qty()) ?? "0")}{" "}
        {splitSymbol(props.symbol).ticker} {kindShort()}
      </button>
      <Show when={!desk.replay && !selectedAccount()}>
        <p class="fm-hint">Create a paper account to place orders.</p>
      </Show>
    </form>
  );
}
