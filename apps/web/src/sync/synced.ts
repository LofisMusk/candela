// Connects a part of the app's state with its document on the server: what happens when a
// user signs in, the per-user cache, and following the state from then on. The requests and
// merges are DocSync's. Knows no globals, so tests can run several tabs and devices.
//
// The app keeps its state on the device as it last looked (state/workspace.ts), for all
// users. A marker says whose it is; without one it is from before there was a sync, and
// belongs to the first user who signs in.
import { createEffect, createRoot, untrack } from "solid-js";
import { jsonEqual } from "../state/json";
import {
  DocSync,
  NEWER_PROBLEM,
  type DocEntry,
  type DocHttp,
  type DocProblem,
} from "./docSync";

export interface SyncedState<S> {
  name: string;
  /** What somebody has who never changed anything. Not stored on the server. */
  initial: S;
  /** The state now; tracked. */
  live: () => S;
  apply: (state: S) => void;
  read: (content: unknown) => S;
  /** `state` as a document that keeps what only `stored` has. */
  write: (state: S, stored: unknown) => unknown;
  readable?: (content: unknown) => boolean;
  /** This browser and the account both have something: what to go on with. */
  meet: (browser: S, account: S) => S | Promise<S>;
}

export interface SyncedDeps {
  /** Names the user and the server. */
  user: string;
  storage: Pick<Storage, "getItem" | "setItem"> | undefined;
  http: DocHttp;
  /** Runs one at a time across tabs. */
  lock: (name: string, fn: () => Promise<void>) => Promise<void>;
  ready: () => Promise<void>;
  problem: (problem: DocProblem | undefined) => void;
  /** Resolves when it is worth trying the server again. */
  retry: (attempt: number) => Promise<void>;
  sync?: { debounceMs?: number; followMs?: number; retryMs?: number };
}

export interface Synced {
  /** Compares with the server and sends what is unsaved. */
  resync(): void;
  /** The server has `version` now. */
  changed(version: number): void;
  /** Another tab wrote to localStorage. */
  stored(key: string | null, before: string | null, after: string | null): void;
  stop(): void;
  /** For tests. */
  idle(): Promise<void>;
}

export const cacheKey = (name: string, user: string) => `candela.${name}.v1.${user}`;
export const ownerKey = (name: string) => `candela.${name}-owner.v1`;

/** `base` is left out when `local` is the same: script sources can be large. */
const serializeEntry = ({ version, base, local }: DocEntry): string =>
  JSON.stringify(
    version && jsonEqual(base, local) ? { version, local } : { version, base, local },
  );

export function parseEntry(raw: string | null): DocEntry | undefined {
  try {
    const e = (raw ? JSON.parse(raw) : undefined) as Partial<DocEntry> | null | undefined;
    if (!e || typeof e.version !== "number" || e.local === undefined) return undefined;
    if (!e.version) return { version: 0, local: e.local };
    return { version: e.version, base: e.base ?? e.local, local: e.local };
  } catch {
    return undefined;
  }
}

export function startSynced<S>(state: SyncedState<S>, deps: SyncedDeps): Synced {
  const { storage, http } = deps;
  const key = cacheKey(state.name, deps.user);
  let sync: DocSync | undefined;
  let stopped = false;
  let stopEffect = () => {};

  const get = (k: string) => {
    try {
      return storage?.getItem(k) ?? null;
    } catch {
      return null;
    }
  };
  const set = (k: string, v: string) => {
    try {
      storage?.setItem(k, v);
    } catch {
      // Private mode or full storage: this tab still syncs from memory.
    }
  };
  const show = (next: S) => {
    if (!jsonEqual(untrack(state.live), next)) state.apply(next);
  };

  /** From here on the state and its document go together. */
  const run = (entry: DocEntry | undefined) => {
    set(ownerKey(state.name), deps.user);
    if (entry) set(key, serializeEntry(entry));
    const s = new DocSync(
      {
        http,
        save: (e) => set(key, serializeEntry(e)),
        host: {
          apply: (content) => show(state.read(content)),
          ready: deps.ready,
          problem: deps.problem,
        },
        ...(state.readable ? { readable: state.readable } : {}),
        ...deps.sync,
      },
      entry,
    );
    sync = s;
    if (entry) show(state.read(entry.local));
    createRoot((dispose) => {
      stopEffect = dispose;
      createEffect(() => {
        const now = state.live();
        untrack(() => {
          if (s.local === undefined && jsonEqual(now, state.initial)) return;
          const doc = state.write(now, s.local);
          if (!jsonEqual(doc, s.local)) s.edited(doc);
        });
      });
    });
    void s.resync();
  };

  /** Nothing is cached for this user: what the server has decides. */
  const first = async () => {
    for (let attempt = 0; !stopped; attempt++) {
      // Another tab may have been here first.
      const cached = parseEntry(get(key));
      if (cached) return run(cached);
      try {
        const doc = await http.get();
        if (stopped) return;
        if (!doc || doc === "same") return run(undefined);
        if (state.readable && !state.readable(doc.content)) {
          deps.problem(NEWER_PROBLEM);
          return;
        }
        const account = state.read(doc.content);
        const browser = untrack(state.live);
        const next = jsonEqual(browser, state.initial)
          ? account
          : await state.meet(browser, account);
        if (stopped) return;
        return run({
          version: doc.version,
          base: doc.content,
          local: state.write(next, doc.content),
        });
      } catch (err) {
        console.warn(`${state.name}: not synced yet`, err);
        await deps.retry(attempt);
      }
    }
  };

  const cached = parseEntry(get(key));
  let started: Promise<void> = Promise.resolve();
  if (cached) run(cached);
  else {
    // What another user of this browser left behind is not this user's.
    const owner = get(ownerKey(state.name));
    if (owner !== null && owner !== deps.user) show(state.initial);
    started = deps.lock(`candela.${state.name}.first`, first);
  }

  return {
    resync: () => void sync?.resync(),
    changed: (version) => sync?.changed(version),
    stored(k, before, after) {
      const next = k === key ? parseEntry(after) : undefined;
      if (next) void sync?.follow(parseEntry(before), next);
    },
    stop() {
      stopped = true;
      sync?.dispose();
      stopEffect();
      deps.problem(undefined);
    },
    async idle() {
      await started;
      await sync?.idle();
    },
  };
}
