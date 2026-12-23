// Drawing state of the app: the active tool, toolbar toggles, the selected
// drawing, and persistence. The engines hold the drawings themselves; every ChartView
// binds its own (`bindDrawings`) and polls it after every frame, which reads
// `takeDrawingChanges()` and hands what the user did to the server sync (`sync.ts`, one
// per signed-in user, cached per user in localStorage). Changes from other devices arrive
// through `drawings_changed` on the market WebSocket and are shown via `apply`.
//
// Drawings belong to a symbol: a change on one chart is shown on every other chart of that
// symbol and saved once. Tool and toggles are shared by all charts; the selection is the
// active chart's, and that chart is what the actions below work on.
import {
  batch,
  createEffect,
  createMemo,
  createRoot,
  createSignal,
  on,
  type Accessor,
  type Setter,
} from "solid-js";
import { api } from "../api";
import { webLock } from "../api/client";
import { apiBase } from "../api/server";
import { currentUser } from "../auth/session";
import { marketStream } from "../market/stream";
import { applyChanges, diffDocs, type Doc } from "../history/changes";
import { recordStep, registerDomain } from "../history/store";
import type { ChartState } from "../state/chartState";
import { activeChart } from "../state/workspace";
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
import { drawingDefaults, rememberedKey, withRemembered } from "./remembered";
import {
  changesSettings,
  readSettings,
  settingsPatch,
  type DrawingSettings,
} from "./style";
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

/** A chart's engine as far as drawings go. */
interface Board {
  owner: ChartState;
  chart: DrawingApi;
  invalidate: () => void;
  symbol: Accessor<string | undefined>;
  setSymbol: Setter<string | undefined>;
  /** What was last shown or saved for the symbol (with skipped entries). */
  stored: StoredDrawing[];
  /** Ids of stored entries the engine refused (kept on save). */
  skipped: Set<string>;
  /** Its change is being saved: what other charts add meanwhile is merged there. */
  saving: boolean;
  selected: Accessor<DrawingJson | undefined>;
  setSelected: Setter<DrawingJson | undefined>;
  list: Accessor<DrawingJson[]>;
  setList: Setter<DrawingJson[]>;
  progress: Accessor<DrawingProgress | undefined>;
  setProgress: Setter<DrawingProgress | undefined>;
  zoomed: Accessor<boolean>;
  setZoomed: Setter<boolean>;
  problem: Accessor<SyncProblem | undefined>;
  setProblem: Setter<SyncProblem | undefined>;
}

const [boards, setBoards] = createSignal<readonly Board[]>([]);
const boardsOf = (symbol: string) => boards().filter((b) => b.symbol() === symbol);
const peersOf = (b: Board) =>
  boards().filter(
    (o) => o !== b && o.symbol() !== undefined && o.symbol() === b.symbol(),
  );
let bindings = 0;

/** Prefix of the ids this tab creates (the engines' and migrated drawings'). */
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
  const [textEdit, setTextEdit] = createSignal<string>();
  const [kinds, setKinds] = createSignal<ReadonlyMap<DrawingKind, KindInfo>>(new Map());
  const [confirmRemoveAll, setConfirmRemoveAll] = createSignal(false);
  /** The active chart's, while it is mounted. */
  const board = createMemo(() => boards().find((b) => b.owner === activeChart()));
  return {
    board,
    tool,
    setTool,
    prefs,
    setPrefs,
    textEdit,
    setTextEdit,
    kinds,
    setKinds,
    confirmRemoveAll,
    setConfirmRemoveAll,
  };
});

/** The active tool (`null` = cursor). */
export const activeTool = state.tool;
export const drawingPrefs = state.prefs;
/** The selected drawing (a copy, refreshed after every change). */
export const selectedDrawing = () => state.board()?.selected();
/** The drawings of the current symbol (copies), oldest first. */
export const drawingList = (): DrawingJson[] => state.board()?.list() ?? [];
/** Number of drawings on the current symbol. */
export const drawingCount = () => drawingList().length;
/** Id of a text drawing whose text is being edited. */
export const textEditId = state.textEdit;
/** What the engine knows about a kind (undefined until a chart is mounted). */
export const kindInfo = (kind: DrawingKind): KindInfo | undefined =>
  state.kinds().get(kind);
