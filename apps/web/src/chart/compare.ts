// "Compare or add symbol": which other symbols the chart draws as lines. The list is saved
// with the workspace; the chart engine matches the bars by time (candela_chart::compare).
import type { PriceScaleMode } from "./priceScale";

/** What a compared line is drawn against. */
export type CompareScale =
  /** The change since the first bar on screen: both lines start at the same point. */
  | "percent"
  /** Its price, on the chart's price scale. */
  | "price"
  /** Its price, in a pane of its own. */
  | "pane";

export interface CompareItem {
  symbol: string;
  /** `#RRGGBB`. */
  color: string;
  scale: CompareScale;
  visible: boolean;
}

export interface Comparison {
  items: CompareItem[];
  /** The price scale before the first percent comparison, put back after the last. */
  scaleBefore?: PriceScaleMode;
}

/** Each symbol costs requests and a live subscription, and more lines cannot be read. */
export const MAX_COMPARED = 8;

/** Readable on both themes, and none of them is the up, down or accent colour. */
export const COMPARE_COLORS = [
  "#AB47BC",
  "#00ACC1",
  "#F57C00",
  "#EC407A",
  "#9E9D24",
  "#A1887F",
  "#5C6BC0",
  "#D4A017",
] as const;

export const COMPARE_SCALES: { id: CompareScale; label: string }[] = [
  { id: "percent", label: "Percent" },
  { id: "price", label: "Price scale" },
  { id: "pane", label: "Own pane" },
];

const isScale = (v: unknown): v is CompareScale => COMPARE_SCALES.some((s) => s.id === v);

/** The first colour that is not on the chart yet. */
export function nextColor(items: readonly CompareItem[]): string {
  const used = new Set(items.map((i) => i.color.toUpperCase()));
  return (
    COMPARE_COLORS.find((c) => !used.has(c)) ??
    COMPARE_COLORS[items.length % COMPARE_COLORS.length]!
  );
}

/** Adds a symbol; the same list if it is there already or the list is full. */
export function withSymbol(
  items: readonly CompareItem[],
  symbol: string,
  scale: CompareScale,
): readonly CompareItem[] {
  if (items.length >= MAX_COMPARED || items.some((i) => i.symbol === symbol))
    return items;
  return [...items, { symbol, color: nextColor(items), scale, visible: true }];
}

const hasPercent = (items: readonly CompareItem[]) =>
  items.some((i) => i.scale === "percent");

/**
 * The list after a change, and the price scale that goes with it (undefined = leave it).
 * A percent comparison reads best on a percent scale, so the first one turns it on and the
 * last one puts back what was there, unless the user picked another scale meanwhile.
 */
export function changeComparison(
  now: Comparison,
  items: readonly CompareItem[],
  mode: PriceScaleMode,
): { next: Comparison; mode?: PriceScaleMode } {
  const list = [...items];
  const before = hasPercent(now.items);
  const after = hasPercent(list);
  if (!before && after)
    return mode === "percent"
      ? { next: { items: list } }
      : { next: { items: list, scaleBefore: mode }, mode: "percent" };
  if (before && !after)
    return {
      next: { items: list },
      mode: mode === "percent" ? now.scaleBefore : undefined,
    };
  return { next: { ...now, items: list } };
}

/** Reads what was saved; everything invalid is left out. */
export function parseComparison(v: unknown): Comparison {
  const raw = (v ?? {}) as { items?: unknown; scaleBefore?: unknown };
  let items: CompareItem[] = [];
  for (const entry of Array.isArray(raw.items) ? raw.items : []) {
    const e = (entry ?? {}) as Partial<Record<keyof CompareItem, unknown>>;
    if (typeof e.symbol !== "string" || !e.symbol) continue;
    const added = withSymbol(items, e.symbol, isScale(e.scale) ? e.scale : "percent");
    if (added === items) continue;
    items = [...added];
    const item = items[items.length - 1]!;
    if (typeof e.color === "string" && /^#[0-9a-f]{6}$/i.test(e.color))
      item.color = e.color;
    item.visible = e.visible !== false;
  }
  const s = raw.scaleBefore;
  return s === "normal" || s === "log" ? { items, scaleBefore: s } : { items };
}
