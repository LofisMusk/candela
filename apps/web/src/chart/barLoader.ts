// GET /bars for the charts. Charts that show the same series ask for the same bars at the
// same moment (a shared symbol or interval, a replay that jumps): they share the answer.
import type { BarsResponse } from "../api/types";
import { getBars, type BarsQuery } from "../market/api";

/**
 * How long another chart may join a request that ends at the present. Later its live feed
 * could miss a bar that closed between the server's answer and its own subscription.
 */
const JOIN_MS = 100;

interface Flight {
  answer: Promise<BarsResponse>;
  abort: AbortController;
  started: number;
  waiting: number;
}

/** Shares running requests of `fetch`. A request is cancelled when nobody waits for it. */
export function sharedLoader(
  fetch: (q: BarsQuery) => Promise<BarsResponse>,
  now: () => number = Date.now,
): (q: BarsQuery) => Promise<BarsResponse> {
  const flights = new Map<string, Flight>();

  return ({ signal, ...q }) => {
    if (signal?.aborted) return Promise.reject(signal.reason as Error);
    // "Up to now" is a few milliseconds later for each chart that asks.
    const live = q.to === undefined || q.to > now() - JOIN_MS;
    const key = JSON.stringify([q.symbol, q.timeframe, q.from, live || q.to, q.limit]);
    let flight = flights.get(key);
    if (!flight || (live && now() - flight.started > JOIN_MS)) {
      const abort = new AbortController();
      const answer = fetch({ ...q, signal: abort.signal });
      const made: Flight = { answer, abort, started: now(), waiting: 0 };
      const done = () => {
        if (flights.get(key) === made) flights.delete(key);
      };
      answer.then(done, done);
      flights.set(key, made);
      flight = made;
    }
    const f = flight;
    f.waiting++;
    return new Promise((resolve, reject) => {
      const leave = () => {
        reject(signal!.reason as Error);
        if (--f.waiting > 0) return;
        if (flights.get(key) === f) flights.delete(key);
        f.abort.abort();
      };
      signal?.addEventListener("abort", leave, { once: true });
      f.answer
        .then(resolve, reject)
        .finally(() => signal?.removeEventListener("abort", leave));
    });
  };
}

export const loadBars = sharedLoader(getBars);
