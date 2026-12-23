// Keeps one JSON document of the user (the watchlist, the layout) in step with the server
// and with the other tabs of this browser. Contract: docs/api-workspace.md "Client sync".
//
// The entry holds `base` (the document of `version` on the server) and `local` (what the
// app shows). It is read from the per-user cache at the start and written through on every
// change, so changes made offline survive. Saves are debounced `PUT`s with `If-Match`;
// `412` means fetch, merge, try again. Requests never overlap.
//
// Like DrawingsSync, the class knows nothing about the app: the host gives it HTTP, the
// cache and callbacks. Each tab is a client of its own. Changes of another tab arrive
// through the cache (`follow`), also offline. A tab may write before it followed, so every
// write merges with what is in the cache: nobody's change is ever overwritten there.
import { errorText, isApiError } from "../api/errors";
import { jsonEqual } from "../state/json";
import { merge3 } from "./merge";

export interface ServerDoc {
  version: number;
  content: unknown;
}

export interface DocHttp {
  /** `"same"`: `ifNoneMatch` is still current. `undefined`: the server has none. */
  get(ifNoneMatch?: number): Promise<ServerDoc | "same" | undefined>;
  put(content: unknown, ifMatch: number): Promise<ServerDoc>;
}

export interface DocEntry {
  /** 0 = not on the server yet. */
  version: number;
  /** Absent with version 0. */
  base?: unknown;
  local: unknown;
}

/**
 * - `retrying`: unsaved changes could not reach the server; tried again later.
 * - `refused`: the server does not take the document (limits); it stays on this device
 *   and syncing waits for the next change.
 * - `newer`: a newer version of the app wrote it. Nothing is applied or sent.
 */
export interface DocProblem {
  kind: "retrying" | "refused" | "newer";
  message: string;
}

/** The per-user cache that the tabs of a browser share. */
export interface DocCache {
  load(): DocEntry | undefined;
  /** `false`: could not be written. */
  save(entry: DocEntry): boolean;
}

export interface DocHost {
  /** The document changed elsewhere: show it. */
  apply(content: unknown): void;
  /**
   * Resolves once the app may change under the user's hands, so not in the middle of a
   * drag or with a dialog open.
   */
  ready(): Promise<void>;
  problem(problem: DocProblem | undefined): void;
}

type Timer = ReturnType<typeof setTimeout>;

export interface DocSyncOptions {
  http: DocHttp;
  cache: DocCache;
  host: DocHost;
  /** Whether this app understands the document's format. */
  readable?: (content: unknown) => boolean;
  debounceMs?: number;
  /** How long another tab has for sending its own change before this one does. */
  followMs?: number;
  retryMs?: number;
  maxRetryMs?: number;
  setTimer?: (fn: () => void, ms: number) => Timer;
  clearTimer?: (t: Timer | undefined) => void;
}

/** Conflicts in a row before a save waits for the retry timer. */
export const MAX_CONFLICTS = 3;

export const NEWER_PROBLEM: DocProblem = {
  kind: "newer",
  message: "saved by a newer version of Candela, reload to update",
};

const isDirty = (e: DocEntry) => e.version === 0 || !jsonEqual(e.base, e.local);

export class DocSync {
  private readonly o: Required<DocSyncOptions>;
  private entry: DocEntry | undefined;
  /** `local` when it last went into the cache or came from there: what the tabs share. */
  private shared: unknown;
  private chain: Promise<void> = Promise.resolve();
  private queued = false;
  private wantFetch = false;
  private timer: Timer | undefined;
  private wait: number;
  private current: DocProblem | undefined;
  private disposed = false;

  constructor(options: DocSyncOptions, entry?: DocEntry) {
    this.o = {
      readable: () => true,
      debounceMs: 1_000,
      followMs: 5_000,
      retryMs: 2_000,
      maxRetryMs: 60_000,
      setTimer: (fn, ms) => setTimeout(fn, ms),
      clearTimer: (t) => clearTimeout(t),
      ...options,
    };
    this.wait = this.o.retryMs;
    this.entry = entry;
    this.shared = entry?.local;
  }

  /** What the app shows, as a document; `undefined` while there is none. */
  get local(): unknown {
    return this.entry?.local;
  }

  dispose(): void {
    this.disposed = true;
    this.o.clearTimer(this.timer);
  }

  /** The user changed the document; saved after the debounce. */
  edited(local: unknown): void {
    this.put({ version: 0, ...this.entry, local });
    // A refused document is tried again with the new content.
    if (this.current?.kind === "refused") this.setProblem(undefined);
    this.schedule(this.o.debounceMs);
  }

  /** `workspace_changed` from the WebSocket. */
  changed(version: number): void {
    // Usually the echo of our own write.
    if (version > (this.entry?.version ?? 0)) void this.enqueue(true);
  }

  /** Compares with the server and saves what is unsaved (start, reconnect, foreground). */
  resync(): Promise<void> {
    return this.enqueue(true);
  }

