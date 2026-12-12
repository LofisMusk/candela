// Create or edit a paper account: name, currency, starting balance, commission
// and leverage (plus maintenance margin, shorting and slippage under "More").
// PATCH replaces the whole config, so fields not shown here are carried over.
import { Show, createSignal } from "solid-js";
import { errorText, isApiError } from "../api";
import type { PaperAccount, PaperAccountConfig } from "../api/types";
import Modal from "../ui/Modal";
import { parseNonNegative, parsePositive } from "./decimal";
import { createAccount, updateAccount } from "./store";
import "./paper.css";

export interface AccountDialogProps {
  /** Edit this account; create a new one without it. */
  account?: PaperAccount;
  sheet?: boolean;
  onClose: () => void;
  onSaved?: (acc: PaperAccount) => void;
}

type SlippageKind = "none" | "ticks" | "percent";

export default function AccountDialog(props: AccountDialogProps) {
  const cfg = props.account?.config;
  const c = cfg?.commission;
  const [name, setName] = createSignal(props.account?.name ?? "");
  const [currency, setCurrency] = createSignal(cfg?.currency ?? "USD");
  const [balance, setBalance] = createSignal(cfg?.starting_balance ?? "10000");
  const [leverage, setLeverage] = createSignal(cfg?.leverage ?? "1");
  const [perOrder, setPerOrder] = createSignal(c?.per_order ?? "0");
  const [percent, setPercent] = createSignal(c?.percent ?? "0");
  const [perUnit, setPerUnit] = createSignal(c?.per_unit ?? "0");
  const [minimum, setMinimum] = createSignal(c?.minimum ?? "0");
  const [maximum, setMaximum] = createSignal(c?.maximum ?? "");
  const [maintenance, setMaintenance] = createSignal(cfg?.maintenance_margin ?? "0.5");
  const [allowShort, setAllowShort] = createSignal(cfg?.allow_short ?? true);
  const slip = cfg?.slippage;
  const [slipKind, setSlipKind] = createSignal<SlippageKind>(slip?.type ?? "none");
  const [slipValue, setSlipValue] = createSignal(
    slip?.type === "ticks"
      ? String(slip.ticks)
      : slip?.type === "percent"
        ? slip.percent
        : "",
  );
  const [more, setMore] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [fieldErrors, setFieldErrors] = createSignal<Record<string, string>>({});

  const validate = (): PaperAccountConfig | undefined => {
    const errs: Record<string, string> = {};
    if (!name().trim() || name().trim().length > 64) errs.name = "1–64 characters";
    const cur = currency().trim().toUpperCase();
    if (!/^[A-Z0-9]{1,10}$/.test(cur)) errs.currency = "1–10 letters or digits";
    const bal = parsePositive(balance());
    if (!bal) errs.balance = "A positive amount";
    const lev = parsePositive(leverage());
    if (!lev) errs.leverage = "1 or more";
    else if (Number(lev) < 1) errs.leverage = "1 or more";
    const nn = (v: string, key: string) => {
      const x = parseNonNegative(v === "" ? "0" : v);
      if (x === undefined) errs[key] = "0 or more";
      return x;
    };
    const commission = {
      per_order: nn(perOrder(), "per_order"),
      percent: nn(percent(), "percent"),
      per_unit: nn(perUnit(), "per_unit"),
      minimum: nn(minimum(), "minimum"),
      maximum: maximum().trim() ? nn(maximum(), "maximum") : null,
    };
    const mm = parsePositive(maintenance());
    if (!mm || Number(mm) > 1) errs.maintenance = "Between 0 and 1";
    let slippage: PaperAccountConfig["slippage"] = { type: "none" };
    if (slipKind() === "ticks") {
      const n = Number(slipValue());
      if (!Number.isInteger(n) || n < 0) errs.slippage = "Whole ticks, 0 or more";
      else slippage = { type: "ticks", ticks: n };
    } else if (slipKind() === "percent") {
      const p = parseNonNegative(slipValue());
      if (!p) errs.slippage = "0 or more";
      else slippage = { type: "percent", percent: p };
    }
    setFieldErrors(errs);
    if (Object.keys(errs).length) return undefined;
    return {
      ...(cfg ?? {}),
      currency: cur,
      starting_balance: bal!,
      leverage: lev!,
      commission: commission as PaperAccountConfig["commission"],
      maintenance_margin: mm!,
      allow_short: allowShort(),
      slippage,
    };
  };

  const save = async (e?: Event) => {
    e?.preventDefault();
    setError(undefined);
    const config = validate();
    if (!config) return;
    setBusy(true);
    try {
      const acc = props.account
        ? await updateAccount(props.account.id, { name: name().trim(), config })
        : await createAccount({ name: name().trim(), config });
      props.onSaved?.(acc);
      props.onClose();
    } catch (err) {
      if (isApiError(err) && err.code === "name_taken")
        setFieldErrors({
          ...fieldErrors(),
          name: "You already have an account with this name",
        });
      else setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const field = (
    id: string,
    label: string,
    value: () => string,
    set: (v: string) => void,
    opts: { hint?: string; mode?: "decimal" | "text" } = {},
  ) => (
    <div class="fm-row">
      <label for={`pa-${id}`}>{label}</label>
      <div>
        <input
          id={`pa-${id}`}
          type="text"
          inputmode={opts.mode === "text" ? "text" : "decimal"}
          autocomplete="off"
          value={value()}
          aria-invalid={!!fieldErrors()[id]}
          onInput={(e) => set(e.currentTarget.value)}
        />
        <Show when={fieldErrors()[id] ?? opts.hint}>
          <div class="fm-hint" classList={{ "pa-err": !!fieldErrors()[id] }}>
            {fieldErrors()[id] ?? opts.hint}
          </div>
        </Show>
      </div>
    </div>
  );

  return (
    <Modal
      title={props.account ? "Edit account" : "New paper account"}
      mode={props.sheet ? "full" : "dialog"}
      width={460}
      onClose={props.onClose}
      actions={
        <Show when={props.sheet}>
          <button
            type="button"
            class="pd-text-btn strong"
            disabled={busy()}
            onClick={() => void save()}
          >
            Save
          </button>
        </Show>
      }
      footer={
        <Show when={!props.sheet}>
          <button type="button" class="pd-btn" onClick={() => props.onClose()}>
            Cancel
          </button>
          <button
            type="button"
            class="pd-btn primary"
            disabled={busy()}
            onClick={() => void save()}
          >
            {props.account ? "Save" : "Create"}
          </button>
        </Show>
      }
    >
      <form class="fm" onSubmit={(e) => void save(e)}>
        {field("name", "Name", name, setName, { mode: "text" })}
        {field("currency", "Currency", currency, setCurrency, {
          mode: "text",
          hint: "Every symbol is treated as quoted in it (no FX conversion).",
        })}
        {field("balance", "Starting balance", balance, setBalance, {
          hint: props.account
            ? "Used by the next reset; the balance itself changes only with a reset."
            : undefined,
        })}
        {field("leverage", "Leverage", leverage, setLeverage, {
          hint: "1 = no leverage",
        })}
        <h3 class="fm-section">Commission per order</h3>
        <div class="fm-pair">
          {field("per_order", "Fixed", perOrder, setPerOrder)}
          {field("percent", "% of notional", percent, setPercent)}
        </div>
        <button type="button" class="pa-more" onClick={() => setMore(!more())}>
          {more() ? "Fewer settings" : "More settings"}
        </button>
        <Show when={more()}>
          <div class="fm-pair">
            {field("per_unit", "Per unit", perUnit, setPerUnit)}
            {field("minimum", "Minimum", minimum, setMinimum)}
          </div>
          {field("maximum", "Maximum", maximum, setMaximum, { hint: "Empty = no cap" })}
          <h3 class="fm-section">Risk</h3>
          {field("maintenance", "Maintenance margin", maintenance, setMaintenance, {
            hint: "Liquidation when equity ≤ margin used × this (0.5 = 50 % stop-out)",
          })}
          <label class="fm-check">
            <input
              type="checkbox"
              checked={allowShort()}
              onChange={(e) => setAllowShort(e.currentTarget.checked)}
            />
            Allow short selling
          </label>
          <div class="fm-row">
            <span class="fm-label">Slippage</span>
            <div class="pa-slip">
              <select
                aria-label="Slippage"
                value={slipKind()}
                onChange={(e) => setSlipKind(e.currentTarget.value as SlippageKind)}
              >
                <option value="none">None</option>
                <option value="ticks">Ticks</option>
                <option value="percent">% of price</option>
              </select>
              <Show when={slipKind() !== "none"}>
                <input
                  type="text"
                  inputmode="decimal"
                  aria-label="Slippage amount"
                  value={slipValue()}
                  aria-invalid={!!fieldErrors().slippage}
                  onInput={(e) => setSlipValue(e.currentTarget.value)}
                />
              </Show>
            </div>
          </div>
          <Show when={fieldErrors().slippage}>
            <div class="fm-hint pa-err">{fieldErrors().slippage}</div>
          </Show>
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