/** The drawing being created, from its first point on. */
export const drawingProgress = () => state.board()?.progress();
/** Whether "Zoom out" can go back to the view before the zoom tool. */
export const canZoomBack = () => state.board()?.zoomed() ?? false;
/** Why the drawings of a chart's symbol are not synced (only set on errors). */
export const drawingsSyncProblem = (chart: ChartState) =>
  boards()
    .find((b) => b.owner === chart)
    ?.problem();

/** A new note, callout or text: writing its text belongs to creating it. */
let newText: string | undefined;
const newTextKey = (id: string) => (id === newText ? `new ${id}` : undefined);

/** Records what turned `before` into the symbol's drawings as one undo step. */
function recordDrawings(
  symbol: string,
  before: readonly Doc[],
  after: readonly Doc[],
  key?: string,
) {
  const changes = diffDocs(before, after, drawingId);
  const label = describeChanges(changes);
  recordStep({ domain: "drawings", scope: symbol, label, changes, key });
}

function updatePrefs(fn: (p: DrawingPrefs) => DrawingPrefs) {
  const next = fn(state.prefs());
  state.setPrefs(next);
  try {
    storage?.setItem(DRAWING_PREFS_KEY, JSON.stringify(next));
  } catch {
    // ignore
  }
  for (const b of boards()) applyPrefs(b);
}

function applyPrefs(b: Board) {
  const p = state.prefs();
  b.chart.setMagnet(p.magnet);
  b.chart.setStayInDrawingMode(p.stay);
  b.chart.setDrawingsLocked(p.locked);
  b.chart.setDrawingsHidden(p.hidden);
  b.invalidate();
}

/** The style last used for each kind (`remembered.ts`), as text. */
let rememberedStyles: string | null = null;
const stylesKey = () => rememberedKey(currentUser()?.id, apiBase());

function giveDefaults(b: Board) {
  b.chart.setDrawingDefaults(drawingDefaults(rememberedStyles, state.kinds()));
}

/** Reads the remembered styles of the user again: new drawings on every chart get them. */
function loadStyles() {
  try {
    rememberedStyles = storage?.getItem(stylesKey()) ?? null;
  } catch {
    rememberedStyles = null;
  }
  boards().forEach(giveDefaults);
}

/** New drawings of `kind` start with `settings` (`undefined`: with the kind's default). */
function rememberStyle(kind: DrawingKind, settings: DrawingSettings | undefined) {
  let stored = rememberedStyles;
  try {
    // Another tab may have remembered other kinds meanwhile.
    stored = storage?.getItem(stylesKey()) ?? stored;
  } catch {
    // ignore
  }
  rememberedStyles = withRemembered(stored, kind, settings);
  try {
    if (rememberedStyles !== null) storage?.setItem(stylesKey(), rememberedStyles);
  } catch {
    // Full or blocked: remembered until the tab is closed.
  }
  boards().forEach(giveDefaults);
}

createRoot(() => createEffect(on(() => currentUser()?.id, loadStyles)));
globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  if (e.key === null || e.key === stylesKey()) loadStyles();
});

function refreshSelection(b: Board) {
  const id = b.chart.selectedDrawing();
  const d = id ? b.chart.drawings().find((x) => x.id === id) : undefined;
  b.setSelected(d ? structuredClone(d) : undefined);
}

function store(symbol: string, list: StoredDrawing[], undo = false) {
  if (sync) sync.edited(symbol, list, undo);
  else pendingEdits.set(symbol, list);
}

/** Gives `symbol` these drawings: on every chart that shows it, and saved. */
function replaceDrawings(symbol: string, list: StoredDrawing[], undo = false) {
  for (const b of boardsOf(symbol)) show(b, list, true);
  store(symbol, list, undo);
}

