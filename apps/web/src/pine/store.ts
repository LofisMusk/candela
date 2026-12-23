// App state for Pine: the user's scripts (synced with the server, see sync.ts,
// cached per user), the indicators on the chart (localStorage, see storage.ts),
// plus what the mounted chart reports about them (titles, inputs, errors). The
// chart is a projection of this store: ChartView re-applies the list whenever
// it changes or the chart is mounted again.
import {
  batch,
  createEffect,
  createMemo,
  createResource,
  createRoot,
  createSignal,
  on,
} from "solid-js";
import { createStore, reconcile, unwrap } from "solid-js/store";
import { webLock } from "../api/client";
import { serverKey } from "../api/server";
import type { CommunityScript } from "../api/types";
import { currentUser } from "../auth/session";
import { loadPine } from "../chart/engine";
import { applyChanges, diffDocs, type Doc } from "../history/changes";
import { recordStep, registerDomain } from "../history/store";
import { marketStream } from "../market/stream";
import type { ChartState, VolumePref } from "../state/chartState";
import { activeChart } from "../state/workspace";
import { takeVersion } from "./communityModel";
import { scriptsHttp } from "./scriptsApi";
import {
  ScriptsSync,
  importLegacyScripts,
  type LocalScript,
  type ScriptsProblem,
} from "./sync";
import {
  PINE_STORAGE_KEY,
  VOLUME_UID,
  loadPineData,
  migrate,
  newId,
  savePineData,
  type ChartIndicator,
  type IndicatorRef,
  type PineData,
  type UserScript,
} from "./storage";
import { applyTemplate, type ApplyMode, type TemplateContent } from "./templates";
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

// Another tab moved the old scripts out of here. Its charts come through the layout sync
// (state/workspaceSync.ts), which knows what this tab changed itself.
globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  if (e.key !== PINE_STORAGE_KEY || e.newValue === null) return;
  try {
    const next = migrate(JSON.parse(e.newValue));
    writable = next.writable;
    setData("scripts", reconcile(next.data.scripts));
  } catch {
    // ignore a half-written value
  }
});

// ---- the user's scripts ----

/** Per-user cache of the synced scripts (offline use, other tabs). */
export const SCRIPTS_CACHE_KEY = "candela.pine.scripts.v1";
const cacheKey = (userId: string) => serverKey(`${SCRIPTS_CACHE_KEY}.${userId}`);

function readCache(userId: string): LocalScript[] {
  try {
    const raw = storage?.getItem(cacheKey(userId));
    const v: unknown = raw ? JSON.parse(raw) : undefined;
    if (
      typeof v !== "object" ||
      v === null ||
      !Array.isArray((v as { scripts?: unknown }).scripts)
    )
      return [];
    return (v as { scripts: LocalScript[] }).scripts.filter(
      (s) => typeof s?.id === "string" && typeof s.source === "string",
    );
  } catch {
    return [];
  }
}

function writeCache(userId: string, list: LocalScript[]) {
  try {
    storage?.setItem(cacheKey(userId), JSON.stringify({ version: 1, scripts: list }));
  } catch {
    // full or blocked: memory only
  }
}

const [scriptState, setScriptState] = createStore<{ user?: string; list: LocalScript[] }>(
  {
    list: [],
  },
);
const [scriptsProblem, setScriptsProblem] = createSignal<ScriptsProblem>();
/** Why scripts are not synced right now (shown in the editor and the scripts screen). */
export { scriptsProblem };

let sync: ScriptsSync | undefined;
let stopStream: (() => void) | undefined;
let syncGen = 0;

function setList(list: LocalScript[]) {
  setScriptState("list", reconcile(list, { key: "id" }));
  if (scriptState.user) writeCache(scriptState.user, list);
}

const state = {
  all: () => structuredClone(unwrap(scriptState.list)),
  get: (id: string) => {
    const s = scriptState.list.find((x) => x.id === id);
    return s ? structuredClone(unwrap(s)) : undefined;
  },
  set: (script: LocalScript) => {
    const list = unwrap(scriptState.list);
    const i = list.findIndex((x) => x.id === script.id);
    setList(i < 0 ? [...list, script] : list.map((x, j) => (j === i ? script : x)));
  },
  remove: (id: string) => setList(unwrap(scriptState.list).filter((x) => x.id !== id)),
};

