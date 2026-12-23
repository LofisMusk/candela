// The head of the practice account: what it is, its starting balance until the first
// order, then a button to start over.
import { Show, createSignal } from "solid-js";
import { errorText } from "../api";
import { showNotice } from "../chart/notice";
import { Confirm } from "../ui/Modal";
import { formatMoney, parsePositive } from "./decimal";
import { practice } from "./practiceStore";
import "./paper.css";

export default function PracticeControls(props: { touch?: boolean }) {
  const [asking, setAsking] = createSignal(false);
  const config = () => practice.account()?.config;
  const setBalance = (input: HTMLInputElement) => {
    const value = parsePositive(input.value);
    try {
      if (value) practice.setBalance(value);
      else showNotice("Enter a positive starting balance.");
    } catch (err) {
      showNotice(errorText(err));
    }
    input.value = config()?.starting_balance ?? "";
  };
  return (
    <div class="pa-controls pa-replay" classList={{ touch: props.touch }}>
      <span
        class="rp-tag"
        title="A practice account for this replay only. Your paper accounts and journal are not touched."
      >
        Replay account
      </span>
      <Show when={config()}>
        {(c) => (
          <Show
            when={practice.used()}
            fallback={
              <label title="Starting balance, until the first order">
                <span class="pa-start">Start with</span>
                <input
                  type="text"
                  inputmode="decimal"
                  autocomplete="off"
                  aria-label="Starting balance"
                  value={c().starting_balance}
                  onChange={(e) => setBalance(e.currentTarget)}
                />
                <span class="muted">{c().currency}</span>
              </label>
            }
          >
            <button type="button" class="pt-act" onClick={() => setAsking(true)}>
              Reset…
            </button>
          </Show>
        )}
      </Show>
      <Show when={asking() && config()}>
        {(c) => (
          <Confirm
            title="Reset the replay account"
            mode={props.touch ? "sheet" : "dialog"}
            message={
              <p>
                Positions, orders and trades of this replay are dropped, and the balance
                is {formatMoney(c().starting_balance)} {c().currency} again. The chart
                stays where it is.
              </p>
            }
            confirm="Reset"
            danger
            onConfirm={() => {
              setAsking(false);
              practice.reset();
            }}
            onClose={() => setAsking(false)}
          />
        )}
      </Show>
    </div>
  );
}
