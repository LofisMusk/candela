// Pure rules for community scripts (docs/api-scripts.md "Community scripts"):
// which chart indicators have a newer version, what publishing would do.
import type { CommunityScript, CommunityScriptSummary } from "../api/types";
import type { ChartIndicator, CommunityRef, IndicatorRef } from "./storage";

/** Newest published version by community script id. */
export type LatestVersions = Readonly<Record<string, number>>;

/** Community scripts among the chart's indicators, each id once. */
export function communityIds(list: ChartIndicator[]): string[] {
  const ids = list.flatMap((i) =>
    i.ref.kind === "script" && i.ref.community ? [i.ref.community.id] : [],
  );
  return [...new Set(ids)].sort();
}

/** The published version a chart indicator could move to, if it is newer. */
export function newerVersion(
  ref: IndicatorRef | undefined,
  latest: LatestVersions,
): number | undefined {
  if (ref?.kind !== "script" || !ref.community) return undefined;
  const v = latest[ref.community.id];
  return v !== undefined && v > ref.community.version ? v : undefined;
}

export const communityRef = (s: CommunityScriptSummary): CommunityRef => ({
  id: s.id,
  version: s.version,
  title: s.title,
  author: s.author,
});

/** A chart indicator made from a published script: it keeps this source. */
export const refOf = (s: CommunityScript): IndicatorRef => ({
  kind: "script",
  source: s.source,
  community: communityRef(s),
});

/** Moves every older copy of `script` on the chart to it; inputs and visibility stay. */
export function takeVersion(
  list: ChartIndicator[],
  script: CommunityScript,
): ChartIndicator[] {
  const latest = { [script.id]: script.version };
  return list.map((i) =>
    newerVersion(i.ref, latest) === undefined ? i : { ...i, ref: refOf(script) },
  );
}

export interface PublishPlan {
  /** The primary button. */
  action: string;
  /** What it will do, in a sentence; empty for a first publish. */
  note: string;
}

/** What publishing `source` does, given what is published now (`null`: never). */
export function publishPlan(
  current: Pick<CommunityScript, "published" | "version" | "source"> | null,
  source: string,
): PublishPlan {
  if (!current?.published) return { action: "Publish", note: "" };
  if (current.source === source)
    return {
      action: "Save details",
      note: `Version ${current.version} is published with this code. Only the title and description change.`,
    };
  const next = current.version + 1;
  return {
    action: `Publish version ${next}`,
    note: `Version ${current.version} is published. Charts that use it are offered version ${next}.`,
  };
}
