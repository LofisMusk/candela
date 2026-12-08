import { createSignal, onCleanup } from "solid-js";

/** `HH:MM:SS` in UTC, ticking every second. */
export function useClock() {
  const fmt = () => new Date().toISOString().slice(11, 19);
  const [now, setNow] = createSignal(fmt());
  const id = setInterval(() => setNow(fmt()), 1000);
  onCleanup(() => clearInterval(id));
  return now;
}
