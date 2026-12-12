// Drawing state of the app: the active tool, toolbar toggles, the selected
// drawing, and persistence. The chart holds the drawings themselves; ChartView
// binds the mounted chart here (`bindDrawings`) and calls `pollDrawings` after
// every frame, which reads `takeDrawingChanges()` and saves what the user did.
import { batch, createRoot, createSignal } from "solid-js";
import {
  DRAWINGS_KEY,
  DRAWING_PREFS_KEY,
  entriesForSave,
  loadDrawings,
  parseDrawingPrefs,
  saveSymbolDrawings,
  type DrawingPrefs,
  type StoredDrawing,
} from "./storage";
import { groupOf } from "./tools";
import type { DrawingApi, DrawingJson, DrawingTool, MagnetMode } from "./types";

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
  /** What was stored for the symbol when it was loaded. */
  stored: StoredDrawing[];
  /** Ids of stored entries the engine refused (kept on save). */
  skipped: Set<string>;
}

let bound: Bound | undefined;

const state = createRoot(() => {
  const [tool, setTool] = createSignal<DrawingTool | null>(null);
  const [prefs, setPrefs] = createSignal<DrawingPrefs>(
    parseDrawingPrefs(storage?.getItem(DRAWING_PREFS_KEY) ?? null),
  );
  const [selected, setSelected] = createSignal<DrawingJson>();
  const [count, setCount] = createSignal(0);
  const [textEdit, setTextEdit] = createSignal<string>();
  const [readOnly, setReadOnly] = createSignal(false);
  return {
    tool,
    setTool,
    prefs,
    setPrefs,
    selected,
    setSelected,
    count,
    setCount,
    textEdit,
    setTextEdit,
    readOnly,
    setReadOnly,
  };
});

/** The active tool (`null` = cursor). */
export const activeTool = state.tool;
export const drawingPrefs = state.prefs;
/** The selected drawing (a copy, refreshed after every change). */
export const selectedDrawing = state.selected;
/** Number of drawings on the current symbol. */
export const drawingCount = state.count;
/** Id of a text drawing whose text is being edited. */
export const textEditId = state.textEdit;
/** True when a newer app version owns the stored drawings (nothing is saved). */
export const drawingsReadOnly = state.readOnly;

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

function save() {
  const b = bound;
  if (!b?.symbol) return;
  const current = b.chart.drawings();
  state.setCount(current.length);
  const entries = entriesForSave(current, b.stored, b.skipped);
  if (!saveSymbolDrawings(storage, b.symbol, entries)) {
    state.setReadOnly(!loadDrawings(storage).writable);
  }
}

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
  const prefix =
    globalThis.crypto?.randomUUID?.().slice(0, 8) ??
    Math.random().toString(36).slice(2, 10);
  chart.setDrawingIdPrefix(`${prefix}-`);
  applyPrefs();
  const t = state.tool();
  if (t) chart.setDrawingTool(t);
  return () => {
    if (bound !== b) return;
    bound = undefined;
    batch(() => {
      state.setSelected(undefined);
      state.setTextEdit(undefined);
    });
  };
}

/** Loads the drawings of `symbol` into the bound chart (symbol switch). */
export function loadSymbolDrawings(symbol: string): void {
  const b = bound;
  if (!b) return;
  const loaded = loadDrawings(storage);
  state.setReadOnly(!loaded.writable);
  const stored = loaded.data.symbols[symbol] ?? [];
  const res = b.chart.setDrawings(JSON.stringify(stored));
  b.symbol = symbol;
  b.stored = stored;
  b.skipped = new Set(
    res.skipped.map((s) => stored[s.index]?.id).filter((id): id is string => !!id),
  );
  if (res.skipped.length)
    console.warn("drawings: kept entries this version cannot show", res.skipped);
  batch(() => {
    state.setCount(b.chart.drawings().length);
    state.setSelected(undefined);
    state.setTextEdit(undefined);
  });
  b.invalidate();
}

/** Reads what the user changed on the chart; call after every frame. */
export function pollDrawings(): void {
  const b = bound;
  if (!b) return;
  const ch = b.chart.takeDrawingChanges();
  if (!ch) return;
  batch(() => {
    if (ch.created.length || ch.updated.length || ch.removed.length) save();
    if (ch.tool) {
      const t = b.chart.drawingTool() ?? null;
      state.setTool(t);
    }
    if (ch.hidden) {
      const hidden = b.chart.drawingsHidden();
      updatePrefs((p) => ({ ...p, hidden }));
    }
    for (const id of ch.created) {
      const d = b.chart.drawings().find((x) => x.id === id);
      if (d?.kind === "text") {
        b.chart.selectDrawing(id);
        state.setTextEdit(id);
      }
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
  updatePrefs((p) => ({ ...p, locked: !p.locked }));
}

export function toggleHideAll(): void {
  updatePrefs((p) => ({ ...p, hidden: !p.hidden }));
}

/** Removes every drawing of the current symbol. */
export function removeAllDrawings(): void {
  const b = bound;
  if (!b) return;
  b.chart.setDrawings("[]");
  b.stored = [];
  b.skipped = new Set();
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
    save();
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

export function deselectDrawing(): void {
  bound?.chart.selectDrawing(null);
  state.setSelected(undefined);
  bound?.invalidate();
}

export function drawingById(id: string): DrawingJson | undefined {
  return bound?.chart.drawings().find((d) => d.id === id);
}

export function closeTextEdit(): void {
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

// Another tab changed the drawings of the shown symbol: follow it.
globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  if (e.key !== DRAWINGS_KEY || !bound?.symbol) return;
  loadSymbolDrawings(bound.symbol);
});
