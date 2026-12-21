// The Pine scripts sync of docs/api-scripts.md "Client sync". Every script the
// user sees is a `LocalScript`: its name and source plus `synced`, the server
// state it is based on. A change marks it dirty; the sync sends it with
// `PUT /scripts/{id}` and `If-Match: <synced.version>` (`"0"` for a script the
// server has never seen, e.g. one imported from the old localStorage store).
//
// Nothing is ever lost on a conflict (`412`): if the server copy equals ours we
// adopt it; if only the server changed we take it; if both changed, this id
// takes the server's content and our text becomes a new script
// "<name> (conflict copy)". A delete here that meets an edit elsewhere keeps
// the edit; an edit here that meets a delete elsewhere restores the script.
//
// The class knows nothing about Solid or storage: the host gives it HTTP and a
// state with read/write access (backed by the store and the per-user cache).
import { isApiError, errorText } from "../api/errors";

export interface SyncedState {
  version: number;
  name: string;
  source: string;
}

export interface LocalScript {
  id: string;
  name: string;
  source: string;
  /** UTC ms. */
  created: number;
  updated: number;
  /** The server state this copy is based on; absent = never uploaded. */
  synced?: SyncedState;
  /** Deleted here; the `DELETE` is not confirmed yet. */
  deleted?: boolean;
}

export interface ServerScript {
  id: string;
  name: string;
  source: string;
  version: number;
  deleted: boolean;
  created_at: number;
  updated_at: number;
}

export interface ServerSummary {
  id: string;
  version: number;
  deleted: boolean;
}

export interface ScriptsHttp {
  list(): Promise<ServerSummary[]>;
  /** `undefined` = no such script (404). */
  get(id: string): Promise<ServerScript | undefined>;
  put(id: string, name: string, source: string, ifMatch: number): Promise<ServerScript>;
  delete(id: string, ifMatch: number): Promise<ServerScript>;
}

export interface ScriptsState {
  all(): LocalScript[];
  get(id: string): LocalScript | undefined;
  set(script: LocalScript): void;
  remove(id: string): void;
}

export interface ScriptsProblem {
  /** `refused`: the server will not take it (too large, limits); waits for the next edit. */
  kind: "retrying" | "refused";
  message: string;
  id?: string;
}

type Timer = ReturnType<typeof setTimeout>;

export interface ScriptsSyncOptions {
  http: ScriptsHttp;
  state: ScriptsState;
  newId: () => string;
  problem?: (p: ScriptsProblem | undefined) => void;
  debounceMs?: number;
  retryMs?: number;
  maxRetryMs?: number;
  now?: () => number;
  setTimer?: (fn: () => void, ms: number) => Timer;
  clearTimer?: (t: Timer | undefined) => void;
}

export const CONFLICT_SUFFIX = " (conflict copy)";

/** Unsaved here: a delete to send, or text the server does not have. */
export function isDirty(s: LocalScript): boolean {
  if (s.deleted) return s.synced !== undefined;
  return !s.synced || s.synced.name !== s.name || s.synced.source !== s.source;
}

const syncedOf = (r: ServerScript): SyncedState => ({
  version: r.version,
  name: r.name,
  source: r.source,
});

const fromServer = (r: ServerScript): LocalScript => ({
  id: r.id,
  name: r.name,
  source: r.source,
  created: r.created_at,
  updated: r.updated_at,
  synced: syncedOf(r),
});

const status = (e: unknown) => (isApiError(e) ? e.status : undefined);

export class ScriptsSync {
  private readonly o: Required<Omit<ScriptsSyncOptions, "problem">> &
    Pick<ScriptsSyncOptions, "problem">;
  /** One request at a time, in order. */
  private chain: Promise<boolean> = Promise.resolve(true);
  private timer?: Timer;
  private retryTimer?: Timer;
  private retryMs: number;
  private refused = new Set<string>();
  private disposed = false;

  constructor(o: ScriptsSyncOptions) {
    this.o = {
      debounceMs: 800,
      retryMs: 2_000,
      maxRetryMs: 60_000,
      now: () => Date.now(),
      setTimer: (fn, ms) => setTimeout(fn, ms),
      clearTimer: (t) => clearTimeout(t),
      ...o,
    };
    this.retryMs = this.o.retryMs;
  }

  /** Compares with the server and sends what is unsaved. */
  start(): Promise<void> {
    return this.resync();
  }

  dispose(): void {
    this.disposed = true;
    this.o.clearTimer(this.timer);
    this.o.clearTimer(this.retryTimer);
  }

  /** A script changed here (edit, rename, delete): send it soon. */
  edited(id: string): void {
    this.refused.delete(id);
    this.o.clearTimer(this.timer);
    this.timer = this.o.setTimer(() => void this.flush(), this.o.debounceMs);
  }

  /** `scripts_changed` from the WebSocket. */
  async changed(id: string, version: number, deleted: boolean): Promise<void> {
    await this.enqueue(() => this.pull({ id, version, deleted }));
  }

  /** After (re)connecting, `scripts_lagged` or coming back online. */
  async resync(): Promise<void> {
    const ok = await this.enqueue(async () => {
      const list = await this.o.http.list();
      const onServer = new Set(list.map((s) => s.id));
      for (const s of list) await this.pull(s);
      // Known to the server before, missing now (e.g. another server): upload again.
      for (const s of this.o.state.all()) {
        if (s.synced && !onServer.has(s.id)) {
          if (s.deleted) this.o.state.remove(s.id);
          else this.o.state.set({ ...s, synced: undefined });
        }
      }
    });
    if (ok) await this.flush();
  }

