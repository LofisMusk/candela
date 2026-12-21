// Pine library sources for `import <owner>/<Name>/<version>` (docs/api-scripts.md
// "Libraries"). Versions never change on the server, so a fetched source is
// cached for good: in memory and in localStorage per server (offline use).
// Before compiling, callers ask `ensureLibraries(sources)`; it resolves the
// paths it does not know yet (with what they import) through
// `POST /libraries/resolve`, hands every known source to the engine
// (`setPineLibraries`) and bumps `librariesRevision`, so the chart retries
// indicators that failed on a missing library.
import { createSignal } from "solid-js";
import { api } from "../api";
import { serverKey } from "../api/server";
import type { PineImport } from "./types";

export const LIBRARIES_KEY = "candela.pine.libraries.v1";
/** Stop caching in localStorage beyond this many characters (sources stay in memory). */
const MAX_STORED_CHARS = 2_000_000;

export interface ResolvedLibrary {
  path: string;
  source: string;
}

export interface ResolveResponse {
  libraries: ResolvedLibrary[];
  errors: { path: string; message: string }[];
}

/** Known library sources plus the paths the server refused (pure; tested). */
export class LibraryCache {
  readonly sources = new Map<string, string>();
  /** Path → why it cannot be imported (not found or not published). */
  readonly errors = new Map<string, string>();

  constructor(stored?: Record<string, string>) {
    for (const [p, s] of Object.entries(stored ?? {}))
      if (typeof s === "string") this.sources.set(p, s);
  }

  /** Paths of `imports` that are neither known nor refused. */
  missing(imports: string[]): string[] {
    return [...new Set(imports)].filter(
      (p) => !this.sources.has(p) && !this.errors.has(p),
    );
  }

  /** Takes a resolve answer; returns whether anything new arrived. */
  add(res: ResolveResponse): boolean {
    let changed = false;
    for (const l of res.libraries) {
      if (this.sources.get(l.path) !== l.source) changed = true;
      this.sources.set(l.path, l.source);
      this.errors.delete(l.path);
    }
    for (const e of res.errors) {
      if (!this.sources.has(e.path)) this.errors.set(e.path, e.message);
    }
    return changed;
  }

  /** Forget refusals (the owner may have published the library since). */
  clearErrors(): void {
    this.errors.clear();
  }

  toJSON(): Record<string, string> {
    return Object.fromEntries(this.sources);
  }
}

const storage = (() => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
})();

function loadStored(): Record<string, string> {
  try {
    const raw = storage?.getItem(serverKey(LIBRARIES_KEY));
    const v: unknown = raw ? JSON.parse(raw) : {};
    return typeof v === "object" && v !== null && !Array.isArray(v)
      ? (v as Record<string, string>)
      : {};
  } catch {
    return {};
  }
}

let cache: LibraryCache | undefined;
const theCache = () => (cache ??= new LibraryCache(loadStored()));

const [librariesRevision, setRevision] = createSignal(0);
/** Bumped whenever the engine got new library sources. */
export { librariesRevision };

/** The engine functions this needs. */
export interface LibraryEngine {
  setPineLibraries(json: string): number;
  pineImports(source: string): PineImport[];
}

let pushed = -1;
let inflight: Promise<void> | undefined;

function push(engine: LibraryEngine) {
  const c = theCache();
  if (pushed === c.sources.size) return;
  const json = JSON.stringify(c.toJSON());
  engine.setPineLibraries(json);
  pushed = c.sources.size;
  setRevision((r) => r + 1);
  if (json.length <= MAX_STORED_CHARS) {
    try {
      storage?.setItem(serverKey(LIBRARIES_KEY), json);
    } catch {
      // full: memory only
    }
  }
}

/**
 * Makes sure the engine knows every library the `sources` import. Never
 * throws: paths that cannot be resolved stay unknown, and compiling reports
 * them on the `import` line (see `importProblem` for the server's reason).
 */
export async function ensureLibraries(
  engine: LibraryEngine,
  sources: (string | undefined)[],
): Promise<void> {
  const c = theCache();
  const paths = sources.flatMap((s) =>
    s && s.includes("import") ? engine.pineImports(s).map((i) => i.path) : [],
  );
  push(engine);
  const missing = c.missing(paths);
  if (missing.length === 0) return;
  await inflight;
  const still = c.missing(paths);
  if (still.length === 0) return push(engine);
  const run = (async () => {
    try {
      const res = await api.request<ResolveResponse>(
        "post",
        "/api/v1/libraries/resolve",
        {
          imports: still.slice(0, 32),
        },
      );
      c.add(res);
    } catch {
      // offline or signed out: try again on the next compile
    }
  })();
  inflight = run;
  await run;
  if (inflight === run) inflight = undefined;
  push(engine);
}

/** Why `path` could not be imported, as the server said (undefined = unknown). */
export const importProblem = (path: string): string | undefined =>
  theCache().errors.get(path);

/** A library was published or its visibility changed: ask again for refused paths. */
export function forgetLibraryErrors(): void {
  theCache().clearErrors();
}

/** Puts a just-published version into the cache (no round trip needed). */
export function rememberLibrary(
  engine: LibraryEngine,
  path: string,
  source: string,
): void {
  theCache().add({ libraries: [{ path, source }], errors: [] });
  push(engine);
}

/** For tests: start over. */
export function resetLibrariesForTests(): void {
  cache = new LibraryCache();
  pushed = -1;
  inflight = undefined;
}