function startScripts(userId: string) {
  stopScripts();
  const gen = ++syncGen;
  setScriptState({ user: userId, list: readCache(userId) });
  // Locked so two tabs signing in at once do not both import the old store.
  void webLock("candela.pine.import", async () => {
    const legacy = loadPineData(storage).data.scripts;
    if (legacy.length === 0 || gen !== syncGen) return;
    setList(importLegacyScripts(legacy, readCache(userId)));
    // Moved into this user's scripts: the old store keeps only the chart.
    setData("scripts", []);
    if (writable) savePineData(storage, { ...unwrap(data), scripts: [] });
  })
    .catch((err: unknown) => console.warn("pine: importing old scripts failed", err))
    .then(() => {
      if (gen !== syncGen) return;
      const s = new ScriptsSync({
        http: scriptsHttp,
        state,
        newId,
        problem: setScriptsProblem,
      });
      sync = s;
      stopStream = marketStream.subscribeScripts((m) => {
        if (m.type === "scripts_changed") void s.changed(m.id, m.version, m.deleted);
        else if (m.type === "scripts_subscribed" || m.type === "scripts_lagged")
          void s.resync();
      });
      void s.start();
    });
}

function stopScripts() {
  syncGen++;
  sync?.dispose();
  sync = undefined;
  stopStream?.();
  stopStream = undefined;
  setScriptsProblem(undefined);
  setScriptState({ user: undefined, list: [] });
}

createRoot(() =>
  createEffect(
    on(currentUser, (user) => {
      if (user?.id === scriptState.user) return;
      if (user) startScripts(user.id);
      else stopScripts();
    }),
  ),
);

// Back online or in the foreground: compare versions and save what is unsaved.
globalThis.addEventListener?.("online", () => void sync?.resync());
globalThis.document?.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") void sync?.resync();
});
// Another tab of the same user changed the scripts.
globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  const user = scriptState.user;
  if (!user || e.key !== cacheKey(user)) return;
  setScriptState("list", reconcile(readCache(user), { key: "id" }));
});

/** The user's scripts (deleted ones whose delete is still unsent are left out). */
export const userScripts = (): LocalScript[] =>
  scriptState.list.filter((s) => !s.deleted);

/** The script with its sync state (for publishing: needs a saved server version). */
export const scriptSyncState = (id: string | undefined) =>
  id ? scriptState.list.find((s) => s.id === id) : undefined;

/** Sends unsaved scripts now (e.g. before publishing a library version). */
export const flushScripts = (): Promise<void> => sync?.flush() ?? Promise.resolve();

// ---- the indicators of a chart (the active one unless another is given) ----

export const chartIndicators = (chart = activeChart()): ChartIndicator[] =>
  data.charts[chart.id] ?? [];
/** Plain copy of the chart's indicators (for the engine sync). */
export const chartIndicatorsSnapshot = (chart = activeChart()): ChartIndicator[] =>
  structuredClone(unwrap(data.charts[chart.id] ?? []));

export { VOLUME_UID };

// ---- undo and redo (history/store.ts) ----

const DOMAIN = "indicators";
const uidOf = (d: Doc) => d.uid as string;
/** What the history compares: the volume columns, then the indicators in order. */
const chartDocs = (chart: ChartState): Doc[] => [
  { uid: VOLUME_UID, volume: chart.volumePref() },
  ...(chartIndicatorsSnapshot(chart) as unknown as Doc[]),
];

/** Puts indicators and volume on the chart at once. */
function setChart(chart: ChartState, indicators: ChartIndicator[], volume: VolumePref) {
  batch(() => {
    setData("charts", chart.id, reconcile(indicators, { key: "uid" }));
    chart.setVolumePref(volume);
  });
}

// Steps belong to the chart they were made on.
registerDomain(DOMAIN, {
  shown: (step) => step.scope === activeChart().id,
  apply: (_, changes) => {
    const chart = activeChart();
    const r = applyChanges(chartDocs(chart), changes, uidOf);
    if (r.applied.length) {
      const [volume, ...indicators] = structuredClone(r.list);
      setChart(
        chart,
        indicators as unknown as ChartIndicator[],
        volume!.volume as VolumePref,
      );
    }
    return r.applied;
  },
});

