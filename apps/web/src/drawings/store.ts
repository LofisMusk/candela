// Drawing state of the app: the active tool, toolbar toggles, the selected
// drawing, and persistence. The chart holds the drawings themselves; ChartView
// binds the mounted chart here (`bindDrawings`) and calls `pollDrawings` after
// every frame, which reads `takeDrawingChanges()` and hands what the user did
// to the server sync (`sync.ts`, one per signed-in user, cached per user in
// localStorage). Changes from other devices arrive through `drawings_changed`
// on the market WebSocket and are shown via `apply`.
import { batch, createEffect, createRoot, createSignal, on } from "solid-js";
import { api } from "../api";
import { webLock } from "../api/client";
import { apiBase } from "../api/server";
import { currentUser } from "../auth/session";
import { marketStream } from "../market/stream";
import { applyChanges, diffDocs, type Doc } from "../history/changes";
import { recordStep, registerDomain } from "../history/store";
import { DrawingsCache, importLegacyDrawings } from "./cache";
import { describeChanges } from "./describe";
import { drawingId, drawingsEqual } from "./merge";
import {
  DRAWING_PREFS_KEY,
  entriesForSave,
  parseDrawingPrefs,
  type DrawingPrefs,
  type StoredDrawing,
} from "./storage";
import { DrawingsSync, drawingsHttp, type SyncProblem } from "./sync";
import { WRITES_TEXT, groupOf } from "./tools";
import type {
  DrawingApi,
  DrawingJson,
  DrawingKind,
  DrawingProgress,
  DrawingTool,
  KindInfo,
  MagnetMode,
} from "./types";

const storage = (() => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
})();

interface Bound {
  chart: DrawingApi;
  invalidate: () => void;
  symbol: string | undefined;
  /** What was last shown or saved for the symbol (with skipped entries). */
  stored: StoredDrawing[];
  /** Ids of stored entries the engine refused (kept on save). */
  skipped: Set<string>;
}

let bound: Bound | undefined;

/** Prefix of the ids this tab creates (the engine's and migrated drawings'). */
const idPrefix =
  globalThis.crypto?.randomUUID?.().slice(0, 8) ??
  Math.random().toString(36).slice(2, 10);
let migratedIds = 0;
const newId = () => `${idPrefix}-m${++migratedIds}`;

/** The sync of the signed-in user (undefined while signed out or importing). */
let sync: DrawingsSync | undefined;
let syncUser: string | undefined;
let syncGen = 0;
let stopStream: (() => void) | undefined;
/** Edits made before the sync was ready (sign-in still importing). */
const pendingEdits = new Map<string, StoredDrawing[]>();

const state = createRoot(() => {
  const [tool, setTool] = createSignal<DrawingTool | null>(null);
  const [prefs, setPrefs] = createSignal<DrawingPrefs>(
    parseDrawingPrefs(storage?.getItem(DRAWING_PREFS_KEY) ?? null),
  );
  const [selected, setSelected] = createSignal<DrawingJson>();
  const [count, setCount] = createSignal(0);
  const [list, setList] = createSignal<DrawingJson[]>([]);
  const [textEdit, setTextEdit] = createSignal<string>();
  const [problem, setProblem] = createSignal<SyncProblem>();
  const [kinds, setKinds] = createSignal<ReadonlyMap<DrawingKind, KindInfo>>(new Map());
  const [progress, setProgress] = createSignal<DrawingProgress>();
  const [zoomed, setZoomed] = createSignal(false);
  const [confirmRemoveAll, setConfirmRemoveAll] = createSignal(false);
  const [shownSymbol, setShownSymbol] = createSignal<string>();
  return {
    tool,
    setTool,
    prefs,
    setPrefs,
    selected,
    setSelected,
    count,
    setCount,
    list,
    setList,
    textEdit,
    setTextEdit,
    problem,
    setProblem,
    kinds,
    setKinds,
    progress,
    setProgress,
    zoomed,
    setZoomed,
    confirmRemoveAll,
    setConfirmRemoveAll,
    shownSymbol,
    setShownSymbol,
  };
});

/** The active tool (`null` = cursor). */
export const activeTool = state.tool;
export const drawingPrefs = state.prefs;
/** The selected drawing (a copy, refreshed after every change). */
export const selectedDrawing = state.selected;
/** Number of drawings on the current symbol. */
export const drawingCount = state.count;
/** The drawings of the current symbol (copies), oldest first. */
export const drawingList = state.list;
/** Id of a text drawing whose text is being edited. */
export const textEditId = state.textEdit;
/** What the engine knows about a kind (undefined until a chart is mounted). */
export const kindInfo = (kind: DrawingKind): KindInfo | undefined =>
  state.kinds().get(kind);