/** Saves what the user changed on `b`, as one undo step, and shows it on the others. */
function save(b: Board, key?: string) {
  const symbol = b.symbol();
  if (!symbol) return;
  const peers = peersOf(b);
  // What was drawn on them since their last frame would be lost when they show this list.
  b.saving = true;
  for (const p of peers) if (!p.saving) poll(p);
  b.saving = false;
  const current = b.chart.drawings();
  recordDrawings(symbol, b.list() as unknown as Doc[], current as unknown as Doc[], key);
  let entries = entriesForSave(current, b.stored, b.skipped);
  const latest = peers[0]?.stored;
  if (latest && !drawingsEqual(latest, b.stored)) {
    entries = applyChanges(
      latest,
      diffDocs(b.stored, entries, drawingId),
      drawingId,
    ).list;
    show(b, entries, true);
  } else {
    b.setList(structuredClone(current));
    b.stored = entries;
  }
  for (const p of peers) if (!p.saving) show(p, entries, true);
  store(symbol, entries);
}

/**
 * Shows `list` on a chart. `keep`: the same symbol changed (merge, another chart or
 * another device), so the selection and an open text editor survive when their drawing
 * still exists.
 */
function show(b: Board, list: StoredDrawing[], keep: boolean) {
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
    b.setList(structuredClone(shown));
    // Setting the drawings also drops one that was half drawn.
    b.setProgress(b.chart.drawingProgress());
    if (keep) refreshSelection(b);
    else b.setSelected(undefined);
    const text = state.textEdit();
    if (b === state.board() && (!keep || (text && !ids.has(text))))
      state.setTextEdit(undefined);
  });
  b.invalidate();
}

// Undo and redo of the drawings of the symbol on the active chart.
registerDomain("drawings", {
  shown: (step) => step.scope !== undefined && step.scope === state.board()?.symbol(),
  flush: () => boards().forEach(poll),
  unfinished: () => drawingProgress() !== undefined,
  drop: () => cancelDrawing(),
  apply: (step, changes) => {
    const b = state.board();
    const symbol = b?.symbol();
    if (!b || !symbol || step.scope !== symbol) return [];
    const now = entriesForSave(b.chart.drawings(), b.stored, b.skipped);
    const r = applyChanges(now, changes, drawingId);
    if (r.applied.length) replaceDrawings(symbol, r.list, true);
    return r.applied;
  },
});

// "Lock all" and "Hide all" belong to this device, not to a symbol.
type Toggle = "locked" | "hidden";
registerDomain("drawing-toggles", {
  shown: () => state.board()?.symbol() !== undefined,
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
function openSymbol(b: Board, symbol: string) {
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
            for (const b of boardsOf(symbol))
              if (!drawingsEqual(list, b.stored)) show(b, list, true);
          },
          problem: (symbol, p) => {
            for (const b of boardsOf(symbol)) b.setProblem(p);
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
      for (const b of boards()) {
        const symbol = b.symbol();
        if (symbol) openSymbol(b, symbol);
      }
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
  for (const b of boards()) b.setProblem(undefined);
}

/**
 * Another chart became the active one: this one keeps no selection and nothing half
 * drawn, which only the active chart shows and undoes. The tool stays, it is shared.
 */
function leaveBoard(b: Board) {
  // What was finished a moment ago is saved, also as an undo step.
  poll(b);
  b.chart.selectDrawing(null);
  // Setting the tool again is what drops the unfinished drawing.
  b.chart.setDrawingTool(state.tool());
  batch(() => {
    b.setSelected(undefined);
    b.setProgress(undefined);
    closeTextEdit();
  });
  b.invalidate();
}

createRoot(() =>
  createEffect(
    on(state.board, (_, last) => {
      if (last && last !== state.board() && boards().includes(last)) leaveBoard(last);
    }),
  ),
);

createRoot(() =>
  createEffect(
    on(currentUser, (user) => {
      if (user?.id === syncUser) return;
      if (user) startSync(user.id);
      else {
        stopSync();
        // Never show one user's drawings to another.
        for (const b of boards()) show(b, [], false);
      }
    }),
  ),
);

// Back online or in the foreground: compare versions and save what is unsaved.
globalThis.addEventListener?.("online", () => void sync?.resync());
globalThis.document?.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") void sync?.resync();
});

/** What a chart's view does with its drawings. */
export interface DrawingBinding {
  /** Shows the drawings of `symbol` (symbol switch). */
  load(symbol: string): void;
  /** Reads what the user changed on the chart; call after every frame. */
  poll(): void;
  /** Detaches the engine. */
  unbind(): void;
}