/** Gives a new chart the indicators of another, as its own. Not an undo step. */
export function copyChartIndicators(from: ChartState, to: ChartState): void {
  const list = chartIndicatorsSnapshot(from).map((i) => ({ ...i, uid: newId() }));
  setData("charts", to.id, reconcile(list, { key: "uid" }));
}

/** A copy of a chart's indicators that follows every change, inputs included. */
export const trackedChartIndicators = (chartId: string): ChartIndicator[] =>
  JSON.parse(JSON.stringify(data.charts[chartId] ?? [])) as ChartIndicator[];

/** Puts the indicators of all charts as another tab or device has them. Not an undo step. */
export function restoreIndicators(charts: Record<string, ChartIndicator[]>): void {
  setData("charts", reconcile(charts, { key: "uid" }));
}

/** Runs a change of the chart's indicators as one undo step. */
function recorded(
  chart: ChartState,
  label: string | (() => string),
  change: () => void,
): void {
  const before = chartDocs(chart);
  change();
  recordStep({
    domain: DOMAIN,
    scope: chart.id,
    label: typeof label === "string" ? label : label(),
    changes: diffDocs(before, chartDocs(chart), uidOf),
  });
}

const titleOf = (chart: ChartState, uid: string): string => {
  if (uid === VOLUME_UID) return "Volume";
  const ind = chartIndicators(chart).find((i) => i.uid === uid);
  return ind ? indicatorTitle(ind, chart) : "indicator";
};

/** Puts a template on the chart (all changes at once). */
export function applyTemplateToChart(template: TemplateContent, mode: ApplyMode): void {
  const chart = activeChart();
  const next = applyTemplate(
    { indicators: chartIndicatorsSnapshot(chart), volume: chart.volumePref() },
    template,
    mode,
  );
  recorded(chart, "apply template", () => setChart(chart, next.indicators, next.volume));
}

const setIndicators = (
  chart: ChartState,
  fn: (list: ChartIndicator[]) => ChartIndicator[],
) => setData("charts", chart.id, (list) => fn(list ?? []));

/** Adds an indicator to the chart; returns its uid. */
export function addChartIndicator(
  ref: IndicatorRef,
  inputs: Record<string, PineValue> = {},
): string {
  const chart = activeChart();
  const uid = newId();
  recorded(
    chart,
    () => `add ${titleOf(chart, uid)}`,
    () => setIndicators(chart, (list) => [...list, { uid, ref, inputs, visible: true }]),
  );
  return uid;
}

export function removeChartIndicator(uid: string, chart = activeChart()): void {
  recorded(chart, `remove ${titleOf(chart, uid)}`, () => {
    if (uid === VOLUME_UID) chart.setVolumePref("removed");
    else setIndicators(chart, (list) => list.filter((i) => i.uid !== uid));
  });
}

/** Clears the chart of indicators, volume included. */
export function removeAllIndicators(): void {
  const chart = activeChart();
  recorded(chart, "remove all indicators", () => setChart(chart, [], "removed"));
}

export function setChartIndicatorVisible(
  uid: string,
  visible: boolean,
  chart = activeChart(),
): void {
  const added = uid === VOLUME_UID && chart.volumePref() === "removed";
  const verb = added ? "add" : visible ? "show" : "hide";
  recorded(chart, `${verb} ${titleOf(chart, uid)}`, () => {
    if (uid === VOLUME_UID) chart.setVolumePref(visible ? "shown" : "hidden");
    else
      setIndicators(chart, (list) =>
        list.map((i) => (i.uid === uid ? { ...i, visible } : i)),
      );
  });
}

/**
 * Shows other inputs at once, while the settings are open. Not an undo step: closing
 * them is (`recordChartIndicatorInputs`).
 */
export function setChartIndicatorInputs(
  uid: string,
  inputs: Record<string, PineValue>,
): void {
  setIndicators(activeChart(), (list) =>
    list.map((i) => (i.uid === uid ? { ...i, inputs } : i)),
  );
}

