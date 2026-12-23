// The drawings sync loop of docs/api-drawings.md "Client sync": per symbol a
// `base` (the drawings of `baseVersion` on the server) and `local` (what the
// chart shows), kept in the per-user cache. Saves are debounced `PUT`s with
// `If-Match`; a `412 version_conflict` refetches, merges drawing by drawing and
// tries again. Requests for one symbol never overlap.
//
// The class knows nothing about the chart or the app: the host gives it HTTP,
// the cache and callbacks (`apply` shows drawings, `problem` reports errors).
// The state lives in memory, read from the cache once at start and written
// through on every change: each tab is its own client, like another device,
// so two tabs sharing the cache never mistake each other's base for theirs.
import type { ApiClient } from "../api/client";
import { isApiError, errorText } from "../api/errors";
import type { DrawingSymbolList, SymbolDrawings } from "../api/types";
import type { CachedSymbol, DrawingsCache } from "./cache";
import { diffDocs } from "../history/changes";
import {
  drawingId,
  drawingsEqual,
  mergeDrawings,
  mergeMigration,
  refusedIndexes,
} from "./merge";
import type { StoredDrawing } from "./storage";

export interface ServerDrawings {
  version: number;
  drawings: StoredDrawing[];
}

export interface DrawingsHttp {
  /** `undefined` = `304`: `ifNoneMatch` is still current. */
  get(symbol: string, ifNoneMatch?: number): Promise<ServerDrawings | undefined>;
  put(
    symbol: string,
    drawings: StoredDrawing[],
    ifMatch: number,
  ): Promise<ServerDrawings>;
  /** Every symbol with stored drawings and its version. */
  list(): Promise<{ symbol: string; version: number }[]>;
}

/**
 * - `retrying`: unsaved changes could not reach the server; tried again later.
 * - `refused`: the server refused the drawings (invalid, too large, limits);
 *   they stay on this device and syncing waits for the next change.
 */
export interface SyncProblem {
  kind: "retrying" | "refused";
  message: string;
}

export interface SyncHost {
  /** The drawings of `symbol` changed (merge or another device): show them if open. */
  apply(symbol: string, drawings: StoredDrawing[]): void;
  problem(symbol: string, problem: SyncProblem | undefined): void;
}

type Timer = ReturnType<typeof setTimeout>;

export interface DrawingsSyncOptions {
  http: DrawingsHttp;
  cache: Pick<DrawingsCache, "load" | "set">;
  host: SyncHost;
  /** A fresh drawing id (for migrated drawings whose id is taken). */
  newId: () => string;
  debounceMs?: number;
  retryMs?: number;
  maxRetryMs?: number;
  setTimer?: (fn: () => void, ms: number) => Timer;
  clearTimer?: (t: Timer | undefined) => void;
}

/** Conflicts in a row before a save waits for the retry timer. */
export const MAX_CONFLICTS = 3;

interface Run {
  /** The requests of this symbol, one after the other. */
  chain: Promise<void>;
  queued: boolean;
  wantFetch: boolean;
  timer?: Timer;
  retryMs: number;
  problem?: SyncProblem;
}

const emptyEntry = (): CachedSymbol => ({ baseVersion: 0, base: [], local: [] });
const isDirty = (e: CachedSymbol) => !drawingsEqual(e.local, e.base);

export class DrawingsSync {
  private readonly http: DrawingsHttp;
  private readonly cache: DrawingsSyncOptions["cache"];
  private readonly host: SyncHost;
  private readonly newId: () => string;
  private readonly debounceMs: number;
  private readonly retryMs: number;
  private readonly maxRetryMs: number;
  private readonly setTimer: (fn: () => void, ms: number) => Timer;
  private readonly clearTimer: (t: Timer | undefined) => void;

  private readonly runs = new Map<string, Run>();
  private readonly entries: Map<string, CachedSymbol>;
  /** The symbols on screen. */
  private readonly shown = new Set<string>();
  private resyncing: Promise<void> | undefined;
  private disposed = false;

