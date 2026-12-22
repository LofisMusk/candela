import { describe, expect, it } from "vitest";
import type { CommunityScript } from "../api/types";
import {
  communityIds,
  newerVersion,
  publishPlan,
  refOf,
  takeVersion,
} from "./communityModel";
import type { ChartIndicator } from "./storage";

const script = (
  id: string,
  version: number,
  source = `// v${version}`,
): CommunityScript => ({
  id,
  title: `Script ${id}`,
  description: "",
  author: "alice",
  kind: "indicator",
  version,
  created_at: 1_796_000_000_000,
  updated_at: 1_796_100_000_000,
  mine: false,
  published: true,
  source,
});

const onChart = (uid: string, ref: ChartIndicator["ref"]): ChartIndicator => ({
  uid,
  ref,
  inputs: { "0": 5 },
  visible: false,
});

const chart = [
  onChart("a", refOf(script("x", 1))),
  onChart("b", { kind: "builtin", id: "rsi" }),
  onChart("c", { kind: "script", scriptId: "s1", source: "// mine" }),
  onChart("d", refOf(script("x", 3))),
  onChart("e", refOf(script("w", 1))),
];

describe("community scripts on the chart", () => {
  it("lists each published script once", () => {
    expect(communityIds(chart)).toEqual(["w", "x"]);
  });

  it("offers only newer versions, and only for community scripts", () => {
    const latest = { x: 3, s1: 9 };
    expect(chart.map((i) => newerVersion(i.ref, latest))).toEqual([
      3,
      undefined,
      undefined,
      undefined,
      undefined,
    ]);
    expect(newerVersion(undefined, latest)).toBeUndefined();
  });

  it("moves only older copies of the script and keeps their settings", () => {
    const next = takeVersion(chart, script("x", 3, "// new"));
    expect(next[0]).toEqual({
      uid: "a",
      ref: {
        kind: "script",
        source: "// new",
        community: { id: "x", version: 3, title: "Script x", author: "alice" },
      },
      inputs: { "0": 5 },
      visible: false,
    });
    expect(next.slice(1)).toEqual(chart.slice(1));
    // An answer older than the chart's copy changes nothing.
    expect(takeVersion(chart, script("x", 1))).toEqual(chart);
  });
});

describe("publishPlan", () => {
  it("tells a first publish, a new version and a details-only change apart", () => {
    expect(publishPlan(null, "a")).toEqual({ action: "Publish", note: "" });
    expect(publishPlan(script("x", 2, "a"), "b").action).toBe("Publish version 3");
    expect(publishPlan(script("x", 2, "a"), "a").action).toBe("Save details");
    const withdrawn = { ...script("x", 2, ""), published: false };
    expect(publishPlan(withdrawn, "a").action).toBe("Publish");
  });
});
