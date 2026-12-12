// Drawings per symbol in localStorage until the server stores them (one JSON
// object per drawing, kept as-is: the engine validates them in setDrawings).
//
// Layout of `candela.drawings.v1`:
//   { version: 1, symbols: { [symbol]: DrawingJson[] } }
// A value written by a newer app version is used read-only, never overwritten
// (same rule as the Pine store). Entries the engine skipped (e.g. a drawing
// format from a newer app) are kept in the saved list so they are not lost.
import type { DrawingJson, DrawingTool, MagnetMode } from "./types";

export const DRAWINGS_KEY = "candela.drawings.v1";
export const DRAWINGS_VERSION = 1;

/** One stored drawing: an object with a string `id`, otherwise opaque here. */
export type StoredDrawing = Record<string, unknown> & { id: string };

export interface DrawingsData {
  version: typeof DRAWINGS_VERSION;
  symbols: Record<string, StoredDrawing[]>;
}

export interface LoadedDrawings {
  data: DrawingsData;
  /** False when a newer app version wrote the value. */
  writable: boolean;
}

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

const empty = (): DrawingsData => ({ version: DRAWINGS_VERSION, symbols: {} });

function entry(v: unknown): StoredDrawing | undefined {
  return isObj(v) && typeof v.id === "string" && v.id !== ""
    ? (v as StoredDrawing)
    : undefined;
}

/** Validates any stored value; broken parts are dropped. */
export function migrateDrawings(raw: unknown): LoadedDrawings {
  if (!isObj(raw)) return { data: empty(), writable: true };
  const version =
    typeof raw.version === "number" && Number.isFinite(raw.version)
      ? raw.version
      : DRAWINGS_VERSION;
  const data = empty();
  if (isObj(raw.symbols)) {
    for (const [symbol, list] of Object.entries(raw.symbols)) {
      if (!Array.isArray(list)) continue;
      const seen = new Set<string>();
      const entries = list
        .map(entry)
        .filter((e): e is StoredDrawing => !!e && !seen.has(e.id) && !!seen.add(e.id));
      if (entries.length) data.symbols[symbol] = entries;
    }
  }
  return { data, writable: version <= DRAWINGS_VERSION };
}

export function loadDrawings(
  storage: Pick<Storage, "getItem"> | undefined,
): LoadedDrawings {
  let text: string | null = null;
  try {
    text = storage?.getItem(DRAWINGS_KEY) ?? null;
  } catch {
    // blocked storage
  }
  if (text === null) return { data: empty(), writable: true };
  try {
    return migrateDrawings(JSON.parse(text));
  } catch {
    return { data: empty(), writable: true };
  }
}

/**
 * Stores `entries` for `symbol`, re-reading the stored value first so another
 * tab's changes to other symbols survive. Returns false when the stored value
 * is read-only (newer version) or storage failed.
 */
export function saveSymbolDrawings(
  storage: Pick<Storage, "getItem" | "setItem"> | undefined,
  symbol: string,
  entries: StoredDrawing[],
): boolean {
  if (!storage) return false;
  const { data, writable } = loadDrawings(storage);
  if (!writable) return false;
  if (entries.length) data.symbols[symbol] = entries;
  else delete data.symbols[symbol];
  try {
    storage.setItem(DRAWINGS_KEY, JSON.stringify(data));
    return true;
  } catch {
    return false;
  }
}

/**
 * What to save for a symbol: the chart's drawings plus the stored entries it
 * could not load (`skippedIds`), unless the chart now has a drawing with that id.
 */
export function entriesForSave(
  current: readonly DrawingJson[],
  previous: readonly StoredDrawing[],
  skippedIds: ReadonlySet<string>,
): StoredDrawing[] {
  const ids = new Set(current.map((d) => d.id));
  const kept = previous.filter((p) => skippedIds.has(p.id) && !ids.has(p.id));
  return [...(current as unknown as StoredDrawing[]), ...kept];
}

// ---- toolbar preferences ----

export const DRAWING_PREFS_KEY = "candela.drawing-tools.v1";

export interface DrawingPrefs {
  magnet: MagnetMode;
  /** The magnet mode the toggle turns on. */
  magnetOn: Exclude<MagnetMode, "off">;
  stay: boolean;
  locked: boolean;
  hidden: boolean;
  /** Last-used tool per toolbar group. */
  last: Record<string, DrawingTool>;
}

export const defaultDrawingPrefs = (): DrawingPrefs => ({
  magnet: "off",
  magnetOn: "weak",
  stay: false,
  locked: false,
  hidden: false,
  last: {},
});

const TOOLS: readonly string[] = [
  "trend_line",
  "ray",
  "extended_line",
  "horizontal_line",
  "horizontal_ray",
  "vertical_line",
  "fib_retracement",
  "rectangle",
  "text",
  "measure",
];

export const isDrawingTool = (v: unknown): v is DrawingTool =>
  typeof v === "string" && TOOLS.includes(v);

export function parseDrawingPrefs(text: string | null): DrawingPrefs {
  const d = defaultDrawingPrefs();
  if (!text) return d;
  try {
    const v: unknown = JSON.parse(text);
    if (!isObj(v)) return d;
    const magnet = (m: unknown): m is MagnetMode =>
      m === "off" || m === "weak" || m === "strong";
    const last: Record<string, DrawingTool> = {};
    if (isObj(v.last))
      for (const [k, t] of Object.entries(v.last)) if (isDrawingTool(t)) last[k] = t;
    return {
      magnet: magnet(v.magnet) ? v.magnet : d.magnet,
      magnetOn: v.magnetOn === "strong" ? "strong" : "weak",
      stay: v.stay === true,
      locked: v.locked === true,
      hidden: v.hidden === true,
      last,
    };
  } catch {
    return d;
  }
}
