// Offline cache of the synced drawings, one localStorage key per user
// (docs/api-drawings.md "Client sync"), and the one-time import of the legacy
// store `candela.drawings.v1`, which belonged to no user.
//
// `candela.drawings.cache.v1.<userId>`, plus `@<server>` for a server other
// than the page's own origin (user ids are only unique per server):
//   { version: 1, symbols: { [symbol]: CachedSymbol } }
// A value written by a newer app version is neither used nor overwritten.
import { DRAWINGS_KEY, migrateDrawings, type StoredDrawing } from "./storage";
import { mergeMigration } from "./merge";
import { scopedKey } from "../api/serverUrl";

export const CACHE_VERSION = 1;
/** `server` is the API base ("" = same origin, which keeps the plain key). */
export const cacheKey = (userId: string, server = "") =>
  scopedKey(`candela.drawings.cache.v1.${userId}`, server);
/** Where the legacy store goes once it has been imported (backup for one release). */
export const MIGRATED_KEY = `${DRAWINGS_KEY}.migrated`;

export interface CachedSymbol {
  /** The server's version `base` belongs to (0 = never had drawings). */
  baseVersion: number;
  /** The drawings of `baseVersion` as last read from or written to the server. */
  base: StoredDrawing[];
  /** What the chart shows, plus entries the engine skipped. `local ≠ base` = unsaved. */
  local: StoredDrawing[];
  /** The server has a newer version: fetch before showing or saving. */
  stale?: boolean;
  /** Ids whose last unsaved change was an undo or redo: newer changes elsewhere win. */
  undone?: string[];
  /** Imported from the legacy store and not merged with the server yet. */
  migrate?: boolean;
  /** Imported and not saved yet: drawings the server refuses are set aside. */
  legacy?: boolean;
  /** Imported drawings the server refused; shown nowhere, never deleted. */
  rejected?: StoredDrawing[];
}

export type CacheSymbols = Record<string, CachedSymbol>;

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

function drawingList(v: unknown): StoredDrawing[] | undefined {
  if (!Array.isArray(v)) return undefined;
  const seen = new Set<string>();
  return v.filter(
    (d): d is StoredDrawing =>
      isObj(d) &&
      typeof d.id === "string" &&
      d.id !== "" &&
      !seen.has(d.id) &&
      !!seen.add(d.id),
  );
}

/** Validates a stored cache; broken symbols are dropped. `undefined` = newer version. */
export function parseCache(raw: unknown): CacheSymbols | undefined {
  if (!isObj(raw)) return {};
  if (typeof raw.version === "number" && raw.version > CACHE_VERSION) return undefined;
  const out: CacheSymbols = {};
  if (!isObj(raw.symbols)) return out;
  for (const [symbol, v] of Object.entries(raw.symbols)) {
    if (!isObj(v)) continue;
    const base = drawingList(v.base);
    const local = drawingList(v.local);
    const version = v.baseVersion;
    if (!base || !local || typeof version !== "number" || !Number.isSafeInteger(version))
      continue;
    const entry: CachedSymbol = { baseVersion: Math.max(0, version), base, local };
    if (v.stale === true) entry.stale = true;
    if (v.migrate === true) entry.migrate = true;
    if (v.legacy === true) entry.legacy = true;
    const undone = Array.isArray(v.undone)
      ? v.undone.filter((id): id is string => typeof id === "string")
      : [];
    if (undone.length) entry.undone = undone;
    const rejected = drawingList(v.rejected);
    if (rejected?.length) entry.rejected = rejected;
    out[symbol] = entry;
  }
  return out;
}

/** The cache of one user, read and written through localStorage. */
export class DrawingsCache {
  /** False when a newer app version owns the key: keep everything in memory. */
  readonly writable: boolean;
  private memory: CacheSymbols;

  constructor(
    private readonly storage: Store | undefined,
    readonly userId: string,
    /** The API base the user belongs to ("" = same origin). */
    readonly server = "",
  ) {
    const read = this.read();
    this.writable = read !== undefined;
    this.memory = read ?? {};
  }

  private read(): CacheSymbols | undefined {
    let text: string | null = null;
    try {
      text = this.storage?.getItem(cacheKey(this.userId, this.server)) ?? null;
    } catch {
      return {};
    }
    if (text === null) return {};
    try {
      return parseCache(JSON.parse(text));
    } catch {
      return {};
    }
  }

  /** Every cached symbol (re-read, so other tabs' writes are seen). */
  load(): CacheSymbols {
    if (this.writable) this.memory = this.read() ?? this.memory;
    return structuredClone(this.memory);
  }

  get(symbol: string): CachedSymbol | undefined {
    const e = this.load()[symbol];
    return e;
  }

  /** Stores one symbol (`undefined` removes it), keeping other symbols as stored. */
  set(symbol: string, entry: CachedSymbol | undefined): void {
    const all = this.writable ? (this.read() ?? this.memory) : this.memory;
    if (entry) all[symbol] = structuredClone(entry);
    else delete all[symbol];
    this.memory = all;
    if (!this.writable || !this.storage) return;
    try {
      this.storage.setItem(
        cacheKey(this.userId, this.server),
        JSON.stringify({ version: CACHE_VERSION, symbols: all }),
      );
    } catch {
      // Quota or blocked storage: the server copy is what counts.
    }
  }
}

/**
 * Imports the legacy store into `cache` once (docs/api-drawings.md "First sync"):
 * only a version-1 value that has not been imported yet. Each non-empty symbol
 * becomes an unsaved entry based on version 0 that the sync merges with the
 * server's drawings (`migrate`). The key is then renamed to `MIGRATED_KEY` so
 * no other account imports it. Returns the imported symbols.
 */
export function importLegacyDrawings(
  storage: Store | undefined,
  cache: DrawingsCache,
  newId: () => string,
): string[] {
  if (!storage || !cache.writable) return [];
  let text: string | null;
  try {
    text = storage.getItem(DRAWINGS_KEY);
  } catch {
    return [];
  }
  if (text === null) return [];
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    raw = null;
  }
  const { data, writable } = migrateDrawings(raw);
  // A newer app version wrote it: read-only, left untouched.
  if (!writable) return [];
  const imported: string[] = [];
  for (const [symbol, list] of Object.entries(data.symbols)) {
    if (!list.length) continue;
    const existing = cache.get(symbol);
    if (existing) {
      // This user already synced the symbol here: add what is missing.
      cache.set(symbol, {
        ...existing,
        local: mergeMigration(list, existing.local, newId),
      });
    } else {
      cache.set(symbol, {
        baseVersion: 0,
        base: [],
        local: list,
        migrate: true,
        legacy: true,
      });
    }
    imported.push(symbol);
  }
  try {
    storage.setItem(MIGRATED_KEY, text);
    storage.removeItem(DRAWINGS_KEY);
  } catch {
    // Could not rename: importing again later merges by id, so nothing doubles.
  }
  return imported;
}