/** The drawing being created, from its first point on. */
export const drawingProgress = state.progress;
/** Whether "Zoom out" can go back to the view before the zoom tool. */
export const canZoomBack = state.zoomed;
/** Why the shown symbol's drawings are not synced (only set on errors). */
export const drawingsSyncProblem = state.problem;

/** A new note, callout or text: writing its text belongs to creating it. */
let newText: string | undefined;
const newTextKey = (id: string) => (id === newText ? `new ${id}` : undefined);

/** Records what turned `before` into the chart's drawings as one undo step. */
function recordDrawings(before: readonly Doc[], after: readonly Doc[], key?: string) {
  const changes = diffDocs(before, after, drawingId);
  const label = describeChanges(changes);
  recordStep({ domain: "drawings", scope: bound?.symbol, label, changes, key });
}

function updatePrefs(fn: (p: DrawingPrefs) => DrawingPrefs) {
  const next = fn(state.prefs());
  state.setPrefs(next);
  try {
    storage?.setItem(DRAWING_PREFS_KEY, JSON.stringify(next));
  } catch {
    // ignore
  }
  applyPrefs();
}

function applyPrefs() {
  if (!bound) return;
  const p = state.prefs();
  bound.chart.setMagnet(p.magnet);
  bound.chart.setStayInDrawingMode(p.stay);
  bound.chart.setDrawingsLocked(p.locked);
  bound.chart.setDrawingsHidden(p.hidden);
  bound.invalidate();
}

function refreshSelection() {
  const b = bound;
  const id = b?.chart.selectedDrawing();
  const d = id ? b!.chart.drawings().find((x) => x.id === id) : undefined;
  state.setSelected(d ? structuredClone(d) : undefined);
}

/** Saves what the user changed, as one undo step. */
function save(key?: string) {
  const b = bound;
  if (!b?.symbol) return;
  const current = b.chart.drawings();
  recordDrawings(state.list() as unknown as Doc[], current as unknown as Doc[], key);
  state.setCount(current.length);
  state.setList(structuredClone(current));
  const entries = entriesForSave(current, b.stored, b.skipped);
  b.stored = entries;
  if (sync) sync.edited(b.symbol, entries);
  else pendingEdits.set(b.symbol, entries);
}

/**
 * Shows `list` on the bound chart. `keep`: the same symbol changed (merge or
 * another device), so the selection and an open text editor survive when
 * their drawing still exists.
 */
function show(b: Bound, list: StoredDrawing[], keep: boolean) {
  const selected = keep ? b.chart.selectedDrawing() : undefined;
  const res = b.chart.setDrawings(JSON.stringify(list));
  b.stored = list;
  b.skipped = new Set(
    res.skipped.map((s) => list[s.index]?.id).filter((id): id is string => !!id),
  );
  if (res.skipped.length)
    console.warn("drawings: kept entries this version cannot show", res.skipped);
  const shown = b.chart.drawings();
  const ids = new Set(shown.map((d) => d.id));
  if (selected && ids.has(selected)) b.chart.selectDrawing(selected);
  batch(() => {
    state.setCount(ids.size);
    state.setList(structuredClone(shown));
    // Setting the drawings also drops one that was half drawn.
    state.setProgress(b.chart.drawingProgress());
    if (keep) refreshSelection();
    else state.setSelected(undefined);
    const text = state.textEdit();
    if (!keep || (text && !ids.has(text))) state.setTextEdit(undefined);
  });
  b.invalidate();
}

// Undo and redo of the drawings of the symbol on the chart.
registerDomain("drawings", {
  shown: (step) =>
    state.shownSymbol() !== undefined && step.scope === state.shownSymbol(),
  flush: () => pollDrawings(),
  unfinished: () => state.progress() !== undefined,
  drop: () => cancelDrawing(),
  apply: (step, changes) => {
    const b = bound;
    if (!b?.symbol || step.scope !== b.symbol) return [];
    const now = entriesForSave(b.chart.drawings(), b.stored, b.skipped);
    const r = applyChanges(now, changes, drawingId);
    if (!r.applied.length) return [];
    show(b, r.list, true);
    if (sync) sync.edited(b.symbol, r.list, true);
    else pendingEdits.set(b.symbol, r.list);
    return r.applied;
  },
});

// "Lock all" and "Hide all" belong to this device, not to a symbol.
type Toggle = "locked" | "hidden";
registerDomain("drawing-toggles", {
  shown: () => state.shownSymbol() !== undefined,
  apply: (_, changes) => {
    for (const { id, to } of changes) setToggle(id as Toggle, to?.on === true);
    return changes;
  },
});

const setToggle = (id: Toggle, on: boolean) => updatePrefs((p) => ({ ...p, [id]: on }));

