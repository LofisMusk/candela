// App state for Pine: the user's scripts and the indicators on the chart
// (persisted, see storage.ts), plus what the mounted chart reports about them
// (titles, inputs, errors). The chart is a projection of this store: ChartView
// re-applies the list whenever it changes or the chart is mounted again.
import {
  createEffect,
  createMemo,
  createResource,
  createRoot,
  createSignal,
} from "solid-js";
import { createStore, reconcile, unwrap } from "solid-js/store";
import { loadPine } from "../chart/engine";
import {
  DEFAULT_WORKSPACE,
  PINE_STORAGE_KEY,
  loadPineData,
  migrate,
  newId,
  savePineData,
  type ChartIndicator,
  type IndicatorRef,
  type PineData,
  type UserScript,
} from "./storage";
import type { IndicatorState, PineDiagnostic, PineLog, PineValue } from "./types";

const storage = (() => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
})();

const loaded = loadPineData(storage);
let writable = loaded.writable;
const [data, setData] = createStore<PineData>(loaded.data);

/**
 * The Pine engine (compile, built-in library). `undefined` while loading and
 * when the engine is not built (the chart then says so).
 */
const [pineEngine] = createRoot(() =>
  createResource(() => loadPine().catch(() => undefined)),
);
export { pineEngine };

/** The built-in library, listed once. */
export const builtinIndicators = createRoot(() =>
  createMemo(() => pineEngine()?.listBuiltinIndicators() ?? []),
);

createRoot(() => {
  // Save every change (the store is small: scripts are a few KB each).
  let first = true;
  createEffect(() => {
    const json = JSON.stringify(data);
    if (first) {
      first = false;
      return;
    }
    if (writable) savePineData(storage, JSON.parse(json) as PineData);
  });
});

// Another tab changed the scripts or the chart: follow it.
globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  if (e.key !== PINE_STORAGE_KEY || e.newValue === null) return;
  try {
    const next = migrate(JSON.parse(e.newValue));
    writable = next.writable;
    setData(reconcile(next.data));
  } catch {
    // ignore a half-written value
  }
});

const ws = DEFAULT_WORKSPACE;

export const userScripts = (): UserScript[] => data.scripts;
export const chartIndicators = (): ChartIndicator[] => data.charts[ws] ?? [];
/** Plain copy of the chart's indicators (for the engine sync). */
export const chartIndicatorsSnapshot = (): ChartIndicator[] =>
  structuredClone(unwrap(data.charts[ws] ?? []));

const setIndicators = (fn: (list: ChartIndicator[]) => ChartIndicator[]) =>
  setData("charts", ws, (list) => fn(list ?? []));

/** Adds an indicator to the chart; returns its uid. */
export function addChartIndicator(
  ref: IndicatorRef,
  inputs: Record<string, PineValue> = {},
): string {
  const uid = newId();
  setIndicators((list) => [...list, { uid, ref, inputs, visible: true }]);
  return uid;
}

export function removeChartIndicator(uid: string): void {
  setIndicators((list) => list.filter((i) => i.uid !== uid));
}

export function setChartIndicatorVisible(uid: string, visible: boolean): void {
  setIndicators((list) => list.map((i) => (i.uid === uid ? { ...i, visible } : i)));
}

export function setChartIndicatorInputs(
  uid: string,
  inputs: Record<string, PineValue>,
): void {
  setIndicators((list) => list.map((i) => (i.uid === uid ? { ...i, inputs } : i)));
}

/** Puts `source` on every chart indicator made from script `scriptId`; returns how many. */
export function updateScriptOnChart(scriptId: string, source: string): number {
  let n = 0;
  setIndicators((list) =>
    list.map((i) => {
      if (i.ref.kind !== "script" || i.ref.scriptId !== scriptId) return i;
      n++;
      return { ...i, ref: { kind: "script", scriptId, source } };
    }),
  );
  return n;
}

export const scriptOnChart = (scriptId: string): boolean =>
  chartIndicators().some((i) => i.ref.kind === "script" && i.ref.scriptId === scriptId);

export function scriptById(id: string | undefined): UserScript | undefined {
  return id ? data.scripts.find((s) => s.id === id) : undefined;
}

/** Creates or updates a user script. */
export function saveScript(s: { id?: string; name: string; source: string }): UserScript {
  const now = Date.now();
  const existing = scriptById(s.id);
  if (existing) {
    setData("scripts", (list) =>
      list.map((x) =>
        x.id === existing.id ? { ...x, name: s.name, source: s.source, updated: now } : x,
      ),
    );
    return { ...existing, name: s.name, source: s.source, updated: now };
  }
  const created: UserScript = {
    id: newId(),
    name: s.name,
    source: s.source,
    created: now,
    updated: now,
  };
  setData("scripts", (list) => [...list, created]);
  return created;
}

export function renameScript(id: string, name: string): void {
  setData("scripts", (list) =>
    list.map((x) => (x.id === id ? { ...x, name, updated: Date.now() } : x)),
  );
}

/** Deletes the script; indicators made from it stay on the chart (they keep a copy). */
export function deleteScript(id: string): void {
  setData("scripts", (list) => list.filter((x) => x.id !== id));
}

/** A name not used by another script: "RSI", "RSI (2)", ... */
export function uniqueScriptName(base: string, exceptId?: string): string {
  const taken = new Set(data.scripts.filter((s) => s.id !== exceptId).map((s) => s.name));
  const name = base.trim() || "Untitled script";
  if (!taken.has(name)) return name;
  for (let i = 2; ; i++) if (!taken.has(`${name} (${i})`)) return `${name} (${i})`;
}

// ---- what the mounted chart reports ----

export interface IndicatorView {
  state?: IndicatorState;
  /** The script did not compile or could not be added. */
  diagnostics?: PineDiagnostic[];
}

const [indicatorViews, setIndicatorViews] = createSignal<Record<string, IndicatorView>>(
  {},
);
export { indicatorViews, setIndicatorViews };

const [logReader, setLogReader] = createSignal<(uid: string) => PineLog[]>(() => []);
export { setLogReader };

/**
 * `log.*()` messages of a chart indicator. Re-read when the chart reports new
 * views (a new bar, a recompute, a changed `logCount`).
 */
export function indicatorLogs(uid: string): PineLog[] {
  indicatorViews();
  return logReader()(uid);
}

/** Display name of a chart indicator. */
export function indicatorTitle(ind: ChartIndicator): string {
  const v = indicatorViews()[ind.uid];
  if (v?.state) return v.state.shortTitle || v.state.title;
  if (ind.ref.kind === "builtin") {
    const id = ind.ref.id;
    return builtinIndicators().find((x) => x.id === id)?.shortTitle ?? id;
  }
  return scriptById(ind.ref.scriptId)?.name ?? "Script";
}
