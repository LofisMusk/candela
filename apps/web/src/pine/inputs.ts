// Conversions between Pine inputs (`PineInput`, values as the engine sees them)
// and the indicator settings form (text fields, colour pickers, selects).
// Kept free of the DOM so it is unit-tested.
import type { PineInput, PineValue } from "./types";

/** Values a `source` input can take (Pine's built-in series). */
export const SOURCES = [
  "open",
  "high",
  "low",
  "close",
  "hl2",
  "hlc3",
  "ohlc4",
  "hlcc4",
] as const;

/** Choices for a `timeframe` input without options; "" = the chart's timeframe. */
export const TIMEFRAME_CHOICES = [
  "",
  "1",
  "5",
  "15",
  "30",
  "60",
  "120",
  "240",
  "1D",
  "1W",
  "1M",
] as const;

export type FieldResult = { ok: true; value: PineValue } | { ok: false; error: string };

/** Parses a number field for an `int` or `float` input, checking min/max. */
export function parseNumberField(text: string, input: PineInput): FieldResult {
  const t = text.trim().replace(",", ".");
  if (t === "") return { ok: false, error: "Enter a number" };
  if (!/^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(t))
    return { ok: false, error: "Not a number" };
  const n = Number(t);
  if (!Number.isFinite(n)) return { ok: false, error: "Not a number" };
  if (input.kind === "int" && !Number.isInteger(n))
    return { ok: false, error: "Whole number" };
  if (input.min != null && n < input.min)
    return { ok: false, error: `Minimum ${input.min}` };
  if (input.max != null && n > input.max)
    return { ok: false, error: `Maximum ${input.max}` };
  return { ok: true, value: n };
}

/** `#RRGGBB` or `#RRGGBBAA` → picker colour (`#rrggbb`) and opacity 0–100. */
export function splitColor(value: PineValue): { rgb: string; opacity: number } {
  const m =
    typeof value === "string" ? /^#([0-9a-f]{6})([0-9a-f]{2})?$/i.exec(value) : null;
  if (!m) return { rgb: "#000000", opacity: 100 };
  const alpha = m[2] === undefined ? 255 : parseInt(m[2], 16);
  return { rgb: `#${m[1]!.toLowerCase()}`, opacity: Math.round((alpha / 255) * 100) };
}

/** Picker colour + opacity 0–100 → the engine's `#RRGGBBAA`. */
export function joinColor(rgb: string, opacity: number): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(rgb.trim());
  const hex = m ? m[1]!.toUpperCase() : "000000";
  const a = Math.round((Math.min(100, Math.max(0, opacity)) / 100) * 255);
  return `#${hex}${a.toString(16).padStart(2, "0").toUpperCase()}`;
}

const normalize = (input: PineInput, v: PineValue): PineValue => {
  if (input.kind === "color" && typeof v === "string") {
    const { rgb, opacity } = splitColor(v);
    return joinColor(rgb, opacity);
  }
  return v;
};

/** Whether two values of `input` are the same (colours compared as #RRGGBBAA). */
export function sameValue(input: PineInput, a: PineValue, b: PineValue): boolean {
  return normalize(input, a) === normalize(input, b);
}

/** The value in effect: the override if there is one, else the default. */
export function effectiveValue(
  input: PineInput,
  overrides: Record<string, PineValue>,
): PineValue {
  const key = String(input.id);
  return key in overrides ? overrides[key]! : input.defval;
}

/**
 * Overrides to store for the form's values: only inputs that differ from their
 * default, so later changes to a built-in's defaults still reach the chart.
 */
export function overridesFrom(
  inputs: PineInput[],
  values: Record<string, PineValue>,
): Record<string, PineValue> {
  const out: Record<string, PineValue> = {};
  for (const input of inputs) {
    const key = String(input.id);
    if (!(key in values)) continue;
    const v = values[key]!;
    if (!sameValue(input, v, input.defval)) out[key] = normalize(input, v);
  }
  return out;
}

