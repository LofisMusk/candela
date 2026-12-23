// How the chart looks: its type, the settings of the types that have some, and the
// colours the user changed. Kept in the workspace (state/workspace.ts); the chart engine
// draws it. Contract: crates/AGENTS.md, "TypeScript contract: chart type and appearance".
import type { IconName } from "../ui/Icon";

export type ChartTypeId =
  | "candles"
  | "hollowCandles"
  | "bars"
  | "line"
  | "lineMarkers"
  | "stepLine"
  | "area"
  | "baseline"
  | "highLow"
  | "columns"
  | "heikinAshi"
  | "renko"
  | "lineBreak"
  | "kagi"
  | "pointFigure";

export interface ChartTypeInfo {
  id: ChartTypeId;
  label: string;
  icon: IconName;
}

/** The list, in groups. */
export const CHART_TYPE_GROUPS: readonly (readonly ChartTypeInfo[])[] = [
  [
    { id: "candles", label: "Candles", icon: "candles" },
    { id: "hollowCandles", label: "Hollow candles", icon: "ct-hollow" },
    { id: "bars", label: "Bars", icon: "ct-bars" },
    { id: "highLow", label: "High-low", icon: "ct-high-low" },
    { id: "columns", label: "Columns", icon: "ct-columns" },
  ],
  [
    { id: "line", label: "Line", icon: "ct-line" },
    { id: "lineMarkers", label: "Line with markers", icon: "ct-markers" },
    { id: "stepLine", label: "Step line", icon: "ct-step" },
    { id: "area", label: "Area", icon: "ct-area" },
    { id: "baseline", label: "Baseline", icon: "ct-baseline" },
  ],
  [
    { id: "heikinAshi", label: "Heikin Ashi", icon: "ct-heikin" },
    { id: "renko", label: "Renko", icon: "ct-renko" },
    { id: "lineBreak", label: "Line break", icon: "ct-break" },
    { id: "kagi", label: "Kagi", icon: "ct-kagi" },
    { id: "pointFigure", label: "Point & figure", icon: "ct-pnf" },
  ],
];

export const CHART_TYPES: readonly ChartTypeInfo[] = CHART_TYPE_GROUPS.flat();

export const chartTypeInfo = (id: ChartTypeId): ChartTypeInfo =>
  CHART_TYPES.find((t) => t.id === id) ?? CHART_TYPES[0]!;

const TIMELESS: readonly ChartTypeId[] = ["renko", "lineBreak", "kagi", "pointFigure"];

/** Whether each bar stands for a fixed stretch of time (not so for Renko and the like). */
export const hasTimeAxis = (type: ChartTypeId) => !TIMELESS.includes(type);

/** A box or reversal size: the ATR over `length` bars, or a price distance. */
export type BoxSize = { kind: "atr"; length: number } | { kind: "fixed"; value: number };

/** The settings of every type that has some; each type keeps its own. */
export interface TypeSettings {
  baseline: { level: number };
  renko: { size: BoxSize; wicks: boolean };
  lineBreak: { lines: number };
  kagi: { reversal: BoxSize };
  pointFigure: { size: BoxSize; reversal: number };
}

export const COLOR_KEYS = [
  "background",
  "gridColor",
  "crosshairColor",
  "scaleTextColor",
  "bodyUp",
  "bodyDown",
  "wickUp",
  "wickDown",
  "borderUp",
  "borderDown",
] as const;
export type ColorKey = (typeof COLOR_KEYS)[number];

/** `#RRGGBB` per colour; an absent colour follows the theme. */
export type Appearance = {
  grid: boolean;
  body: boolean;
  wick: boolean;
  border: boolean;
} & Partial<Record<ColorKey, string>>;

/** What each colour is in a theme (`appearanceColors` of the engine). */
export type AppearanceColors = Record<ColorKey, string>;

export interface ChartLook {
  type: ChartTypeId;
  types: TypeSettings;
  appearance: Appearance;
}

const ATR: BoxSize = { kind: "atr", length: 14 };