function recordToggle(id: Toggle, on: boolean) {
  const verb = id === "locked" ? (on ? "lock" : "unlock") : on ? "hide" : "show";
  recordStep({
    domain: "drawing-toggles",
    label: `${verb} all drawings`,
    changes: [{ id, from: { on: !on }, to: { on } }],
  });
}

/** Opens `symbol` in the sync and shows its cached drawings. */
function openSymbol(b: Bound, symbol: string) {
  if (!sync) {
    show(b, pendingEdits.get(symbol) ?? [], false);
    return;
  }
  show(b, sync.open(symbol), false);
}

function startSync(userId: string) {
  stopSync();
  syncUser = userId;
  const gen = ++syncGen;
  const cache = new DrawingsCache(storage, userId, apiBase());
  // Locked so two tabs signing in at once do not both import the legacy store.
  void webLock("candela.drawings.import", async () =>
    importLegacyDrawings(storage, cache, newId),
  )
    .catch((err: unknown) => console.warn("drawings: legacy import failed", err))
    .then(() => {
      if (gen !== syncGen) return;
      const s = new DrawingsSync({
        http: drawingsHttp(api),
        cache,
        newId,
        host: {
          apply: (symbol, list) => {
            const b = bound;
            if (b?.symbol !== symbol || drawingsEqual(list, b.stored)) return;
            show(b, list, true);
          },
          problem: (symbol, p) => {
            if (bound?.symbol === symbol) state.setProblem(p);
          },
        },
      });
      sync = s;
      for (const [symbol, entries] of pendingEdits) s.edited(symbol, entries);
      pendingEdits.clear();
      stopStream = marketStream.subscribeDrawings((m) => {
        if (m.type === "drawings_changed") s.changed(m.symbol, m.version);
        else if (m.type === "drawings_subscribed" || m.type === "drawings_lagged")
          void s.resync();
      });
      void s.start();
      const b = bound;
      if (b?.symbol) openSymbol(b, b.symbol);
    });
}

function stopSync() {
  syncGen++;
  sync?.dispose();
  sync = undefined;
  syncUser = undefined;
  stopStream?.();
  stopStream = undefined;
  pendingEdits.clear();
  state.setProblem(undefined);
}

createRoot(() =>
  createEffect(
    on(currentUser, (user) => {
      if (user?.id === syncUser) return;
      if (user) startSync(user.id);
      else {
        stopSync();
        // Never show one user's drawings to another.
        const b = bound;
        if (b?.symbol) show(b, [], false);
      }
    }),
  ),
);

// Back online or in the foreground: compare versions and save what is unsaved.
globalThis.addEventListener?.("online", () => void sync?.resync());
globalThis.document?.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") void sync?.resync();
});

/**
 * Attaches a mounted chart. Call `loadSymbolDrawings` when the symbol is known.
 * Returns the function that detaches it.
 */
export function bindDrawings(chart: DrawingApi, invalidate: () => void): () => void {
  const b: Bound = {
    chart,
    invalidate,
    symbol: undefined,
    stored: [],
    skipped: new Set(),
  };
  bound = b;
  chart.setDrawingIdPrefix(`${idPrefix}-`);
  state.setKinds(new Map(chart.drawingKinds().map((k) => [k.kind, k])));
  applyPrefs();
  const t = state.tool();
  if (t) chart.setDrawingTool(t);
  return () => {
    if (bound !== b) return;
    bound = undefined;
    batch(() => {
      state.setShownSymbol(undefined);
      state.setSelected(undefined);
      state.setTextEdit(undefined);
      state.setProgress(undefined);
      state.setZoomed(false);
    });
  };
}

/** Loads the drawings of `symbol` into the bound chart (symbol switch). */
export function loadSymbolDrawings(symbol: string): void {
  const b = bound;
  if (!b) return;
  // What was drawn a moment ago still belongs to the last symbol.
  if (b.symbol !== undefined && b.symbol !== symbol) pollDrawings();
  b.symbol = symbol;
  state.setShownSymbol(symbol);
  state.setProblem(undefined);
  openSymbol(b, symbol);
}

/** Reads what the user changed on the chart; call after every frame. */
export function pollDrawings(): void {
  const b = bound;
  if (!b) return;
  state.setZoomed(b.chart.canZoomBack());
  const ch = b.chart.takeDrawingChanges();
  if (!ch) return;
  batch(() => {
    const written = ch.created.find((id) => {
      const kind = b.chart.drawings().find((d) => d.id === id)?.kind;
      return kind !== undefined && WRITES_TEXT.has(kind);
    });
    if (written) newText = written;
    if (ch.created.length || ch.updated.length || ch.removed.length)
      save(written && newTextKey(written));
    if (ch.tool) {
      const t = b.chart.drawingTool() ?? null;
      state.setTool(t);
    }
    if (ch.progress) state.setProgress(b.chart.drawingProgress());
    if (ch.hidden) {
      const hidden = b.chart.drawingsHidden();
      if (hidden !== state.prefs().hidden) recordToggle("hidden", hidden);
      setToggle("hidden", hidden);
    }
    if (written) {
      b.chart.selectDrawing(written);
      state.setTextEdit(written);
    }
    refreshSelection();
  });
}