/** Attaches the mounted engine of `owner`. Call `load` when the symbol is known. */
export function bindDrawings(
  owner: ChartState,
  chart: DrawingApi,
  invalidate: () => void,
): DrawingBinding {
  const [symbol, setSymbol] = createSignal<string>();
  const [selected, setSelected] = createSignal<DrawingJson>();
  const [list, setList] = createSignal<DrawingJson[]>([]);
  const [progress, setProgress] = createSignal<DrawingProgress>();
  const [zoomed, setZoomed] = createSignal(false);
  const [problem, setProblem] = createSignal<SyncProblem>();
  const b: Board = {
    owner,
    chart,
    invalidate,
    symbol,
    setSymbol,
    stored: [],
    skipped: new Set(),
    saving: false,
    selected,
    setSelected,
    list,
    setList,
    progress,
    setProgress,
    zoomed,
    setZoomed,
    problem,
    setProblem,
  };
  // Charts count their drawings on their own, so each needs a prefix of its own.
  chart.setDrawingIdPrefix(`${idPrefix}-${++bindings}-`);
  state.setKinds(new Map(chart.drawingKinds().map((k) => [k.kind, k])));
  applyPrefs(b);
  giveDefaults(b);
  const t = state.tool();
  if (t) chart.setDrawingTool(t);
  setBoards((all) => [...all, b]);
  return {
    load: (next) => load(b, next),
    poll: () => poll(b),
    unbind() {
      const wasActive = b === state.board();
      const last = b.symbol();
      batch(() => {
        setBoards((all) => all.filter((o) => o !== b));
        if (wasActive) state.setTextEdit(undefined);
      });
      if (last !== undefined) closeSymbol(last);
    },
  };
}

/** No chart shows `symbol` any more: other devices' changes can wait until one does. */
function closeSymbol(symbol: string) {
  if (!boardsOf(symbol).length) sync?.close(symbol);
}

function load(b: Board, symbol: string): void {
  const last = b.symbol();
  // What was drawn a moment ago still belongs to the last symbol.
  if (last !== undefined && last !== symbol) poll(b);
  b.setSymbol(symbol);
  b.setProblem(undefined);
  openSymbol(b, symbol);
  if (last !== undefined) closeSymbol(last);
}

function poll(b: Board): void {
  b.setZoomed(b.chart.canZoomBack());
  const ch = b.chart.takeDrawingChanges();
  if (!ch) return;
  batch(() => {
    const written = ch.created.find((id) => {
      const kind = b.chart.drawings().find((d) => d.id === id)?.kind;
      return kind !== undefined && WRITES_TEXT.has(kind);
    });
    if (written) newText = written;
    if (ch.created.length || ch.updated.length || ch.removed.length)
      save(b, written && newTextKey(written));
    if (ch.tool) {
      const tool = b.chart.drawingTool() ?? null;
      // Picked with a shortcut.
      if (tool) rememberTool(tool);
      setTool(tool, b);
    }
    if (ch.progress) b.setProgress(b.chart.drawingProgress());
    if (ch.hidden) {
      const hidden = b.chart.drawingsHidden();
      if (hidden !== state.prefs().hidden) recordToggle("hidden", hidden);
      setToggle("hidden", hidden);
    }
    if (written) {
      b.chart.selectDrawing(written);
      state.setTextEdit(written);
    }
    refreshSelection(b);
  });
}

/** All charts have the same tool; `from` has it already. */
function setTool(tool: DrawingTool | null, from?: Board): void {
  state.setTool(tool);
  for (const b of boards()) {
    if (b === from) continue;
    b.chart.setDrawingTool(tool);
    b.invalidate();
  }
}

/** The toolbar group of `tool` shows it from now on, also after a reload. */
function rememberTool(tool: DrawingTool) {
  const g = groupOf(tool);
  if (g && state.prefs().last[g.id] !== tool)
    updatePrefs((p) => ({ ...p, last: { ...p.last, [g.id]: tool } }));
}