  constructor(o: DrawingsSyncOptions) {
    this.http = o.http;
    this.cache = o.cache;
    this.host = o.host;
    this.newId = o.newId;
    this.debounceMs = o.debounceMs ?? 1_000;
    this.retryMs = o.retryMs ?? 2_000;
    this.maxRetryMs = o.maxRetryMs ?? 60_000;
    this.setTimer = o.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
    this.clearTimer = o.clearTimer ?? ((t) => clearTimeout(t));
    this.entries = new Map(Object.entries(this.cache.load()));
  }

  private get(symbol: string): CachedSymbol | undefined {
    return this.entries.get(symbol);
  }

  private put(symbol: string, e: CachedSymbol): void {
    this.entries.set(symbol, e);
    this.cache.set(symbol, e);
  }

  /** Checks every cached symbol against the server and saves what is unsaved. */
  start(): Promise<void> {
    return this.resync();
  }

  dispose(): void {
    this.disposed = true;
    for (const r of this.runs.values()) this.clearTimer(r.timer);
  }

  /**
   * A chart opened `symbol`: returns the cached drawings to show at once and
   * fetches the server's copy (`apply` follows if it differs).
   */
  open(symbol: string): StoredDrawing[] {
    this.shown.add(symbol);
    this.host.problem(symbol, this.run(symbol).problem);
    void this.enqueue(symbol, true);
    return this.get(symbol)?.local ?? [];
  }

  /** No chart shows `symbol` any more: its changes elsewhere are fetched when one does. */
  close(symbol: string): void {
    this.shown.delete(symbol);
  }

  /**
   * The user changed the drawings of `symbol`; saved after the debounce. `undo`: by an
   * undo or redo, which gives way to changes made elsewhere in the meantime.
   */
  edited(symbol: string, local: StoredDrawing[], undo = false): void {
    const e = this.get(symbol) ?? emptyEntry();
    const undone = new Set(e.undone);
    for (const { id } of diffDocs(e.local, local, drawingId)) {
      if (undo) undone.add(id);
      else undone.delete(id);
    }
    if (undone.size) e.undone = [...undone];
    else delete e.undone;
    e.local = local;
    this.put(symbol, e);
    const r = this.run(symbol);
    // A refused symbol is tried again with the new content.
    if (r.problem?.kind === "refused") this.setProblem(symbol, undefined);
    this.schedule(symbol, this.debounceMs);
  }

  /** `drawings_changed` from the WebSocket. */
  changed(symbol: string, version: number): void {
    const e = this.get(symbol);
    // Usually the echo of our own write.
    if (e && version <= e.baseVersion) return;
    if (this.shown.has(symbol)) {
      void this.enqueue(symbol, true);
    } else if (e && !e.stale) {
      e.stale = true;
      this.put(symbol, e);
      if (isDirty(e)) void this.enqueue(symbol);
    }
  }

  /**
   * Compares every cached symbol's version with `GET /drawings` (after
   * `drawings_lagged`, a reconnect or coming back to the foreground) and saves
   * unsaved symbols. Concurrent calls share one run.
   */
  resync(): Promise<void> {
    this.resyncing ??= this.runResync().finally(() => {
      this.resyncing = undefined;
    });
    return this.resyncing;
  }

  /** The current problem of `symbol`, if any. */
  problemOf(symbol: string): SyncProblem | undefined {
    return this.runs.get(symbol)?.problem;
  }

  /** Resolves when every request queued so far has finished (tests). */
  async idle(): Promise<void> {
    await this.resyncing;
    await Promise.all([...this.runs.values()].map((r) => r.chain));
  }

  private async runResync(): Promise<void> {
    let versions: Map<string, number> | undefined;
    try {
      versions = new Map((await this.http.list()).map((s) => [s.symbol, s.version]));
    } catch {
      // Offline: still try to save what is unsaved (it fails cheaply).
    }
    if (this.disposed) return;
    for (const [symbol, e] of [...this.entries]) {
      if (versions) {
        const v = versions.get(symbol) ?? 0;
        if (v !== e.baseVersion) {
          if (!e.stale) {
            e.stale = true;
            this.put(symbol, e);
          }
          const open = this.shown.has(symbol);
          if (open || isDirty(e)) void this.enqueue(symbol, open);
          continue;
        }
        if (e.stale) {
          delete e.stale;
          this.put(symbol, e);
        }
      }
      if (isDirty(e) && this.run(symbol).problem?.kind !== "refused")
        void this.enqueue(symbol);
    }
    for (const symbol of this.shown)
      if (!this.entries.has(symbol) && (versions?.get(symbol) ?? 0) > 0)
        void this.enqueue(symbol, true);
  }

