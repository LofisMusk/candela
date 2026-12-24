// Loading a chart's bars when the provider is slow or down: when to say that the chart
// waits, what went wrong, and when to try again. One `SeriesLoad` per chart; it knows
// nothing about the chart itself (see `ChartView`) and is tested without a DOM.
import { isApiError } from "../api/errors";
import { providerName } from "../market/format";

/** Loading this long without an answer is worth a line of text. */
export const SLOW_MS = 3000;
/**
 * No answer at all by then (a dead connection): give up and try again. Long, because
 * Databento history that is being bought for the first time takes its time.
 */
const NO_ANSWER_MS = 120_000;
/** Pause before the first retry; doubles up to `MAX_RETRY_MS`. */
const FIRST_RETRY_MS = 2000;
const MAX_RETRY_MS = 60_000;

/** The server did not answer in time. */
export class NoAnswer extends Error {}

export interface LoadProblem {
  /** One sentence: who did not deliver. */
  text: string;
  /** What to do about it, or more about the reason. */
  hint?: string;
  /** Asking again can help, so the chart does it by itself. */
  temporary: boolean;
  /** Offer "Try again": also for what only the user can fix. */
  again: boolean;
}

/**
 * What to tell the user about a failed load. `source` is the display name of the provider
 * the symbol is known to use; the server's word (`provider`) goes first.
 */
export function describeProblem(err: unknown, source?: string): LoadProblem {
  if (err instanceof NoAnswer) return temporary("The Candela server did not answer.");
  if (!isApiError(err))
    return { text: "Could not load bars.", temporary: false, again: true };
  const name = providerName(err.provider) ?? source;
  const who = name ?? "The data provider";
  switch (err.code) {
    case "network":
      return temporary("The Candela server did not answer.");
    case "provider_error":
      return temporary(`${who} did not answer.`);
    case "provider_rate_limited":
      return temporary(`${who} does not accept more requests right now.`);
    case "rate_limited":
      return temporary("Too many requests.");
    case "provider_unauthorized":
      return {
        text: `${who} rejected your API key.`,
        hint: "Check it in Settings, under Data providers.",
        temporary: false,
        again: true,
      };
  }
  if (err.status >= 500) return temporary("The Candela server has a problem.");
  return {
    text: withStop(err.message),
    hint: err.detail,
    temporary: false,
    again: false,
  };
}

const temporary = (text: string): LoadProblem => ({ text, temporary: true, again: true });

const withStop = (text: string) => (/[.!?]$/.test(text) ? text : `${text}.`);

/** What the chart shows about its load; `{}` when all is well. */
export interface LoadStatus {
  /** A request is on its way. */
  busy?: boolean;
  /** For longer than `SLOW_MS`, and nothing has failed yet. */
  slow?: boolean;
  /** The last request failed. Stays while the next one is on its way. */
  problem?: LoadProblem;
  /** When the next request starts (epoch ms). */
  retryAt?: number;
}

export interface LoadSteps<T> {
  /** Asks for the bars; called again for every retry. */
  request: (signal: AbortSignal, retry: boolean) => Promise<T>;
  /** The bars are there. An exception counts as a problem that stays. */
  done: (result: T) => void;
  /** Waiting for longer than `SLOW_MS`. */
  slow: () => void;
  describe: (err: unknown) => LoadProblem;
  /**
   * A request failed; it is repeated later if the problem is temporary. Return `false` to
   * handle it elsewhere (another `start` or `stop` has to follow).
   */
  failed: (problem: LoadProblem) => boolean | void;
}

/** Runs one load at a time and repeats it until it works or cannot work. */
export class SeriesLoad {
  private run = 0;
  private failures = 0;
  private abort: AbortController | undefined;
  private timers: ReturnType<typeof setTimeout>[] = [];
  private again: (() => void) | undefined;
  private status: LoadStatus = {};

  constructor(private readonly onStatus: (status: LoadStatus) => void) {}

  /** Starts a load; one that was under way or waiting to be repeated is dropped. */
  start<T>(steps: LoadSteps<T>): void {
    this.cancel();
    this.failures = 0;
    this.status = {};
    this.again = () => this.request(steps, true);
    this.request(steps, false);
  }

  /** "Try again": now instead of at `retryAt`. Does nothing while a request is running. */
  retry(): void {
    if (!this.status.busy) this.again?.();
  }

  /** Drops the load and what it says. */
  stop(): void {
    this.cancel();
    this.again = undefined;
    this.set({});
  }

  private cancel(): void {
    this.run++;
    this.abort?.abort();
    this.abort = undefined;
    for (const t of this.timers.splice(0)) clearTimeout(t);
  }

  private set(status: LoadStatus): void {
    this.status = status;
    this.onStatus(status);
  }

  private request<T>(steps: LoadSteps<T>, retry: boolean): void {
    this.cancel();
    const run = this.run;
    const abort = new AbortController();
    this.abort = abort;
    this.set({ busy: true, problem: this.status.problem });
    const fail = (err: unknown) => {
      if (run !== this.run) return;
      this.cancel();
      this.fail(steps, err);
    };
    this.timers.push(
      setTimeout(() => {
        if (!this.status.problem) this.set({ busy: true, slow: true });
        steps.slow();
      }, SLOW_MS),
      setTimeout(() => fail(new NoAnswer()), NO_ANSWER_MS),
    );
    steps
      .request(abort.signal, retry)
      .then((result) => {
        if (run !== this.run) return;
        this.cancel();
        const mine = this.run;
        try {
          steps.done(result);
        } catch (err) {
          console.error("showing the bars failed", err);
          if (mine === this.run) this.fail(steps, err);
          return;
        }
        // `done` may have started another load.
        if (mine === this.run) this.stop();
      })
      .catch(fail);
  }

  private fail<T>(steps: LoadSteps<T>, err: unknown): void {
    const problem = steps.describe(err);
    const run = this.run;
    if (steps.failed(problem) === false || run !== this.run) return;
    if (!problem.temporary) return this.set({ problem });
    const wanted = isApiError(err) ? (err.retryAfter ?? 0) * 1000 : 0;
    const pause = Math.min(FIRST_RETRY_MS * 2 ** this.failures++, MAX_RETRY_MS);
    const delay = Math.max(pause, wanted);
    this.timers.push(setTimeout(() => this.again?.(), delay));
    this.set({ problem, retryAt: Date.now() + delay });
  }
}