  /** Sends every unsaved script. */
  async flush(): Promise<void> {
    this.o.clearTimer(this.timer);
    await this.enqueue(async () => {
      for (const s of this.o.state.all()) {
        if (this.disposed) return;
        if (isDirty(s) && !this.refused.has(s.id)) await this.send(s.id);
      }
    });
  }

  /** Runs `job` after the others; resolves to whether it succeeded. */
  private enqueue(job: () => Promise<void>): Promise<boolean> {
    const run = this.chain.then(async () => {
      if (this.disposed) return false;
      try {
        await job();
        this.retryMs = this.o.retryMs;
        if (this.refused.size === 0) this.o.problem?.(undefined);
        return true;
      } catch (e) {
        this.failed(e);
        return false;
      }
    });
    this.chain = run;
    return run;
  }

  private failed(e: unknown) {
    const code = status(e);
    const message = errorText(e);
    if (code !== undefined && code >= 400 && code < 500 && code !== 408 && code !== 429) {
      this.o.problem?.({ kind: "refused", message });
      return;
    }
    this.o.problem?.({ kind: "retrying", message });
    this.o.clearTimer(this.retryTimer);
    this.retryTimer = this.o.setTimer(() => void this.resync(), this.retryMs);
    this.retryMs = Math.min(this.retryMs * 2, this.o.maxRetryMs);
  }

  /** Brings one script in line with a server summary. */
  private async pull(s: ServerSummary): Promise<void> {
    const local = this.o.state.get(s.id);
    if (local?.synced && local.synced.version >= s.version) return;
    if (local && isDirty(local)) return; // `send` sorts it out (412)
    if (s.deleted) {
      if (local) this.o.state.remove(s.id);
      return;
    }
    const r = await this.o.http.get(s.id);
    if (!r || r.deleted) {
      if (local) this.o.state.remove(s.id);
      return;
    }
    const now = this.o.state.get(s.id);
    if (now && isDirty(now)) return; // edited while fetching
    this.o.state.set(
      now ? { ...now, ...fromServer(r), created: now.created } : fromServer(r),
    );
  }

  private async send(id: string): Promise<void> {
    const s = this.o.state.get(id);
    if (!s || !isDirty(s)) return;
    const ifMatch = s.synced?.version ?? 0;
    try {
      if (s.deleted) {
        await this.o.http.delete(id, ifMatch);
        this.o.state.remove(id);
        return;
      }
      const r = await this.o.http.put(id, s.name, s.source, ifMatch);
      this.adopt(id, r);
    } catch (e) {
      if (s.deleted && status(e) === 404) {
        this.o.state.remove(id);
        return;
      }
      if (status(e) === 412) return this.conflict(id);
      if (status(e) === 422 || status(e) === 413) {
        this.refused.add(id);
        this.o.problem?.({ kind: "refused", message: errorText(e), id });
        return;
      }
      throw e;
    }
  }

  /** The server took our write: it is the new base, unless edited meanwhile. */
  private adopt(id: string, r: ServerScript) {
    const now = this.o.state.get(id);
    if (!now) return;
    this.o.state.set({ ...now, synced: syncedOf(r) });
  }

  private async conflict(id: string): Promise<void> {
    const s = this.o.state.get(id);
    if (!s) return;
    const r = await this.o.http.get(id);
    if (!r) {
      // Gone on the server (should not happen: deletes leave tombstones).
      this.o.state.set({ ...s, synced: undefined });
      return this.send(id);
    }
    if (s.deleted) {
      if (r.deleted) this.o.state.remove(id);
      // Edited elsewhere after our base: keep that edit instead of deleting it.
      else this.o.state.set(fromServer(r));
      return;
    }
    if (r.deleted) {
      // Deleted elsewhere, edited here: restore with our text.
      this.o.state.set({ ...s, synced: { ...syncedOf(r), name: "", source: "" } });
      return this.send(id);
    }
    const base = s.synced ?? { version: 0, name: r.name, source: "" };
    const name = s.name !== base.name ? s.name : r.name;
    const both = s.source !== base.source && r.source !== base.source;
    if (both && s.source !== r.source) {
      // Both changed the text: keep theirs here and ours as a copy.
      const now = this.o.now();
      this.o.state.set({
        id: this.o.newId(),
        name: `${s.name}${CONFLICT_SUFFIX}`,
        source: s.source,
        created: now,
        updated: now,
      });
      this.o.state.set({ ...fromServer(r), created: s.created });
      return;
    }
    // One side changed each field: take that side.
    const source = s.source !== base.source ? s.source : r.source;
    this.o.state.set({ ...s, name, source, synced: syncedOf(r) });
    return this.send(id);
  }
}

/** Old localStorage scripts become unsynced local scripts (uploaded with `If-Match: "0"`). */
export function importLegacyScripts(
  legacy: {
    id: string;
    name: string;
    source: string;
    created: number;
    updated: number;
  }[],
  existing: LocalScript[],
): LocalScript[] {
  const have = new Map(existing.map((s) => [s.id, s]));
  const out = [...existing];
  for (const l of legacy) {
    const e = have.get(l.id);
    if (e && e.source === l.source && e.name === l.name) continue;
    if (e) {
      // Same id with other text (should not happen): keep both.
      out.push({ ...l, id: `${l.id}-local`, synced: undefined });
      continue;
    }
    out.push({ ...l, synced: undefined });
  }
  return out;
}
