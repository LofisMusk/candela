// Smaller paper dialogs: modify an order, reset an account, deposit/withdraw,
// delete an account.
import { Show, createSignal } from "solid-js";
import { errorText } from "../api";
import type { PaperAccount, PaperOrder } from "../api/types";
import { splitSymbol } from "../market/format";
import Modal, { Confirm } from "../ui/Modal";
import { formatMoney, formatQty, parsePositive } from "./decimal";
import type { TradingDesk } from "./desk";
import { limitPrice, modifiable, orderLabel, stopPrice } from "./reducer";
import { adjustBalance, deleteAccount, resetAccount } from "./store";
import "./paper.css";

function Footer(props: {
  busy: boolean;
  label: string;
  onCancel: () => void;
  onOk: () => void;
}) {
  return (
    <>
      <button type="button" class="pd-btn" onClick={() => props.onCancel()}>
        Cancel
      </button>
      <button
        type="button"
        class="pd-btn primary"
        disabled={props.busy}
        onClick={() => props.onOk()}
      >
        {props.label}
      </button>
    </>
  );
}

export function ModifyOrderDialog(props: {
  desk: TradingDesk;
  accountId: string;
  order: PaperOrder;
  sheet?: boolean;
  onClose: () => void;
}) {
  const o = props.order;
  const can = modifiable(o);
  const [qty, setQty] = createSignal(o.quantity);
  const [limit, setLimit] = createSignal(limitPrice(o.kind) ?? "");
  const [stop, setStop] = createSignal(stopPrice(o.kind) ?? "");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const ok = async () => {
    const q = parsePositive(qty());
    if (!q) return setError("Enter a quantity above 0.");
    const body: Record<string, string> = {};
    if (q !== o.quantity) body.quantity = q;
    if (can.limit) {
      const l = parsePositive(limit());
      if (!l) return setError("Enter a limit price.");
      if (l !== limitPrice(o.kind)) body.limit_price = l;
    }
    if (can.stop) {
      const s = parsePositive(stop());
      if (!s) return setError("Enter a stop price.");
      if (s !== stopPrice(o.kind)) body.stop_price = s;
    }
    if (!Object.keys(body).length) return props.onClose();
    setBusy(true);
    try {
      await props.desk.modifyOrder(props.accountId, o.id, body);
      props.onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      title={`Modify ${orderLabel(o).toLowerCase()} #${o.id}`}
      mode={props.sheet ? "sheet" : "dialog"}
      width={360}
      onClose={props.onClose}
      footer={
        <Footer
          busy={busy()}
          label="Modify"
          onCancel={props.onClose}
          onOk={() => void ok()}
        />
      }
    >
      <form
        class="fm"
        onSubmit={(e) => {
          e.preventDefault();
          void ok();
        }}
      >
        <p class="muted pa-sub">
          {o.side === "buy" ? "Buy" : "Sell"} {splitSymbol(o.symbol).ticker} · filled{" "}
          {formatQty(o.filled_quantity)} of {formatQty(o.quantity)}
        </p>
        <div class="fm-row">
          <label for="mo-qty">Quantity</label>
          <input
            id="mo-qty"
            type="text"
            inputmode="decimal"
            value={qty()}
            onInput={(e) => setQty(e.currentTarget.value)}
          />
        </div>
        <Show when={can.stop}>
          <div class="fm-row">
            <label for="mo-stop">Stop price</label>
            <input
              id="mo-stop"
              type="text"
              inputmode="decimal"
              value={stop()}
              onInput={(e) => setStop(e.currentTarget.value)}
            />
          </div>
        </Show>
        <Show when={can.limit}>
          <div class="fm-row">
            <label for="mo-limit">Limit price</label>
            <input
              id="mo-limit"
              type="text"
              inputmode="decimal"
              value={limit()}
              onInput={(e) => setLimit(e.currentTarget.value)}
            />
          </div>
        </Show>
        <Show when={error()}>
          <p class="md-error" role="alert">
            {error()}
          </p>
        </Show>
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

export function ResetDialog(props: {
  account: PaperAccount;
  sheet?: boolean;
  onClose: () => void;
}) {
  const [balance, setBalance] = createSignal(props.account.config.starting_balance);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const ok = async () => {
    const b = parsePositive(balance());
    if (!b) return setError("Enter a positive balance.");
    setBusy(true);
    try {
      await resetAccount(props.account.id, b);
      props.onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      title={`Reset ${props.account.name}`}
      mode={props.sheet ? "sheet" : "dialog"}
      width={380}
      onClose={props.onClose}
      footer={
        <Footer
          busy={busy()}
          label="Reset"
          onCancel={props.onClose}
          onOk={() => void ok()}
        />
      }
    >
      <div class="fm">
        <p class="pa-sub">
          Drops every position and open order without closing them (nothing is realised)
          and sets the balance. The fill history stays.
        </p>
        <div class="fm-row">
          <label for="rs-bal">Balance ({props.account.config.currency})</label>
          <input
            id="rs-bal"
            type="text"
            inputmode="decimal"
            value={balance()}
            onInput={(e) => setBalance(e.currentTarget.value)}
          />
        </div>
        <Show when={error()}>
          <p class="md-error" role="alert">
            {error()}
          </p>
        </Show>
      </div>
    </Modal>
  );
}

export function BalanceDialog(props: {
  account: PaperAccount;
  withdraw: boolean;
  sheet?: boolean;
  onClose: () => void;
}) {
  const [amount, setAmount] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const ok = async () => {
    const a = parsePositive(amount());
    if (!a) return setError("Enter a positive amount.");
    setBusy(true);
    try {
      await adjustBalance(props.account.id, a, props.withdraw);
      props.onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      title={props.withdraw ? "Withdraw" : "Deposit"}
      mode={props.sheet ? "sheet" : "dialog"}
      width={340}
      onClose={props.onClose}
      footer={
        <Footer
          busy={busy()}
          label={props.withdraw ? "Withdraw" : "Deposit"}
          onCancel={props.onClose}
          onOk={() => void ok()}
        />
      }
    >
      <form
        class="fm"
        onSubmit={(e) => {
          e.preventDefault();
          void ok();
        }}
      >
        <div class="fm-row">
          <label for="bd-amount">Amount ({props.account.config.currency})</label>
          <input
            id="bd-amount"
            type="text"
            inputmode="decimal"
            value={amount()}
            onInput={(e) => setAmount(e.currentTarget.value)}
          />
        </div>
        <Show when={props.withdraw}>
          <p class="fm-hint">
            Up to the balance and the free margin (
            {formatMoney(props.account.summary.free_margin)}).
          </p>
        </Show>
        <Show when={error()}>
          <p class="md-error" role="alert">
            {error()}
          </p>
        </Show>
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

export function DeleteAccountDialog(props: {
  account: PaperAccount;
  sheet?: boolean;
  onClose: () => void;
}) {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  return (
    <Confirm
      title="Delete account"
      mode={props.sheet ? "sheet" : "dialog"}
      message={
        <>
          <p>
            Delete <b>{props.account.name}</b> and its whole history? This cannot be
            undone.
          </p>
          <p class="muted">Journal entries stay, without the account and fill links.</p>
        </>
      }
      confirm="Delete"
      danger
      busy={busy()}
      error={error()}
      onConfirm={() => {
        setBusy(true);
        deleteAccount(props.account.id)
          .then(() => props.onClose())
          .catch((err: unknown) => setError(errorText(err)))
          .finally(() => setBusy(false));
      }}
      onClose={props.onClose}
    />
  );
}