/** Picks a tool (`null` = cursor) and remembers it for its toolbar group. */
export function pickTool(tool: DrawingTool | null): void {
  state.setTool(tool);
  if (tool) {
    const g = groupOf(tool);
    if (g) updatePrefs((p) => ({ ...p, last: { ...p.last, [g.id]: tool } }));
  }
  bound?.chart.setDrawingTool(tool);
  bound?.invalidate();
}

/** Ends the path or polyline being drawn. */
export function finishDrawing(): void {
  if (bound?.chart.finishDrawing()) bound.invalidate();
}

/** Drops the drawing being created and goes back to the cursor (like `Esc`). */
export function cancelDrawing(): void {
  if (bound?.chart.cancelDrawing()) bound.invalidate();
}

/** Back to the view before the zoom tool's last box. */
export function zoomBack(): void {
  if (bound?.chart.zoomBack()) bound.invalidate();
}

export function setMagnetMode(mode: MagnetMode): void {
  updatePrefs((p) => ({
    ...p,
    magnet: mode,
    magnetOn: mode === "off" ? p.magnetOn : mode,
  }));
}

export function toggleMagnet(): void {
  const p = state.prefs();
  setMagnetMode(p.magnet === "off" ? p.magnetOn : "off");
}

export function toggleStay(): void {
  updatePrefs((p) => ({ ...p, stay: !p.stay }));
}

export function toggleLockAll(): void {
  const on = !state.prefs().locked;
  recordToggle("locked", on);
  setToggle("locked", on);
}

export function toggleHideAll(): void {
  const on = !state.prefs().hidden;
  recordToggle("hidden", on);
  setToggle("hidden", on);
}

/** Whether "Remove all drawings?" is being asked (the drawing toolbar shows it). */
export const confirmingRemoveAll = state.confirmRemoveAll;
export const askRemoveAll = (ask: boolean): void => {
  state.setConfirmRemoveAll(ask);
};

/** Removes every drawing of the current symbol. */
export function removeAllDrawings(): void {
  const b = bound;
  if (!b?.symbol) return;
  pollDrawings();
  const before = entriesForSave(b.chart.drawings(), b.stored, b.skipped);
  b.chart.setDrawings("[]");
  b.stored = [];
  b.skipped = new Set();
  recordDrawings(before, []);
  // Recorded with the entries this version cannot show, so `save` has nothing to add.
  state.setList([]);
  save();
  state.setSelected(undefined);
  b.invalidate();
}

/** Applies a JSON merge patch to the selected drawing and saves. */
export function patchSelected(patch: Record<string, unknown>): void {
  const b = bound;
  const d = state.selected();
  if (!b || !d) return;
  if (b.chart.updateDrawing(d.id, JSON.stringify(patch))) {
    save();
    refreshSelection();
    b.invalidate();
  }
}

export function patchDrawing(id: string, patch: Record<string, unknown>): void {
  const b = bound;
  if (b?.chart.updateDrawing(id, JSON.stringify(patch))) {
    save(newTextKey(id));
    refreshSelection();
    b.invalidate();
  }
}

export function deleteSelected(): void {
  const b = bound;
  if (!b) return;
  if (b.chart.deleteSelectedDrawing()) {
    save();
    refreshSelection();
    b.invalidate();
  }
}

export function removeDrawing(id: string): void {
  const b = bound;
  if (b?.chart.removeDrawing(id)) {
    save();
    refreshSelection();
    b.invalidate();
  }
}

export function selectDrawing(id: string): void {
  const b = bound;
  if (!b) return;
  b.chart.selectDrawing(id);
  refreshSelection();
  b.invalidate();
}

export function deselectDrawing(): void {
  bound?.chart.selectDrawing(null);
  state.setSelected(undefined);
  bound?.invalidate();
}

export function drawingById(id: string): DrawingJson | undefined {
  return bound?.chart.drawings().find((d) => d.id === id);
}

export function closeTextEdit(): void {
  newText = undefined;
  state.setTextEdit(undefined);
}

export function editText(id: string): void {
  state.setTextEdit(id);
}

/**
 * Sends a key the chart did not get because it lacks focus (tool shortcuts,
 * Delete, Esc). Returns true when the chart handled it.
 */
export function drawingKey(e: KeyboardEvent): boolean {
  const b = bound;
  if (!b) return false;
  const handled = b.chart.key(e.code, e.shiftKey, e.ctrlKey, e.altKey, e.metaKey);
  if (handled) b.invalidate();
  return handled;
}