  private run(symbol: string): Run {
    let r = this.runs.get(symbol);
    if (!r) {
      r = {
        chain: Promise.resolve(),
        queued: false,
        wantFetch: false,
        retryMs: this.retryMs,
      };
      this.runs.set(symbol, r);
    }
    return r;
  }

  private schedule(symbol: string, ms: number): void {
    const r = this.run(symbol);
    this.clearTimer(r.timer);
    r.timer = this.setTimer(() => {
      r.timer = undefined;
      void this.enqueue(symbol);
    }, ms);
  }

  /** Queues one sync of `symbol` after its current request; queued syncs merge. */
  private enqueue(symbol: string, fetch = false): Promise<void> {
    const r = this.run(symbol);
    r.wantFetch ||= fetch;
    if (r.queued) return r.chain;
    r.queued = true;
    this.clearTimer(r.timer);
    r.timer = undefined;
    r.chain = r.chain.then(() => {
      r.queued = false;
      const f = r.wantFetch;
      r.wantFetch = false;
      return this.syncSymbol(symbol, f);
    });
    return r.chain;
  }

  private setProblem(symbol: string, p: SyncProblem | undefined): void {
    const r = this.run(symbol);
    if (r.problem?.kind === p?.kind && r.problem?.message === p?.message) return;
    r.problem = p;
    this.host.problem(symbol, p);
  }

  private async syncSymbol(symbol: string, fetch: boolean): Promise<void> {
    if (this.disposed) return;
    const r = this.run(symbol);
    try {
      let e = this.get(symbol) ?? emptyEntry();
      if (fetch || e.stale) {
        const doc = await this.http.get(symbol, e.baseVersion);
        if (this.disposed) return;
        // Re-read: the user may have drawn while the request ran.
        e = this.get(symbol) ?? emptyEntry();
        if (doc) e = this.adopt(symbol, e, doc);
        else delete e.stale;
        this.put(symbol, e);
      }
      if (r.problem?.kind === "refused") return;
      await this.save(symbol);
      r.retryMs = this.retryMs;
      this.setProblem(symbol, undefined);
    } catch (err) {
      this.failed(symbol, err);
    }
  }

  /** Takes the server's document as the new base, merging unsaved changes. */
  private adopt(symbol: string, e: CachedSymbol, doc: ServerDrawings): CachedSymbol {
    const before = e.local;
    let local: StoredDrawing[];
    if (!isDirty(e)) local = doc.drawings;
    else if (e.migrate) local = mergeMigration(e.local, doc.drawings, this.newId);
    else local = mergeDrawings(e.base, e.local, doc.drawings, new Set(e.undone));
    const next: CachedSymbol = {
      ...e,
      base: doc.drawings,
      baseVersion: doc.version,
      local,
    };
    delete next.stale;
    delete next.migrate;
    if (!isDirty(next)) delete next.undone;
    if (!drawingsEqual(before, local)) this.host.apply(symbol, local);
    return next;
  }