/** Drops overrides for inputs the script no longer has or that no longer fit. */
export function validOverrides(
  inputs: PineInput[],
  overrides: Record<string, PineValue>,
): Record<string, PineValue> {
  const out: Record<string, PineValue> = {};
  for (const input of inputs) {
    const key = String(input.id);
    if (!(key in overrides)) continue;
    const v = overrides[key]!;
    if (fits(input, v)) out[key] = v;
  }
  return out;
}

function fits(input: PineInput, v: PineValue): boolean {
  if (v === null) return true;
  switch (input.kind) {
    case "int":
    case "time":
      return typeof v === "number" && Number.isInteger(v);
    case "float":
    case "price":
      return typeof v === "number";
    case "bool":
      return typeof v === "boolean";
    case "color":
      return typeof v === "string" && /^#[0-9a-f]{6}([0-9a-f]{2})?$/i.test(v);
    default:
      return typeof v === "string";
  }
}

/** JSON for `addIndicator` / `setIndicatorInputs` ("" = defaults). */
export function inputsJson(overrides: Record<string, PineValue>): string {
  return Object.keys(overrides).length ? JSON.stringify(overrides) : "";
}

/** One section of the form: inputs of one `group`, inline inputs sharing a row. */
export interface InputSection {
  group?: string;
  rows: PineInput[][];
}

/**
 * Orders inputs for the form the way Pine lays them out: groups in order of
 * first appearance (ungrouped inputs keep their place between groups), and
 * consecutive inputs with the same `inline` id on one row.
 */
export function layoutInputs(inputs: PineInput[]): InputSection[] {
  const sections: InputSection[] = [];
  const byGroup = new Map<string, InputSection>();
  let loose: InputSection | undefined;
  for (const input of inputs) {
    let section: InputSection;
    if (input.group) {
      section = byGroup.get(input.group) ?? { group: input.group, rows: [] };
      if (!byGroup.has(input.group)) {
        byGroup.set(input.group, section);
        sections.push(section);
      }
      loose = undefined;
    } else {
      if (!loose) {
        loose = { rows: [] };
        sections.push(loose);
      }
      section = loose;
    }
    const last = section.rows.at(-1);
    if (input.inline && last && last[0]!.inline === input.inline) last.push(input);
    else section.rows.push([input]);
  }
  return sections;
}

/** Text shown for a value in a select (`""` timeframe = chart). */
export function optionLabel(input: PineInput, v: PineValue): string {
  if (v === null) return "na";
  if (input.kind === "timeframe" && v === "") return "Chart";
  return String(v);
}

/** Choices for a select, or undefined when the input is a free field. */
export function choicesFor(input: PineInput): PineValue[] | undefined {
  if (input.options.length) return input.options;
  if (input.kind === "source") return [...SOURCES];
  if (input.kind === "timeframe") return [...TIMEFRAME_CHOICES];
  return undefined;
}

/** A `time` input (UTC ms) as the value of an `<input type="datetime-local">` in UTC. */
export function timeFieldText(v: PineValue): string {
  if (typeof v !== "number" || !Number.isFinite(v)) return "";
  const d = new Date(v);
  if (Number.isNaN(d.getTime())) return "";
  return d.toISOString().slice(0, 16);
}

/** `<input type="datetime-local">` text, read as UTC, to UTC ms. */
export function parseTimeField(text: string): FieldResult {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2}))?$/.exec(text.trim());
  if (!m) return { ok: false, error: "Enter a date and time" };
  const [y, mo, d, h, mi, s] = m.slice(1).map((x) => Number(x ?? 0)) as number[];
  const ms = Date.UTC(y!, mo! - 1, d!, h!, mi!, s!);
  return Number.isFinite(ms)
    ? { ok: true, value: ms }
    : { ok: false, error: "Invalid date" };
}
