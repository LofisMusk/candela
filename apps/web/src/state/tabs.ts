// The tabs of a window in the desktop layout: each one shows a layout document of the
// account (docs/api-workspace.md), which tab is in front and in which order they stand.
// Pure; tabsStore.ts holds the live ones. docs/architecture.md "Desktop apps".
import { DEFAULT_LAYOUT, FIRST_CHART } from "./layout";
import type { LayoutContent } from "./layoutDoc";

export interface Tab {
  /** The layout document's id. */
  id: string;
  name: string;
}

export interface Tabs {
  tabs: readonly Tab[];
  /** The id of the tab in front. */
  active: string;
}

/** Per window in `sessionStorage`; the last saved ones in `localStorage` start new windows. */
export const TABS_KEY = "candela.tabs.v1";
export const TABS_VERSION = 1;
/** The layout every app shows; it cannot be deleted. */
export const DEFAULT_LAYOUT_ID = "default";
/** The server's limit, deleted documents not counted. */
export const MAX_LAYOUTS = 50;
export const MAX_NAME = 100;

export const ONE_TAB: Readonly<Tabs> = {
  tabs: [{ id: DEFAULT_LAYOUT_ID, name: "Default" }],
  active: DEFAULT_LAYOUT_ID,
};

const ID = /^[A-Za-z0-9_-]{1,64}$/;
export const validLayoutId = (id: unknown): id is string =>
  typeof id === "string" && ID.test(id);

/** A name as the server keeps it: trimmed, at most 100 characters, never empty. */
export function cleanName(name: string): string | undefined {
  const n = name.replace(/\s+/g, " ").trim().slice(0, MAX_NAME).trim();
  return n || undefined;
}

export function parseTabs(raw: string | null | undefined): Tabs | undefined {
  try {
    const v = (raw ? JSON.parse(raw) : undefined) as
      { version?: unknown; tabs?: unknown; active?: unknown } | undefined;
    if (!v || v.version !== TABS_VERSION || !Array.isArray(v.tabs)) return undefined;
    const tabs: Tab[] = [];
    for (const t of v.tabs as unknown[]) {
      const { id, name } = (t ?? {}) as { id?: unknown; name?: unknown };
      if (!validLayoutId(id) || tabs.some((o) => o.id === id)) continue;
      tabs.push({ id, name: (typeof name === "string" && cleanName(name)) || "Layout" });
    }
    if (!tabs.length) return undefined;
    const active = tabs.some((t) => t.id === v.active)
      ? (v.active as string)
      : tabs[0]!.id;
    return { tabs, active };
  } catch {
    return undefined;
  }
}

export const serializeTabs = (t: Tabs): string =>
  JSON.stringify({ version: TABS_VERSION, tabs: t.tabs, active: t.active });

/**
 * The tabs a window starts with: one layout asked for in its address (a tab dragged out
 * of another window), else what this window had before a reload, else the tabs last saved
 * on this device, else the default layout.
 */
export function initialTabs(from: {
  url?: string | null;
  session?: Tabs;
  last?: Tabs;
}): Tabs {
  if (validLayoutId(from.url)) {
    const known = [...(from.session?.tabs ?? []), ...(from.last?.tabs ?? [])].find(
      (t) => t.id === from.url,
    );
    return { tabs: [known ?? { id: from.url, name: "Layout" }], active: from.url };
  }
  return from.session ?? from.last ?? ONE_TAB;
}

/** Puts `tab` in front, after the one in front when it was not open. */
export function openTab(t: Tabs, tab: Tab): Tabs {
  if (t.tabs.some((o) => o.id === tab.id)) return { ...t, active: tab.id };
  const at = t.tabs.findIndex((o) => o.id === t.active) + 1;
  return { tabs: [...t.tabs.slice(0, at), tab, ...t.tabs.slice(at)], active: tab.id };
}

/** The last tab stays. The one on the right comes to the front, or the one on the left. */
export function closeTab(t: Tabs, id: string): Tabs {
  const at = t.tabs.findIndex((o) => o.id === id);
  if (at < 0 || t.tabs.length < 2) return t;
  const tabs = t.tabs.filter((o) => o.id !== id);
  if (t.active !== id) return { tabs, active: t.active };
  return { tabs, active: (tabs[at] ?? tabs[at - 1])!.id };
}

export const selectTab = (t: Tabs, id: string): Tabs =>
  t.tabs.some((o) => o.id === id) ? { ...t, active: id } : t;