  /** PUTs until the server has `local` (merging on conflicts). */
  private async save(symbol: string): Promise<void> {
    let conflicts = 0;
    for (;;) {
      const e = this.get(symbol);
      if (!e || !isDirty(e) || this.disposed) return;
      const sending = e.local;
      try {
        const doc = await this.http.put(symbol, sending, e.baseVersion);
        const cur = this.get(symbol) ?? e;
        const next: CachedSymbol = {
          ...cur,
          base: doc.drawings,
          baseVersion: doc.version,
        };
        // The server's copy of what we sent (key order, numbers) unless the
        // user changed something meanwhile (saved on the next turn).
        if (drawingsEqual(cur.local, sending)) next.local = doc.drawings;
        delete next.stale;
        delete next.migrate;
        delete next.legacy;
        if (!isDirty(next)) delete next.undone;
        this.put(symbol, next);
      } catch (err) {
        if (isApiError(err, "version_conflict")) {
          if (++conflicts >= MAX_CONFLICTS) throw err;
          const doc = await this.http.get(symbol);
          if (!doc) throw err;
          this.put(symbol, this.adopt(symbol, this.get(symbol) ?? e, doc));
          continue;
        }
        if (e.legacy && isApiError(err, "validation_failed")) {
          // Imported drawings this server refuses: set aside, send the rest.
          const ids = new Set(
            refusedIndexes(err.fieldErrors)
              .map((i) => sending[i]?.id)
              .filter((id): id is string => id !== undefined),
          );
          if (ids.size) {
            const cur = this.get(symbol) ?? e;
            const refused = cur.local.filter((d) => ids.has(d.id));
            const kept = (cur.rejected ?? []).filter((d) => !ids.has(d.id));
            const local = cur.local.filter((d) => !ids.has(d.id));
            this.put(symbol, { ...cur, local, rejected: [...kept, ...refused] });
            this.host.apply(symbol, local);
            continue;
          }
        }
        throw err;
      }
    }
  }

  private failed(symbol: string, err: unknown): void {
    if (this.disposed) return;
    if (isApiError(err) && (err.code === "unauthorized" || err.code === "invalid_token"))
      return; // signed out; the session code takes over
    const e = this.get(symbol);
    if (
      isApiError(err) &&
      (err.status === 413 || err.status === 422 || err.code === "too_large")
    ) {
      this.setProblem(symbol, { kind: "refused", message: refusedMessage(err) });
      return;
    }
    // Nothing unsaved: a failed fetch is retried on the next resync.
    if (!e || !isDirty(e)) return;
    const r = this.run(symbol);
    const wait = isApiError(err) && err.retryAfter ? err.retryAfter * 1000 : r.retryMs;
    r.retryMs = Math.min(r.retryMs * 2, this.maxRetryMs);
    this.setProblem(symbol, {
      kind: "retrying",
      message:
        isApiError(err) && err.code === "network"
          ? "offline, will retry"
          : isApiError(err, "version_conflict")
            ? "changed on another device, will retry"
            : "server error, will retry",
    });
    this.schedule(symbol, wait);
  }
}

function refusedMessage(err: unknown): string {
  if (isApiError(err) && (err.status === 413 || err.code === "too_large"))
    return "too many drawings on this symbol (512 KiB limit), kept on this device";
  return `${errorText(err)}; kept on this device`;
}

const drawingsPath = (symbol: string) => `/api/v1/drawings/${encodeURIComponent(symbol)}`;

const fromServer = (doc: SymbolDrawings): ServerDrawings => ({
  version: doc.version,
  drawings: doc.drawings as unknown as StoredDrawing[],
});

/** `DrawingsHttp` on the app's API client. */
export function drawingsHttp(client: ApiClient): DrawingsHttp {
  return {
    async get(symbol, ifNoneMatch) {
      const res = await client.exchange<SymbolDrawings>(
        "get",
        drawingsPath(symbol),
        undefined,
        ifNoneMatch === undefined
          ? {}
          : { headers: { "If-None-Match": `"${ifNoneMatch}"` } },
      );
      return res.status === 304 || !res.body ? undefined : fromServer(res.body);
    },
    async put(symbol, drawings, ifMatch) {
      const res = await client.exchange<SymbolDrawings>(
        "put",
        drawingsPath(symbol),
        { drawings },
        { headers: { "If-Match": `"${ifMatch}"` } },
      );
      if (!res.body) throw new Error("empty response");
      return fromServer(res.body);
    },
    async list() {
      const res = await client.request<DrawingSymbolList>("get", "/api/v1/drawings");
      return res.symbols.map((s) => ({ symbol: s.symbol, version: s.version }));
    },
  };
}
