// Indicator templates: what is saved of the chart's indicators, and how a template is
// put back on a chart. Pure; the document format is in docs/api-templates.md.
import type { VolumePref } from "../state/chartState";
import { parseIndicator, type ChartIndicator } from "./storage";

/** The volume columns count as an indicator for the user. */
export const VOLUME_KIND = "volume";

/** The document of a template: the volume entry (if listed), then the indicators in order. */
export function templateDocument(
  indicators: readonly ChartIndicator[],
  volume: VolumePref,
): Record<string, unknown>[] {
  return [
    ...(volume === "removed"
      ? []
      : [{ ref: { kind: VOLUME_KIND }, visible: volume === "shown" }]),
    ...indicators.map(({ ref, inputs, visible }) => ({ ref, inputs, visible })),
  ];
}

export interface TemplateContent {
  indicators: ChartIndicator[];
  /** "removed": the template was saved without volume. */
  volume: VolumePref;
  /** Entries this version of the app does not know (written by a newer one). */
  skipped: number;
}

/** Reads a template's document; every indicator gets a new uid. */
export function parseTemplate(doc: unknown, newId: () => string): TemplateContent {
  const out: TemplateContent = { indicators: [], volume: "removed", skipped: 0 };
  for (const entry of Array.isArray(doc) ? (doc as unknown[]) : []) {
    const e = entry as { ref?: { kind?: unknown }; visible?: unknown } | null;
    if (e?.ref?.kind === VOLUME_KIND) {
      out.volume = e.visible === false ? "hidden" : "shown";
      continue;
    }
    const ind = parseIndicator({ ...e, uid: newId() });
    if (ind) out.indicators.push(ind);
    else out.skipped++;
  }
  return out;
}

export type ApplyMode = "replace" | "add";

/** The chart's indicators after applying a template. */
export function applyTemplate(
  chart: { indicators: ChartIndicator[]; volume: VolumePref },
  template: TemplateContent,
  mode: ApplyMode,
): { indicators: ChartIndicator[]; volume: VolumePref } {
  if (mode === "replace")
    return { indicators: template.indicators, volume: template.volume };
  return {
    indicators: [...chart.indicators, ...template.indicators],
    // Adding never takes volume away or hides it.
    volume: chart.volume === "removed" ? template.volume : chart.volume,
  };
}

/** A name not used by another template: "Trend", "Trend (2)", … */
export function freeName(base: string, taken: readonly string[]): string {
  const used = new Set(taken.map((n) => n.toLowerCase()));
  if (!used.has(base.toLowerCase())) return base;
  for (let i = 2; ; i++) {
    const name = `${base} (${i})`;
    if (!used.has(name.toLowerCase())) return name;
  }
}
