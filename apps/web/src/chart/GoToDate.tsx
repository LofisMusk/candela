// "Go to date" (Alt+G): a date and a time, typed the way people write them.
import { Show, createSignal } from "solid-js";
import { goToDate } from "../state/workspace";
import Modal from "../ui/Modal";
import { formatDateTime, parseDate, parseDateTime } from "./dateInput";
import { replay } from "./replay";
import "./chart.css";

/** The last date used in this tab: people often step around one event. */
let last: { date: string; time: string } | undefined;

/** Also asks where to start a bar replay (`replay`). */
export default function GoToDate(props: {
  sheet?: boolean;
  replay?: boolean;
  onClose: () => void;
}) {
  const start = last ?? {
    ...formatDateTime(replay.time() ?? Date.now()),
    time: "00:00",
  };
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
    if (!props.replay && t > (replay.time() ?? Infinity))
      return setError("That is after the replay time. Move the replay there instead.");
    last = { date: date(), time: time() };
    if (props.replay) replay.jump(t);
    else goToDate(t);
    props.onClose();
  };

  return (
    <Modal
      title={props.replay ? "Replay from a date" : "Go to date"}
      mode={props.sheet ? "sheet" : "dialog"}
      width={340}
      onClose={props.onClose}
      footer={
        <button type="submit" form="go-to-date" class="pd-btn primary">
          {props.replay ? "Start here" : "Go"}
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
