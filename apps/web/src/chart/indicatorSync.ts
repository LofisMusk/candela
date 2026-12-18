// Applies the stored list of chart indicators to a mounted chart, doing as
// little as possible: add new ones, remove gone ones, re-add when the source
// changed, and only push inputs/visibility when they changed. Engine ids are
// per chart instance; the store speaks in stable uids.
import { inputsJson, validOverrides } from "../pine/inputs";
import type { ChartIndicator, IndicatorRef } from "../pine/storage";
import type { IndicatorView } from "../pine/store";
import type { IndicatorState, PineDiagnostic, PineLog } from "../pine/types";

/** The part of CandelaChart this needs. */
export interface IndicatorTarget {
  addIndicator(
    source: string,
    inputsJson: string,
  ): { ok: true; id: number } | { ok: false; diagnostics: PineDiagnostic[] };
  removeIndicator(id: number): boolean;
  setIndicatorInputs(id: number, inputsJson: string): boolean;
  setIndicatorVisible(id: number, visible: boolean): boolean;
  indicators(): IndicatorState[];
  indicatorLogs(id: number): PineLog[] | null;
}

interface Applied {
  /** undefined when adding failed (kept so it is not retried until the source changes). */
  engineId?: number;
  source: string;
  inputs: string;
  visible: boolean;
  diagnostics?: PineDiagnostic[];
  /** `revision()` when adding failed: a newer revision (new library sources) retries. */
  revision?: number;
}

const missing = (message: string): PineDiagnostic[] => [
  {
    severity: "error",
    message,
    line: 1,
    column: 1,
    endLine: 1,
    endColumn: 1,
    from: 0,
    to: 0,
    byteStart: 0,
    byteEnd: 0,
  },
];

export class IndicatorSync {
  private applied = new Map<string, Applied>();

  constructor(
    private readonly chart: IndicatorTarget,
    private readonly sourceOf: (ref: IndicatorRef) => string | undefined,
    /** Bumped when compiling may now succeed (library sources arrived). */
    private readonly revision: () => number = () => 0,
  ) {}

  /** Brings the chart in line with `list`. Returns whether anything changed. */
  sync(list: ChartIndicator[]): boolean {
    let changed = false;
    const wanted = new Set(list.map((i) => i.uid));
    for (const [uid, a] of this.applied) {
      if (wanted.has(uid)) continue;
      if (a.engineId !== undefined) this.chart.removeIndicator(a.engineId);
      this.applied.delete(uid);
      changed = true;
    }
    let states: IndicatorState[] | undefined;
    const stateOf = (id: number) =>
      (states ??= this.chart.indicators()).find((s) => s.id === id);

    for (const ind of list) {
      const source = this.sourceOf(ind.ref);
      let a = this.applied.get(ind.uid);
      const stale =
        a !== undefined && a.engineId === undefined && a.revision !== this.revision();
      if (a && (a.source !== (source ?? "") || stale)) {
        if (a.engineId !== undefined) this.chart.removeIndicator(a.engineId);
        this.applied.delete(ind.uid);
        a = undefined;
        states = undefined;
      }
      if (!a) {
        changed = true;
        if (source === undefined) {
          this.applied.set(ind.uid, {
            source: "",
            inputs: "",
            visible: ind.visible,
            diagnostics: missing(
              ind.ref.kind === "builtin"
                ? `Built-in indicator "${ind.ref.id}" is not available`
                : "The script is empty",
            ),
          });
          continue;
        }
        let json = inputsJson(ind.inputs);
        let res: ReturnType<IndicatorTarget["addIndicator"]>;
        try {
          res = this.chart.addIndicator(source, json);
        } catch {
          // Stored overrides that no longer fit the script (it changed): defaults.
          json = "";
          res = this.chart.addIndicator(source, json);
        }
        states = undefined;
        if (!res.ok) {
          this.applied.set(ind.uid, {
            source,
            inputs: json,
            visible: ind.visible,
            diagnostics: res.diagnostics,
            revision: this.revision(),
          });
          continue;
        }
        a = { engineId: res.id, source, inputs: json, visible: true };
        this.applied.set(ind.uid, a);
      }
      if (a.engineId === undefined) continue;
      const state = stateOf(a.engineId);
      const json = inputsJson(
        state ? validOverrides(state.inputs, ind.inputs) : ind.inputs,
      );
      if (json !== a.inputs) {
        try {
          this.chart.setIndicatorInputs(a.engineId, json);
          a.inputs = json;
        } catch {
          this.chart.setIndicatorInputs(a.engineId, "");
          a.inputs = "";
        }
        changed = true;
      }
      if (ind.visible !== a.visible) {
        this.chart.setIndicatorVisible(a.engineId, ind.visible);
        a.visible = ind.visible;
        changed = true;
      }
    }
    return changed;
  }

  /** What the chart says about each indicator, by uid. */
  views(): Record<string, IndicatorView> {
    const states = this.chart.indicators();
    const out: Record<string, IndicatorView> = {};
    for (const [uid, a] of this.applied) {
      if (a.engineId === undefined) out[uid] = { diagnostics: a.diagnostics };
      else out[uid] = { state: states.find((s) => s.id === a.engineId) };
    }
    return out;
  }

  /** `log.*()` messages of the indicator `uid` (`[]` when it is not on the chart). */
  logs(uid: string): PineLog[] {
    const id = this.applied.get(uid)?.engineId;
    return id === undefined ? [] : (this.chart.indicatorLogs(id) ?? []);
  }

  /** The uid of an engine id (status line hits). */
  uidOf(engineId: number): string | undefined {
    for (const [uid, a] of this.applied) if (a.engineId === engineId) return uid;
    return undefined;
  }

  /** Forget everything (the chart was disposed). */
  clear(): void {
    this.applied.clear();
  }
}