/** Moves a tab so that it stands at `index` of the list without it. */
export function moveTab(t: Tabs, id: string, index: number): Tabs {
  const tab = t.tabs.find((o) => o.id === id);
  if (!tab) return t;
  const rest = t.tabs.filter((o) => o !== tab);
  const at = Math.max(0, Math.min(rest.length, Math.round(index)));
  const tabs = [...rest.slice(0, at), tab, ...rest.slice(at)];
  return tabs.every((o, i) => o === t.tabs[i]) ? t : { ...t, tabs };
}

export function renameTab(t: Tabs, id: string, name: string): Tabs {
  const n = cleanName(name);
  if (!n || !t.tabs.some((o) => o.id === id && o.name !== n)) return t;
  return { ...t, tabs: t.tabs.map((o) => (o.id === id ? { ...o, name: n } : o)) };
}

export interface StoredLayoutInfo {
  id: string;
  name: string;
  deleted: boolean;
  /** For `If-Match` when renaming or deleting. */
  version?: number;
}

/**
 * Follows the account's list: names changed elsewhere, layouts deleted elsewhere close
 * (the default one never is). With nothing left, the default layout opens.
 */
export function followLayouts(t: Tabs, layouts: readonly StoredLayoutInfo[]): Tabs {
  const byId = new Map(layouts.map((l) => [l.id, l]));
  const tabs = t.tabs.flatMap((tab) => {
    const l = byId.get(tab.id);
    if (!l || l.deleted) return tab.id === DEFAULT_LAYOUT_ID ? [tab] : [];
    return [l.name === tab.name ? tab : { ...tab, name: l.name }];
  });
  if (!tabs.length) return ONE_TAB;
  const kept = new Set(tabs.map((o) => o.id));
  let active = t.active;
  if (!kept.has(active)) {
    // As when the tab is closed: the next one on the right, or on the left.
    const at = t.tabs.findIndex((o) => o.id === t.active);
    const right = t.tabs.slice(at + 1).find((o) => kept.has(o.id));
    const left = [...t.tabs.slice(0, Math.max(at, 0))]
      .reverse()
      .find((o) => kept.has(o.id));
    active = (right ?? left ?? tabs[0]!).id;
  }
  const same =
    tabs.length === t.tabs.length &&
    tabs.every((o, i) => o === t.tabs[i]) &&
    active === t.active;
  return same ? t : { tabs, active };
}

/** Layouts of the account that are not open in this window, newest name last as listed. */
export const otherLayouts = (t: Tabs, layouts: readonly StoredLayoutInfo[]) =>
  layouts.filter((l) => !l.deleted && !t.tabs.some((o) => o.id === l.id));

/** "Layout 2", "Layout 3", …: the first that no layout of the account is called. */
export function newLayoutName(names: readonly string[]): string {
  const taken = new Set(names.map((n) => n.toLowerCase()));
  for (let n = 2; ; n++) if (!taken.has(`layout ${n}`)) return `Layout ${n}`;
}

/** What a new tab shows: one chart with the symbol and interval of the chart in front. */
export function newTabContent(from: LayoutContent, activeChart: string): LayoutContent {
  const source = from.charts.find((c) => c.id === activeChart) ?? from.charts[0];
  if (!source) return from;
  return {
    kind: DEFAULT_LAYOUT.kind,
    shown: [FIRST_CHART],
    sync: { ...DEFAULT_LAYOUT.sync },
    charts: [
      {
        id: FIRST_CHART,
        symbol: source.symbol,
        timeframe: source.timeframe,
        look: source.look,
        volume: source.volume,
        compare: { items: [] },
        scale: { mode: "normal", inverted: false },
        indicators: [],
      },
    ],
  };
}

/** Where a dragged tab goes in the strip: the number of tabs whose middle is left of `x`. */
export const dropIndex = (middles: readonly number[], x: number): number =>
  middles.filter((m) => m < x).length;

export interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** A tab let go this far below or above the strip, or outside the window, leaves it. */
export const DETACH_DISTANCE = 60;

export function leavesWindow(
  point: { x: number; y: number },
  strip: Box,
  view: { width: number; height: number },
): boolean {
  const outside =
    point.x < 0 || point.y < 0 || point.x > view.width || point.y > view.height;
  return (
    outside ||
    point.y > strip.bottom + DETACH_DISTANCE ||
    point.y < strip.top - DETACH_DISTANCE
  );
}