/** Picks a tool (`null` = cursor) and remembers it for its toolbar group. */
export function pickTool(tool: DrawingTool | null): void {
  if (tool) rememberTool(tool);
  setTool(tool);
}

/** Ends the path or polyline being drawn. */
export function finishDrawing(): void {
  const b = state.board();
  if (b?.chart.finishDrawing()) b.invalidate();
}

/** Drops the drawing being created and goes back to the cursor (like `Esc`). */
export function cancelDrawing(): void {
  const b = state.board();
  if (b?.chart.cancelDrawing()) b.invalidate();
}

/** Back to the view before the zoom tool's last box. */
export function zoomBack(): void {
  const b = state.board();
  if (b?.chart.zoomBack()) b.invalidate();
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
  const b = state.board();
  const symbol = b?.symbol();
  if (!b || !symbol) return;
  boardsOf(symbol).forEach(poll);
  // Also the entries this version cannot show.
  recordDrawings(symbol, entriesForSave(b.chart.drawings(), b.stored, b.skipped), []);
  replaceDrawings(symbol, []);
}

/**
 * Applies a JSON merge patch to the selected drawing and saves. A new style is also what
 * the next drawing of the kind starts with.
 */
export function patchSelected(patch: Record<string, unknown>): void {
  const b = state.board();
  const d = b?.selected();
  if (!b || !d) return;
  if (b.chart.updateDrawing(d.id, JSON.stringify(patch))) {
    save(b);
    refreshSelection(b);
    const info = kindInfo(d.kind);
    if (info && changesSettings(info, patch))
      rememberStyle(d.kind, readSettings(info, b.selected()));
    b.invalidate();
  }
}

/** The style settings of the selected drawing, for a template. */
export function selectedSettings(): DrawingSettings | undefined {
  const d = selectedDrawing();
  const info = d && kindInfo(d.kind);
  return info && readSettings(info, d);
}

/** Whether the selected drawing is locked, on its own or with all others. */
export const selectedIsLocked = (): boolean =>
  !!selectedDrawing()?.locked || state.prefs().locked;

/**
 * Gives the selected drawing the settings of a template of its kind as one undo step, or
 * the kind's defaults (`undefined`). New drawings of the kind start with them too. False
 * when the selected drawing is locked or of another kind.
 */
export function applyDrawingSettings(kind: DrawingKind, raw: unknown): boolean {
  const b = state.board();
  const d = b?.selected();
  const info = kindInfo(kind);
  if (!b || !info || d?.kind !== kind || selectedIsLocked()) return false;
  const settings = readSettings(info, raw);
  if (!b.chart.updateDrawing(d.id, JSON.stringify(settingsPatch(info, settings))))
    return false;
  save(b);
  refreshSelection(b);
  rememberStyle(kind, raw === undefined ? undefined : settings);
  b.invalidate();
  return true;
}

export function patchDrawing(id: string, patch: Record<string, unknown>): void {
  const b = state.board();
  if (b?.chart.updateDrawing(id, JSON.stringify(patch))) {
    save(b, newTextKey(id));
    refreshSelection(b);
    b.invalidate();
  }
}

export function deleteSelected(): void {
  const b = state.board();
  if (!b) return;
  if (b.chart.deleteSelectedDrawing()) {
    save(b);
    refreshSelection(b);
    b.invalidate();
  }
}

export function removeDrawing(id: string): void {
  const b = state.board();
  if (b?.chart.removeDrawing(id)) {
    save(b);
    refreshSelection(b);
    b.invalidate();
  }
}

export function selectDrawing(id: string): void {
  const b = state.board();
  if (!b) return;
  b.chart.selectDrawing(id);
  refreshSelection(b);
  b.invalidate();
}

export function deselectDrawing(): void {
  const b = state.board();
  if (!b) return;
  b.chart.selectDrawing(null);
  b.setSelected(undefined);
  b.invalidate();
}

export function drawingById(id: string): DrawingJson | undefined {
  return state
    .board()
    ?.chart.drawings()
    .find((d) => d.id === id);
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
  const b = state.board();
  if (!b) return false;
  const handled = b.chart.key(e.code, e.shiftKey, e.ctrlKey, e.altKey, e.metaKey);
  if (handled) b.invalidate();
  return handled;
}
