// The settings of a drawing that a template keeps and that new drawings of the kind start
// with: what the style bar shows for the kind, never its content (points, text, a
// polyline's closed shape) nor lock and visibility. Pure; the format is in
// docs/api-templates.md.
import { MAX_LEVELS } from "./levels";
import type {
  DrawingOption,
  DrawingStyle,
  FibLevel,
  KindInfo,
  LineStyle,
  PositionSettings,
} from "./types";

export interface DrawingSettings {
  /** An absent field is the kind's default; no colour follows the theme. */
  style: DrawingStyle;
  /** Long and short positions. */
  position?: PositionSettings;
}

type StyleKey = Exclude<keyof DrawingStyle, "text" | "closed">;

const KEYS: Record<DrawingOption, readonly StyleKey[]> = {
  color: ["color"],
  line: ["width", "lineStyle"],
  fill: ["fillColor"],
  extend: ["extendLeft", "extendRight"],
  levels: ["levels"],
  labels: ["hideLabels"],
  text: ["fontSize"],
  closed: [],
  position: [],
};

type Kind = Pick<KindInfo, "options" | "style">;

const styleKeys = (info: Kind): StyleKey[] => info.options.flatMap((o) => KEYS[o] ?? []);
const hasPosition = (info: Kind) => info.options.includes("position");

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);
const color = (v: unknown) =>
  typeof v === "string" && /^#[0-9a-f]{6}([0-9a-f]{2})?$/i.test(v) ? v : undefined;
const number = (v: unknown) =>
  typeof v === "number" && Number.isFinite(v) ? v : undefined;
const flag = (v: unknown) => (typeof v === "boolean" ? v : undefined);
const lineStyle = (v: unknown): LineStyle | undefined =>
  v === "solid" || v === "dashed" || v === "dotted" ? v : undefined;

function level(v: unknown): FibLevel | undefined {
  const value = isObj(v) ? number(v.value) : undefined;
  if (!isObj(v) || value === undefined) return undefined;
  const own = color(v.color);
  return { value, ...(own && { color: own }), visible: v.visible !== false };
}

function levels(v: unknown): FibLevel[] | undefined {
  if (!Array.isArray(v) || v.length > MAX_LEVELS) return undefined;
  const list = v.map(level);
  return list.every((l) => l !== undefined) ? list : undefined;
}

function position(v: unknown): PositionSettings | undefined {
  if (!isObj(v)) return undefined;
  const accountSize = number(v.accountSize);
  const risk = number(v.risk);
  if (accountSize === undefined || accountSize < 0) return undefined;
  if (risk === undefined || risk < 0) return undefined;
  if (v.riskUnit !== "percent" && v.riskUnit !== "amount") return undefined;
  return { accountSize, risk, riskUnit: v.riskUnit };
}

const READ: { [K in StyleKey]: (v: unknown) => DrawingStyle[K] } = {
  color,
  width: number,
  lineStyle,
  extendLeft: flag,
  extendRight: flag,
  fillColor: color,
  fontSize: number,
  levels,
  hideLabels: flag,
};

/**
 * The settings of a drawing, or stored ones. Fields that are broken, of a newer version or
 * of no use to the kind are left out, so they count as the default.
 */
export function readSettings(info: Kind, raw: unknown): DrawingSettings {
  const from = isObj(raw) && isObj(raw.style) ? raw.style : {};
  const style: Record<string, unknown> = {};
  for (const key of styleKeys(info)) {
    const value = READ[key](from[key]);
    if (value !== undefined) style[key] = value;
  }
  const own = hasPosition(info) && isObj(raw) ? position(raw.position) : undefined;
  return { style: style as DrawingStyle, ...(own && { position: own }) };
}

/** The merge patch that gives a drawing exactly these settings and leaves the rest. */
export function settingsPatch(
  info: Kind,
  settings: DrawingSettings,
): Record<string, unknown> {
  const style: Record<string, unknown> = {};
  // null deletes the field: the theme's colour, the kind's levels.
  for (const key of styleKeys(info))
    style[key] = settings.style[key] ?? info.style[key] ?? null;
  return { style, ...(hasPosition(info) && { position: settings.position ?? null }) };
}

/** Whether a merge patch changes something that belongs to the settings. */
export function changesSettings(info: Kind, patch: Record<string, unknown>): boolean {
  if ("position" in patch && hasPosition(info)) return true;
  const { style } = patch;
  return isObj(style) && styleKeys(info).some((key) => key in style);
}
