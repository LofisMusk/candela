// A replay cuts bars at their closing time, so it needs the symbol's trading hours first.
import { createEffect, createRoot } from "solid-js";
import { quotes } from "../market/quotes";
import { splitSymbol } from "../market/format";

const WAIT_MS = 10_000;

export class SessionUnknown extends Error {
  constructor(sym: string) {
    super(`The trading hours of ${splitSymbol(sym).ticker} are not known: no replay.`);
  }
}

/** Resolves once the time zone of `sym` is known (the chart watches its quote). */
export function sessionKnown(sym: string, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) =>
    createRoot((dispose) => {
      const end = (done: () => void) => {
        clearTimeout(timer);
        signal.removeEventListener("abort", onAbort);
        dispose();
        done();
      };
      const onAbort = () => end(() => reject(new DOMException("aborted", "AbortError")));
      const timer = setTimeout(() => end(() => reject(new SessionUnknown(sym))), WAIT_MS);
      signal.addEventListener("abort", onAbort);
      createEffect(() => {
        if (quotes[sym]?.timezone) end(resolve);
      });
    }),
  );
}