  /** Another tab wrote to the cache. */
  follow(): Promise<void> {
    this.chain = this.chain.then(async () => {
      await this.o.host.ready();
      const next = this.disposed ? undefined : this.o.cache.load();
      if (!next || !this.o.readable(next.local)) return;
      const mine = this.entry;
      const local = mine ? merge3(this.shared, mine.local, next.local) : next.local;
      const newer = !mine || next.version >= mine.version ? next : mine;
      const entry = { ...newer, local };
      this.shared = next.local;
      if (jsonEqual(entry, next)) this.entry = entry;
      else this.put(entry);
      this.show(mine?.local, local);
      // The other tab sends it, unless it is closed by then.
      if (isDirty(entry) && !this.timer) this.schedule(this.o.followMs);
    });
    return this.chain;
  }

  /** Resolves when everything queued so far has finished (tests). */
  idle(): Promise<void> {
    return this.chain;
  }

  /** `fromServer`: the server just said that this is its version. */
  private put(entry: DocEntry, fromServer = false): void {
    this.entry = entry;
    const there = this.o.cache.load();
    // A tab with a newer app wrote it.
    if (there && !this.o.readable(there.local)) return;
    // Another tab's change that is not followed yet stays in the cache; `follow` shows it.
    const local = there ? merge3(this.shared, entry.local, there.local) : entry.local;
    const known = there && !fromServer && there.version > entry.version ? there : entry;
    if (this.o.cache.save({ ...known, local })) this.shared = entry.local;
  }

  private show(before: unknown, after: unknown): void {
    if (!jsonEqual(before, after)) this.o.host.apply(after);
  }

  private schedule(ms: number): void {
    this.o.clearTimer(this.timer);
    this.timer = this.o.setTimer(() => {
      this.timer = undefined;
      void this.enqueue(false);
    }, ms);
  }

  /** Queues one round after the current request; queued rounds merge. */
  private enqueue(fetch: boolean): Promise<void> {
    this.wantFetch ||= fetch;
    if (this.queued) return this.chain;
    this.queued = true;
    this.chain = this.chain.then(async () => {
      this.queued = false;
      const f = this.wantFetch;
      this.wantFetch = false;
      if (this.disposed) return;
      try {
        if (f) await this.fetch();
        if (this.current && this.current.kind !== "retrying") return;
        await this.save();
        this.wait = this.o.retryMs;
        this.setProblem(undefined);
      } catch (err) {
        this.failed(err);
      }
    });
    return this.chain;
  }

  /** Takes the server's document as the new base, merging unsaved changes. */
  private async fetch(): Promise<void> {
    const doc = await this.o.http.get(this.entry?.version || undefined);
    if (doc === "same" || this.disposed) return;
    if (!doc) {
      // Gone from the server (restored from an older backup): this copy goes there again.
      if (this.entry?.version) this.put({ version: 0, local: this.entry.local }, true);
      return;
    }
    if (!this.o.readable(doc.content)) {
      this.setProblem(NEWER_PROBLEM);
      return;
    }
    if (this.current?.kind === "newer") this.setProblem(undefined);
    await this.o.host.ready();
    if (this.disposed) return;
    // Read after waiting: the user may have changed something meanwhile. Whatever the
    // server has replaces `base`, also a lower version (restored from a backup).
    const mine = this.entry;
    const local = mine ? merge3(mine.base, mine.local, doc.content) : doc.content;
    this.put({ version: doc.version, base: doc.content, local }, true);
    this.show(mine?.local, local);
  }

  /** PUTs until the server has `local`. */
  private async save(): Promise<void> {
    for (let conflicts = 0; ;) {
      const sending = this.entry;
      if (!sending || !isDirty(sending) || this.disposed) return;
      try {
        const doc = await this.o.http.put(sending.local, sending.version);
        if (this.disposed) return;
        const { local } = this.entry ?? sending;
        this.put({ version: doc.version, base: sending.local, local }, true);
      } catch (err) {
        if (!isApiError(err, "version_conflict") || ++conflicts >= MAX_CONFLICTS)
          throw err;
        await this.fetch();
        if (this.current?.kind === "newer") return;
      }
    }
  }

  private setProblem(p: DocProblem | undefined): void {
    if (this.current?.kind === p?.kind && this.current?.message === p?.message) return;
    this.current = p;
    this.o.host.problem(p);
  }

  private failed(err: unknown): void {
    if (this.disposed) return;
    const api = isApiError(err) ? err : undefined;
    // Signed out: the session code takes over.
    if (api?.code === "unauthorized" || api?.code === "invalid_token") return;
    if (api?.status === 413 || api?.status === 422) {
      this.setProblem({
        kind: "refused",
        message: `${errorText(err)}; kept on this device`,
      });
      return;
    }
    // Nothing unsaved: a failed fetch is repeated on the next resync.
    if (!this.entry || !isDirty(this.entry)) return;
    this.setProblem({
      kind: "retrying",
      message:
        api?.code === "network"
          ? "offline, will retry"
          : api?.code === "version_conflict"
            ? "changed on another device, will retry"
            : "server error, will retry",
    });
    this.schedule(api?.retryAfter ? api.retryAfter * 1000 : this.wait);
    this.wait = Math.min(this.wait * 2, this.o.maxRetryMs);
  }
}
