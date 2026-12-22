// "Go to date" (Alt+G): a date and a time, typed the way people write them.
import { Show, createSignal } from "solid-js";
import { goToDate } from "../state/workspace";
import Modal from "../ui/Modal";
import { formatDateTime, parseDate, parseDateTime } from "./dateInput";
import "./chart.css";

/** The last date used in this tab: people often step around one event. */
let last: { date: string; time: string } | undefined;

export default function GoToDate(props: { sheet?: boolean; onClose: () => void }) {
  const start = last ?? { ...formatDateTime(Date.now()), time: "00:00" };
  const [date, setDate] = createSignal(start.date);
  const [time, setTime] = createSignal(start.time);
  const [error, setError] = createSignal<string>();

  const submit = (e: Event) => {
    e.preventDefault();
    const t = parseDateTime(date(), time());
    if (t === undefined)
      return setError(
        parseDate(date())
          ? "Enter a time such as 14:30."
          : "Enter a date such as 5.09.2020 or 2020-09-05.",
      );
    if (t > Date.now()) return setError("That date is in the future.");
    last = { date: date(), time: time() };
    goToDate(t);
    props.onClose();
  };

  return (
    <Modal
      title="Go to date"
      mode={props.sheet ? "sheet" : "dialog"}
      width={340}
      onClose={props.onClose}
      footer={
        <button type="submit" form="go-to-date" class="pd-btn primary">
          Go
        </button>
      }
    >
      <form id="go-to-date" class="fm" onSubmit={submit}>
        <div class="gd-fields">
          <label>
            Date
            <input
              type="text"
              inputmode={props.sheet ? "decimal" : undefined}
              autocomplete="off"
              value={date()}
              onFocus={(e) => e.currentTarget.select()}
              onInput={(e) => {
                setDate(e.currentTarget.value);
                setError(undefined);
              }}
            />
          </label>
          <label>
            Time (UTC)
            <input
              type="text"
              autocomplete="off"
              placeholder="00:00"
              value={time()}
              onFocus={(e) => e.currentTarget.select()}
              onInput={(e) => {
                setTime(e.currentTarget.value);
                setError(undefined);
              }}
            />
          </label>
        </div>
        <Show when={error()}>
          <p class="md-error" role="alert">
            {error()}
          </p>
        </Show>
      </form>
    </Modal>
  );
}
