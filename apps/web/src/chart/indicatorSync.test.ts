import { describe, expect, it } from "vitest";
import type { ChartIndicator } from "../pine/storage";
import type { IndicatorState, PineInput } from "../pine/types";
import { IndicatorSync, type IndicatorTarget } from "./indicatorSync";

const lenInput: PineInput = {
  id: 0,
  kind: "int",
  title: "Length",
  defval: 14,
  options: [],
};

/** Records engine calls; sources containing "bad" fail to compile. */
class FakeChart implements IndicatorTarget {
  next = 1;
  live = new Map<number, { source: string; inputs: string; visible: boolean }>();
  calls: string[] = [];
  addIndicator(source: string, inputs: string) {
    this.calls.push(`add ${source} ${inputs}`);
    if (source.includes("bad")) return { ok: false as const, diagnostics: [] as never[] };
    if (inputs.includes('"9"')) throw new Error("inputs: the script has no input 9");
    const id = this.next++;
    this.live.set(id, { source, inputs, visible: true });
    return { ok: true as const, id };
  }
  removeIndicator(id: number) {
    this.calls.push(`remove ${id}`);
    return this.live.delete(id);
  }
  setIndicatorInputs(id: number, inputs: string) {
    this.calls.push(`inputs ${id} ${inputs}`);
    this.live.get(id)!.inputs = inputs;
    return true;
  }
  setIndicatorVisible(id: number, visible: boolean) {
    this.calls.push(`visible ${id} ${visible}`);
    this.live.get(id)!.visible = visible;
    return true;
  }
  indicatorLogs(): null {
    return null;
  }
  indicators(): IndicatorState[] {
    return [...this.live].map(([id, l]) => ({
      id,
      kind: "indicator",
      title: l.source,
      shortTitle: l.source,
      overlay: false,
      precision: null,
      format: "inherit",
      inputs: [lenInput],
      outputs: [],
      alertConditions: [],
      pane: 1,
      visible: l.visible,
      inputValues: {},
      inputsSummary: "",
      logCount: 0,
      requests: [],
      loading: null,
      error: null,
    }));
  }
}

const sources: Record<string, string> = { rsi: "RSI", ema: "EMA" };
const ind = (
  uid: string,
  id: string,
  extra: Partial<ChartIndicator> = {},
): ChartIndicator => ({
  uid,
  ref: { kind: "builtin", id },
  inputs: {},
  visible: true,
  ...extra,
});

function setup() {
  const chart = new FakeChart();
  const sync = new IndicatorSync(chart, (r) =>
    r.kind === "builtin" ? sources[r.id] : r.source,
  );
  return { chart, sync };
}

describe("IndicatorSync", () => {
  it("adds, then only pushes what changed", () => {
    const { chart, sync } = setup();
    expect(sync.sync([ind("a", "rsi", { inputs: { "0": 21 } })])).toBe(true);
    expect(chart.calls).toEqual(['add RSI {"0":21}']);
    chart.calls = [];
    expect(sync.sync([ind("a", "rsi", { inputs: { "0": 21 } })])).toBe(false);
    expect(chart.calls).toEqual([]);
    sync.sync([ind("a", "rsi", { inputs: { "0": 30 }, visible: false })]);
    expect(chart.calls).toEqual(['inputs 1 {"0":30}', "visible 1 false"]);
  });

  it("removes indicators that are gone and maps engine ids to uids", () => {
    const { chart, sync } = setup();
    sync.sync([ind("a", "rsi"), ind("b", "ema")]);
    expect(sync.uidOf(2)).toBe("b");
    sync.sync([ind("b", "ema")]);
    expect(chart.calls.at(-1)).toBe("remove 1");
    expect(sync.uidOf(1)).toBeUndefined();
  });

  it("re-adds when the source changes", () => {
    const { chart, sync } = setup();
    const v1: ChartIndicator = {
      uid: "s",
      ref: { kind: "script", source: "v1" },
      inputs: {},
      visible: true,
    };
    sync.sync([v1]);
    sync.sync([{ ...v1, ref: { kind: "script", source: "v2" } }]);
    expect(chart.calls).toEqual(["add v1 ", "remove 1", "add v2 "]);
  });

  it("reports compile failures without retrying them", () => {
    const { chart, sync } = setup();
    const bad: ChartIndicator = {
      uid: "x",
      ref: { kind: "script", source: "bad" },
      inputs: {},
      visible: true,
    };
    sync.sync([bad]);
    sync.sync([bad]);
    expect(chart.calls).toEqual(["add bad "]);
    expect(sync.views().x?.diagnostics).toEqual([]);
  });

  it("falls back to defaults when stored inputs no longer fit", () => {
    const { chart, sync } = setup();
    sync.sync([ind("a", "rsi", { inputs: { "9": 1 } })]);
    expect(chart.calls).toEqual(['add RSI {"9":1}', "add RSI "]);
    expect(chart.live.get(1)?.inputs).toBe("");
  });

  it("marks a missing built-in", () => {
    const { chart, sync } = setup();
    sync.sync([ind("a", "gone")]);
    expect(chart.calls).toEqual([]);
    expect(sync.views().a?.diagnostics?.[0]?.message).toMatch(/not available/);
  });

  it("retries failed indicators when library sources arrive", () => {
    const chart = new FakeChart();
    let revision = 0;
    const sync = new IndicatorSync(
      chart,
      (r) => (r.kind === "builtin" ? sources[r.id] : r.source),
      () => revision,
    );
    const bad = {
      uid: "x",
      ref: { kind: "script" as const, source: "bad" },
      inputs: {},
      visible: true,
    };
    sync.sync([bad]);
    sync.sync([bad]);
    expect(chart.calls).toEqual(["add bad "]);
    revision = 1;
    sync.sync([bad]);
    expect(chart.calls).toEqual(["add bad ", "add bad "]);
  });
});
