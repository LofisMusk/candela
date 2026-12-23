// Which charts are on screen: the split, the charts in it, the active one and what they
// keep in sync. Pure; the live state is in chartList.ts.
//
// Layout of `candela.layouts.v1`:
//   { version: 1, kind, active, shown: [chart id], sync, charts: [{ id, ...SavedChart }] }
// The first chart (`default`) is not in `charts`: it stays in `candela.workspace.v1`, where
// it was before there were layouts. So an older version of the app still finds it, and
// nothing is saved twice. Charts that a smaller split hides stay in `charts`.
import { parseChart, type SavedChart } from "./chartState";

export const LAYOUTS_KEY = "candela.layouts.v1";
export const LAYOUTS_VERSION = 1;
/** The first chart: its indicators and price scale were always saved under this id. */
export const FIRST_CHART = "default";
export const MAX_CHARTS = 4;

export const LAYOUT_KINDS = [
  { id: "single", label: "One chart", icon: "layout-1", slots: 1 },
  { id: "columns", label: "Two charts side by side", icon: "layout-2v", slots: 2 },
  { id: "rows", label: "Two charts stacked", icon: "layout-2h", slots: 2 },
  { id: "three", label: "Three charts", icon: "layout-3", slots: 3 },
  { id: "four", label: "Four charts", icon: "layout-4", slots: 4 },
] as const;
export type LayoutKind = (typeof LAYOUT_KINDS)[number]["id"];

export const layoutInfo = (kind: LayoutKind) => LAYOUT_KINDS.find((k) => k.id === kind)!;

/** What the charts share. */
export interface LayoutSync {
  symbol: boolean;
  interval: boolean;
  crosshair: boolean;
  /** Moving one chart moves the others (chart/viewLink.ts). */
  time: boolean;
}

export interface SavedLayout {
  kind: LayoutKind;
  /** Chart ids. */
  active: string;
  shown: string[];
  sync: LayoutSync;
  /** Every chart but the first. */
  charts: ({ id: string } & SavedChart)[];
}

export const DEFAULT_LAYOUT: Readonly<SavedLayout> = {
  kind: "single",
  active: FIRST_CHART,
  shown: [FIRST_CHART],
  sync: { symbol: false, interval: false, crosshair: true, time: false },
  charts: [],
};

/**
 * The charts for `slots` places, in the order of `all`: those in `first` (as far as they
 * fit), then those already shown, then the others.
 */
export function pickShown(
  all: readonly string[],
  slots: number,
  first: readonly string[],
  shown: readonly string[],
): string[] {
  const picked = new Set(
    [...new Set([...first, ...shown, ...all])]
      .filter((id) => all.includes(id))
      .slice(0, slots),
  );
  return all.filter((id) => picked.has(id));
}

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * Reads the stored value; anything unusable is one chart. `writable` is false when a newer
 * version of the app wrote it: it is kept, not overwritten.
 */
export function parseLayout(raw: string | null | undefined): {
  layout: SavedLayout;
  writable: boolean;
} {
  const fallback = { layout: DEFAULT_LAYOUT, writable: true };
  let v: unknown;
  try {
    v = raw ? JSON.parse(raw) : undefined;
  } catch {
    return fallback;
  }
  if (!isObj(v)) return fallback;
  if (typeof v.version === "number" && v.version > LAYOUTS_VERSION)
    return { layout: DEFAULT_LAYOUT, writable: false };
  if (v.version !== LAYOUTS_VERSION) return fallback;

  const charts: SavedLayout["charts"] = [];
  for (const c of Array.isArray(v.charts) ? (v.charts as unknown[]) : []) {
    if (!isObj(c) || typeof c.id !== "string" || !c.id || c.id === FIRST_CHART) continue;
    if (charts.length + 1 >= MAX_CHARTS || charts.some((o) => o.id === c.id)) continue;
    charts.push({ id: c.id, ...parseChart(c) });
  }
  const all = [FIRST_CHART, ...charts.map((c) => c.id)];
  const info = LAYOUT_KINDS.find((k) => k.id === v.kind);
  // Charts are missing: better one chart than an empty place.
  const { id: kind, slots } =
    info && info.slots <= all.length ? info : layoutInfo("single");
  const active = all.find((id) => id === v.active) ?? FIRST_CHART;
  const shown = Array.isArray(v.shown) ? (v.shown as unknown[]) : [];
  const sync = isObj(v.sync) ? v.sync : {};
  return {
    layout: {
      kind,
      active,
      shown: pickShown(
        all,
        slots,
        [active],
        shown.filter((id): id is string => typeof id === "string"),
      ),
      sync: {
        symbol: sync.symbol === true,
        interval: sync.interval === true,
        crosshair: sync.crosshair !== false,
        time: sync.time === true,
      },
      charts,
    },
    writable: true,
  };
}

export const serializeLayout = (layout: SavedLayout): string =>
  JSON.stringify({ version: LAYOUTS_VERSION, ...layout });
