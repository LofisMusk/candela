// Asking again when a request failed for a reason that can pass.
import { isApiError } from "./errors";

/** Pause before the first retry; doubles up to `MAX_RETRY_MS`. */
const FIRST_RETRY_MS = 2000;
const MAX_RETRY_MS = 60_000;

/** Whether the same request may work later: the network, a slow or busy provider. */
export function isTemporary(err: unknown): boolean {
  return (
    isApiError(err) &&
    (err.status >= 500 || err.code === "network" || err.code === "rate_limited")
  );
}

/** Pause after `failures` failed tries before this one; at least the `Retry-After`. */
export function retryDelay(failures: number, err: unknown): number {
  const wanted = isApiError(err) ? (err.retryAfter ?? 0) * 1000 : 0;
  return Math.max(Math.min(FIRST_RETRY_MS * 2 ** failures, MAX_RETRY_MS), wanted);
}

/**
 * Repeats `request` until it works or fails for good (then it rejects). `failed` hears
 * about every try that is repeated. After an abort nothing is repeated.
 */
export async function keepTrying<T>(
  request: () => Promise<T>,
  signal: AbortSignal,
  failed?: (err: unknown) => void,
): Promise<T> {
  for (let failures = 0; ; failures++) {
    try {
      return await request();
    } catch (err) {
      if (signal.aborted || !isTemporary(err)) throw err;
      failed?.(err);
      await pause(retryDelay(failures, err), signal);
      if (signal.aborted) throw err;
    }
  }
}

function pause(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const end = () => {
      clearTimeout(timer);
      signal.removeEventListener("abort", end);
      resolve();
    };
    const timer = setTimeout(end, ms);
    signal.addEventListener("abort", end);
  });
}
