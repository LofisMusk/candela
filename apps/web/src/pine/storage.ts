// User Pine scripts and the chart's indicators, in localStorage for M1 (owner
// decision: no server API yet). One versioned key; everything read back is
// validated, so a hand-edited or half-written value never breaks the app.
//
// Layout of `candela.pine.v1`:
//   { version: 1, scripts: UserScript[], charts: { [chart id]: ChartIndicator[] } }
// Built-ins are stored by id (they pick up library fixes); user scripts on the
// chart keep a copy of their source so deleting or editing the script never
// breaks a chart until "Update on chart" is pressed.
import type { PineValue } from "./types";

export const PINE_STORAGE_KEY = "candela.pine.v1";
export const PINE_STORAGE_VERSION = 1;

/**
 * Stands for the volume columns wherever an indicator uid is expected (status line
 * buttons, menu, object list): they are drawn by the chart itself, not by a script.
 */
export const VOLUME_UID = "$volume";

export interface UserScript {
  id: string;
  name: string;
  source: string;
  /** UTC ms. */
  created: number;
  updated: number;
}

/** The published script an indicator was added from, at the version of its source. */
export interface CommunityRef {
  id: string;
  version: number;
  title: string;
  /** Username. */
  author: string;
}

export type IndicatorRef =
  | { kind: "builtin"; id: string }
  /**
   * `scriptId` links it to a user script for "Update on chart", `community` to a
   * published one (offers newer versions). Either way `source` is its own copy.
   */
  | { kind: "script"; scriptId?: string; community?: CommunityRef; source: string };

export interface ChartIndicator {
  /** Stable id of this indicator on the chart (engine ids change per mount). */
  uid: string;
  ref: IndicatorRef;
  /** Input overrides keyed by input id; anything missing uses the default. */
  inputs: Record<string, PineValue>;
  visible: boolean;
}

export interface PineData {
  version: typeof PINE_STORAGE_VERSION;
  scripts: UserScript[];
  charts: Record<string, ChartIndicator[]>;
}

export const emptyPineData = (): PineData => ({
  version: PINE_STORAGE_VERSION,
  scripts: [],
  charts: {},
});

export interface Loaded {
  data: PineData;
  /** False when a newer app version wrote the value: keep it, don't overwrite. */
  writable: boolean;
}

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown): v is string => typeof v === "string";
const num = (v: unknown, fallback: number) =>
  typeof v === "number" && Number.isFinite(v) ? v : fallback;

const isPineValue = (v: unknown): v is PineValue =>
  v === null ||
  typeof v === "boolean" ||
  typeof v === "string" ||
  (typeof v === "number" && Number.isFinite(v));

function script(v: unknown): UserScript | undefined {
  if (!isObj(v) || !str(v.id) || !v.id || !str(v.source)) return undefined;
  const created = num(v.created, 0);
  return {
    id: v.id,
    name: str(v.name) && v.name.trim() ? v.name : "Untitled script",
    source: v.source,
    created,
    updated: num(v.updated, created),
  };
}

function communityRef(v: unknown): CommunityRef | undefined {
  if (!isObj(v) || !str(v.id) || !v.id || !Number.isInteger(v.version)) return undefined;
  return {
    id: v.id,
    version: v.version as number,
    title: str(v.title) ? v.title : "",
    author: str(v.author) ? v.author : "",
  };
}

function ref(v: unknown): IndicatorRef | undefined {
  if (!isObj(v)) return undefined;
  if (v.kind === "builtin" && str(v.id) && v.id) return { kind: "builtin", id: v.id };
  if (v.kind === "script" && str(v.source)) {
    const community = communityRef(v.community);
    return {
      kind: "script",
      ...(str(v.scriptId) ? { scriptId: v.scriptId } : {}),
      ...(community ? { community } : {}),
      source: v.source,
    };
  }
  return undefined;
}

/** A stored chart indicator; `undefined` when it is not one. */
export function parseIndicator(v: unknown): ChartIndicator | undefined {
  if (!isObj(v) || !str(v.uid) || !v.uid) return undefined;
  const r = ref(v.ref);
  if (!r) return undefined;
  const inputs: Record<string, PineValue> = {};
  if (isObj(v.inputs)) {
    for (const [k, x] of Object.entries(v.inputs)) {
      if (/^\d+$/.test(k) && isPineValue(x)) inputs[k] = x;
    }
  }
  return { uid: v.uid, ref: r, inputs, visible: v.visible !== false };
}

function uniqueBy<T>(items: T[], key: (t: T) => string): T[] {
  const seen = new Set<string>();
  return items.filter((t) => {
    const k = key(t);
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}

/**
 * Brings any stored value up to the current layout. Unknown or broken parts are
 * dropped; a value from a newer version is used as far as it validates but is
 * marked read-only so an older tab never clobbers it.
 */
export function migrate(raw: unknown): Loaded {
  if (!isObj(raw)) return { data: emptyPineData(), writable: true };
  const version = num(raw.version, PINE_STORAGE_VERSION);
  // Future versions add a step here that rewrites the older layout first.
  const charts: Record<string, unknown> = isObj(raw.charts) ? raw.charts : {};
  const data: PineData = {
    version: PINE_STORAGE_VERSION,
    scripts: uniqueBy(
      (Array.isArray(raw.scripts) ? raw.scripts : [])
        .map(script)
        .filter((s): s is UserScript => !!s),
      (s) => s.id,
    ),
    charts: {},
  };
  for (const [ws, list] of Object.entries(charts)) {
    if (!Array.isArray(list)) continue;
    data.charts[ws] = uniqueBy(
      list.map(parseIndicator).filter((i): i is ChartIndicator => !!i),
      (i) => i.uid,
    );
  }
  return { data, writable: version <= PINE_STORAGE_VERSION };
}

/** Reads the stored value. */
export function loadPineData(storage: Pick<Storage, "getItem"> | undefined): Loaded {
  let text: string | null = null;
  try {
    text = storage?.getItem(PINE_STORAGE_KEY) ?? null;
  } catch {
    // Blocked storage: work in memory.
  }
  if (text === null) return { data: emptyPineData(), writable: true };
  try {
    return migrate(JSON.parse(text));
  } catch {
    return { data: emptyPineData(), writable: true }; // corrupt: start over
  }
}

/** Writes the value; false when storage is unavailable or full. */
export function savePineData(
  storage: Pick<Storage, "setItem"> | undefined,
  data: PineData,
): boolean {
  if (!storage) return false;
  try {
    storage.setItem(PINE_STORAGE_KEY, JSON.stringify(data));
    return true;
  } catch {
    return false;
  }
}

/** A short random id (scripts, chart indicators). */
export function newId(): string {
  return (
    globalThis.crypto?.randomUUID?.() ??
    `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`
  );
}
