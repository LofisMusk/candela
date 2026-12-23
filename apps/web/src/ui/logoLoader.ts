// Logos of symbols: which to ask for, when, and what to keep. The answers come
// from the user's own Candela server (docs/api-market.md#logos): an image, or the
// address of one at Elbstream (externalLogo.ts). No DOM and no network here, so it
// can be tested.

/** Fetches a logo as a URL an `<img>` can show; undefined when there is none (now). */
export type LoadLogo = (symbol: string, freeOnly: boolean) => Promise<string | undefined>;

export interface LogoLoaderOptions {
  /** Requests at a time; few, so chart data never waits behind logos. */
  parallel?: number;
  /** Logos kept in memory. */
  max?: number;
  /**
   * When to ask again while a symbol without a logo stays on screen: the server
   * may still be loading it. Settled answers come from the browser's cache.
   */
  retryMs?: readonly number[];
}

interface Watcher {
  freeOnly: boolean;
  onLogo: (url: string) => void;
}

interface Wanted {
  watchers: Set<Watcher>;
  state: "waiting" | "queued" | "loading";
  attempt: number;
  timer?: ReturnType<typeof setTimeout>;
}

export class LogoLoader {
  private readonly parallel: number;
  private readonly max: number;
  private readonly retryMs: readonly number[];
  /** Loaded logos, least recently used first. */
  private readonly logos = new Map<string, string>();
  private readonly wanted = new Map<string, Wanted>();
  private queue: string[] = [];
  private active = 0;

  constructor(
    private readonly load: LoadLogo,
    options: LogoLoaderOptions = {},
  ) {
    this.parallel = options.parallel ?? 3;
    this.max = options.max ?? 500;
    this.retryMs = options.retryMs ?? [20_000, 120_000, 600_000];
  }

  /** The logo, if it is loaded already. */
  peek(symbol: string): string | undefined {
    const url = this.logos.get(symbol);
    if (url !== undefined) {
      this.logos.delete(symbol);
      this.logos.set(symbol, url);
    }
    return url;
  }

  /**
   * Calls `onLogo` once the logo is there (at once when it is loaded). With
   * `freeOnly` the server spends no logo credits. Returns a function to stop.
   */
  watch(symbol: string, freeOnly: boolean, onLogo: (url: string) => void): () => void {
    const url = this.peek(symbol);
    if (url !== undefined) {
      onLogo(url);
      return () => {};
    }
    const watcher = { freeOnly, onLogo };
    let want = this.wanted.get(symbol);
    if (!want) {
      want = { watchers: new Set(), state: "waiting", attempt: 0 };
      this.wanted.set(symbol, want);
      this.enqueue(symbol, want);
    } else if (!freeOnly && onlyFree(want) && want.state === "waiting") {
      // Asked before, but not for everything.
      want.attempt = 0;
      this.enqueue(symbol, want);
    }
    const mine = want;
    mine.watchers.add(watcher);
    this.pump();
    return () => {
      mine.watchers.delete(watcher);
      if (mine.watchers.size > 0) return;
      clearTimeout(mine.timer);
      if (this.wanted.get(symbol) === mine) this.wanted.delete(symbol);
    };
  }

  /** Forgets everything (signed out, or another server). */
  clear(): void {
    for (const want of this.wanted.values()) clearTimeout(want.timer);
    this.wanted.clear();
    this.logos.clear();
    this.queue = [];
  }

  private enqueue(symbol: string, want: Wanted): void {
    clearTimeout(want.timer);
    want.state = "queued";
    this.queue.push(symbol);
  }

  private pump(): void {
    while (this.active < this.parallel) {
      const symbol = this.queue.shift();
      if (symbol === undefined) return;
      const want = this.wanted.get(symbol);
      // Its row left the screen while it waited, or it was queued again.
      if (want?.state !== "queued" || want.watchers.size === 0) continue;
      void this.fetch(symbol, want);
    }
  }

  private async fetch(symbol: string, want: Wanted): Promise<void> {
    want.state = "loading";
    this.active++;
    const freeOnly = onlyFree(want);
    // A failure is no different from a missing logo: the letter stays.
    const url = await this.load(symbol, freeOnly).catch(() => undefined);
    this.active--;
    if (this.wanted.get(symbol) === want) {
      if (url !== undefined) {
        this.keep(symbol, url);
        this.wanted.delete(symbol);
        for (const w of want.watchers) w.onLogo(url);
      } else if (freeOnly && !onlyFree(want)) {
        this.enqueue(symbol, want);
      } else {
        want.state = "waiting";
        const wait = this.retryMs[want.attempt++];
        if (wait !== undefined) {
          want.timer = setTimeout(() => {
            this.enqueue(symbol, want);
            this.pump();
          }, wait);
        }
      }
    }
    this.pump();
  }

  private keep(symbol: string, url: string): void {
    this.logos.set(symbol, url);
    for (const oldest of this.logos.keys()) {
      if (this.logos.size <= this.max) break;
      this.logos.delete(oldest);
    }
  }
}

const onlyFree = (want: Wanted) => [...want.watchers].every((w) => w.freeOnly);