export const DEFAULT_TYPES: TypeSettings = {
  baseline: { level: 50 },
  renko: { size: ATR, wicks: true },
  lineBreak: { lines: 3 },
  kagi: { reversal: ATR },
  pointFigure: { size: ATR, reversal: 3 },
};

export const DEFAULT_APPEARANCE: Appearance = {
  grid: true,
  body: true,
  wick: true,
  border: true,
};

export const DEFAULT_LOOK: ChartLook = {
  type: "candles",
  types: DEFAULT_TYPES,
  appearance: DEFAULT_APPEARANCE,
};

/** Longest ATR, most lines and most reversal boxes (the engine's limit). */
export const MAX_COUNT = 500;

export const isCount = (v: unknown): v is number =>
  typeof v === "number" && Number.isInteger(v) && v >= 1 && v <= MAX_COUNT;
export const isSize = (v: unknown): v is number =>
  typeof v === "number" && Number.isFinite(v) && v > 0;
export const isLevel = (v: unknown): v is number =>
  typeof v === "number" && v >= 0 && v <= 100;

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields =>
  typeof v === "object" && v !== null ? (v as Fields) : {};

function parseBox(v: unknown, fallback: BoxSize): BoxSize {
  const b = fields(v);
  if (b.kind === "atr" && isCount(b.length)) return { kind: "atr", length: b.length };
  if (b.kind === "fixed" && isSize(b.value)) return { kind: "fixed", value: b.value };
  return fallback;
}

/** Reads a saved look; every value that is missing or invalid is the default. */
export function parseLook(v: unknown): ChartLook {
  const look = fields(v);
  const t = fields(look.types);
  const [baseline, renko, lineBreak, kagi, pnf] = [
    fields(t.baseline),
    fields(t.renko),
    fields(t.lineBreak),
    fields(t.kagi),
    fields(t.pointFigure),
  ];
  const d = DEFAULT_TYPES;
  const a = fields(look.appearance);
  const on = (key: "grid" | "body" | "wick" | "border") => a[key] !== false;
  const appearance: Appearance = {
    grid: on("grid"),
    body: on("body"),
    wick: on("wick"),
    border: on("border"),
  };
  for (const key of COLOR_KEYS) {
    const c = a[key];
    if (typeof c === "string" && /^#[0-9a-f]{6}$/i.test(c)) appearance[key] = c;
  }
  return {
    type: CHART_TYPES.find((i) => i.id === look.type)?.id ?? DEFAULT_LOOK.type,
    types: {
      baseline: {
        level: isLevel(baseline.level) ? baseline.level : d.baseline.level,
      },
      renko: { size: parseBox(renko.size, d.renko.size), wicks: renko.wicks !== false },
      lineBreak: {
        lines: isCount(lineBreak.lines) ? lineBreak.lines : d.lineBreak.lines,
      },
      kagi: { reversal: parseBox(kagi.reversal, d.kagi.reversal) },
      pointFigure: {
        size: parseBox(pnf.size, d.pointFigure.size),
        reversal: isCount(pnf.reversal) ? pnf.reversal : d.pointFigure.reversal,
      },
    },
    appearance,
  };
}

/** The engine's `ChartTypeJson`: the type with its own settings. */
export function chartTypeJson({ type, types }: ChartLook): string {
  const settings = type in types ? types[type as keyof TypeSettings] : {};
  return JSON.stringify({ type, ...settings });
}

/** Text after the symbol in the status line for types that do not show the real bars. */
export function chartTypeSuffix(type: ChartTypeId): string {
  const other = CHART_TYPE_GROUPS[2]!.some((t) => t.id === type);
  return other ? ` · ${chartTypeInfo(type).label}` : "";
}

/** A round box size (1, 2 or 5 times a power of ten) near half a percent of `price`. */
export function suggestedBoxSize(price: number | undefined): number {
  if (!isSize(price)) return 1;
  const target = price * 0.005;
  const exponent = Math.floor(Math.log10(target));
  const digit = target / 10 ** exponent;
  const round = digit < 1.5 ? 1 : digit < 3.5 ? 2 : digit < 7.5 ? 5 : 10;
  // Through a string: 2 * 10 ** -3 is not exactly 0.002.
  return Number(`${round}e${exponent}`);
}
