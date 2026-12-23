// The layout as it is stored on the server (docs/api-workspace.md "Layout"): the split and,
// for every chart, everything that belongs to it. Pure; workspaceSync.ts holds the live one.
//
// What is only about this device is not in it: the active chart, zoom and auto-scale, the
// theme, panels and tools.
import { parseScalePrefs, type ScalePrefs } from "../chart/priceScale";
import { VOLUME_UID, parseIndicator, type ChartIndicator } from "../pine/storage";
import { rewrite } from "../sync/merge";
import {
  DEFAULT_CHART,
  parseChart,
  type SavedChart,
  type VolumePref,
} from "./chartState";
import { jsonEqual } from "./json";
import {
  DEFAULT_LAYOUT,
  FIRST_CHART,
  LAYOUT_KINDS,
  MAX_CHARTS,
  layoutInfo,
  pickShown,
  type LayoutKind,
  type LayoutSync,
} from "./layout";

/** The format this app reads and writes. */
export const LAYOUT_DOC_VERSION = 1;

export interface ChartContent extends SavedChart {
  id: string;
  scale: ScalePrefs;
  indicators: ChartIndicator[];
}

/** What a layout holds, in the app's own terms. The first chart is `default`. */
export interface LayoutContent {
  kind: LayoutKind;
  shown: string[];
  sync: LayoutSync;
  charts: ChartContent[];
}

export const DEFAULT_CONTENT: Readonly<LayoutContent> = {
  kind: DEFAULT_LAYOUT.kind,
  shown: DEFAULT_LAYOUT.shown,
  sync: DEFAULT_LAYOUT.sync,
  charts: [
    {
      id: FIRST_CHART,
      ...DEFAULT_CHART,
      scale: { mode: "normal", inverted: false },
      indicators: [],
    },
  ],
};

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj =>
  typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Obj) : {};
const list = (v: unknown): unknown[] => (Array.isArray(v) ? (v as unknown[]) : []);

/** Whether this app understands the document (a newer app may have written it). */
export const layoutReadable = (doc: unknown): boolean =>
  obj(doc).version === LAYOUT_DOC_VERSION;

/** The volume columns are an entry among the indicators; without it they are removed. */
const chartDoc = (c: ChartContent) => ({
  id: c.id,
  symbol: c.symbol,
  timeframe: c.timeframe,
  look: c.look,
  compare: c.compare,
  scale: c.scale,
  indicators: [
    ...(c.volume === "removed"
      ? []
      : [{ uid: VOLUME_UID, ref: { kind: "volume" }, visible: c.volume === "shown" }]),
    ...c.indicators,
  ],
});

const layoutDoc = (l: LayoutContent) => ({
  version: LAYOUT_DOC_VERSION,
  grid: { kind: l.kind, charts: l.shown },
  sync: l.sync,
  charts: l.charts.map(chartDoc),
});

function readChart(id: string, c: Obj): ChartContent {
  const entries = list(c.indicators);
  const volume = entries.map(obj).find((e) => e.uid === VOLUME_UID);
  const pref: VolumePref = !volume
    ? "removed"
    : volume.visible === false
      ? "hidden"
      : "shown";
  const uids = new Set<string>();
  return {
    id,
    ...parseChart({ ...c, volume: pref }),
    scale: parseScalePrefs(
      JSON.stringify({ version: 1, layouts: { [id]: c.scale } }),
      id,
    ),
    indicators: entries.flatMap((e) => {
      const indicator = parseIndicator(e);
      if (!indicator || uids.has(indicator.uid)) return [];
      uids.add(indicator.uid);
      return [indicator];
    }),
  };
}

/** Reads a document; everything missing or invalid is the default. */
export function readLayout(doc: unknown): LayoutContent {
  const d = obj(doc);
  const charts: ChartContent[] = [];
  const stored = list(d.charts).map(obj);
  // `default` first, as in the app; more charts than it can show are left out.
  const first = stored.filter((c) => c.id === FIRST_CHART);
  for (const c of [...first, ...stored.filter((c) => c.id !== FIRST_CHART)]) {
    if (typeof c.id !== "string" || !c.id || charts.some((o) => o.id === c.id)) continue;
    if (charts.length < MAX_CHARTS) charts.push(readChart(c.id, c));
  }
  if (!first.length) {
    charts.unshift(DEFAULT_CONTENT.charts[0]!);
    charts.splice(MAX_CHARTS);
  }
  const grid = obj(d.grid);
  const ids = charts.map((c) => c.id);
  const wanted = list(grid.charts).filter((id): id is string => typeof id === "string");
  const info = LAYOUT_KINDS.find((k) => k.id === grid.kind);
  const { id: kind, slots } =
    info && info.slots <= ids.length ? info : layoutInfo("single");
  const sync = obj(d.sync);
  return {
    kind,
    shown: pickShown(ids, slots, wanted, []),
    sync: {
      symbol: sync.symbol === true,
      interval: sync.interval === true,
      crosshair: sync.crosshair !== false,
      time: sync.time === true,
    },
    charts,
  };
}

/** `layout` as a document. What `stored` has besides, this app does not know: it stays. */
export function writeLayout(layout: LayoutContent, stored: unknown): unknown {
  // Without `undefined` fields, as it will come back from the server.
  const doc = JSON.parse(JSON.stringify(layoutDoc(layout))) as unknown;
  if (stored === undefined) return doc;
  const read = JSON.parse(JSON.stringify(layoutDoc(readLayout(stored)))) as unknown;
  return rewrite(read, doc, stored);
}

/** Whether there is nothing in it but the symbol and the timeframe of one chart. */
export function isBareLayout(l: LayoutContent): boolean {
  const { symbol, timeframe } = l.charts[0]!;
  return jsonEqual(l, {
    ...DEFAULT_CONTENT,
    charts: [{ ...DEFAULT_CONTENT.charts[0], symbol, timeframe }],
  });
}