/** Records what the settings changed since they were opened with the inputs `before`. */
export function recordChartIndicatorInputs(
  uid: string,
  before: Record<string, PineValue>,
): void {
  const chart = activeChart();
  const after = chartDocs(chart);
  recordStep({
    domain: DOMAIN,
    scope: chart.id,
    label: `change settings of ${titleOf(chart, uid)}`,
    changes: diffDocs(
      after.map((d) => (d.uid === uid ? { ...d, inputs: before } : d)),
      after,
      uidOf,
    ),
  });
}

/** Puts `source` on every chart indicator made from script `scriptId`; returns how many. */
export function updateScriptOnChart(scriptId: string, source: string): number {
  const chart = activeChart();
  let n = 0;
  recorded(chart, `update ${scriptById(scriptId)?.name ?? "script"}`, () =>
    setIndicators(chart, (list) =>
      list.map((i) => {
        if (i.ref.kind !== "script" || i.ref.scriptId !== scriptId) return i;
        n++;
        return { ...i, ref: { kind: "script", scriptId, source } };
      }),
    ),
  );
  return n;
}

/** Moves the chart's older copies of a published script to the version given. */
export function takeCommunityVersion(script: CommunityScript): void {
  const chart = activeChart();
  recorded(chart, `update ${script.title}`, () =>
    setIndicators(chart, (list) => takeVersion(list, script)),
  );
}

export const scriptOnChart = (scriptId: string): boolean =>
  chartIndicators().some((i) => i.ref.kind === "script" && i.ref.scriptId === scriptId);

export function scriptById(id: string | undefined): UserScript | undefined {
  return id ? userScripts().find((s) => s.id === id) : undefined;
}

/** Creates or updates a user script. */
export function saveScript(s: { id?: string; name: string; source: string }): UserScript {
  const now = Date.now();
  const existing = state.get(s.id ?? "");
  if (existing && !existing.deleted) {
    const next = { ...existing, name: s.name, source: s.source, updated: now };
    state.set(next);
    sync?.edited(next.id);
    return next;
  }
  const created: LocalScript = {
    id: newId(),
    name: s.name,
    source: s.source,
    created: now,
    updated: now,
  };
  state.set(created);
  sync?.edited(created.id);
  return created;
}

/** Creates several scripts at once (one cache write); names must be unique already. */
export function createScripts(
  items: readonly { name: string; source: string }[],
): string[] {
  const now = Date.now();
  const created = items.map((s): LocalScript => ({
    id: newId(),
    name: s.name,
    source: s.source,
    created: now,
    updated: now,
  }));
  setList([...unwrap(scriptState.list), ...created]);
  for (const s of created) sync?.edited(s.id);
  return created.map((s) => s.id);
}

export function renameScript(id: string, name: string): void {
  const s = state.get(id);
  if (!s) return;
  state.set({ ...s, name, updated: Date.now() });
  sync?.edited(id);
}

/** Deletes the script; indicators made from it stay on the chart (they keep a copy). */
export function deleteScript(id: string): void {
  const s = state.get(id);
  if (!s) return;
  if (!s.synced) state.remove(id);
  else {
    state.set({ ...s, deleted: true, updated: Date.now() });
    sync?.edited(id);
  }
}

/** A name not used by another script: "RSI", "RSI (2)", ... */
export function uniqueScriptName(base: string, exceptId?: string): string {
  const taken = new Set(
    userScripts()
      .filter((s) => s.id !== exceptId)
      .map((s) => s.name),
  );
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

/** The active chart's; ChartView sets them on its `ChartState`. */
export const indicatorViews = () => activeChart().indicatorViews();

/**
 * `log.*()` messages of a chart indicator. Re-read when the chart reports new
 * views (a new bar, a recompute, a changed `logCount`).
 */
export function indicatorLogs(uid: string): PineLog[] {
  indicatorViews();
  return activeChart().logReader()(uid);
}

/** Display name of a chart indicator. */
export function indicatorTitle(ind: ChartIndicator, chart = activeChart()): string {
  const v = chart.indicatorViews()[ind.uid];
  if (v?.state) return v.state.shortTitle || v.state.title;
  if (ind.ref.kind === "builtin") {
    const id = ind.ref.id;
    return builtinIndicators().find((x) => x.id === id)?.shortTitle ?? id;
  }
  return scriptById(ind.ref.scriptId)?.name ?? (ind.ref.community?.title || "Script");
}
