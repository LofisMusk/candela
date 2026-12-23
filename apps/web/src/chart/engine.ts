// Loads candela-wasm (built into src/wasm-pkg by `pnpm wasm`) and wires a chart
// to a canvas: pointer, wheel, Safari gesture and key events, resize and an
// on-demand render loop.
//
// The package is found through `import.meta.glob`, which is simply empty when it
// has not been built, so typechecking and `vite build` do not need Rust. Vite
// bundles the JS glue and emits the .wasm as an asset. The interfaces below
// mirror the generated candela_wasm.d.ts; Pine results (typed `any` there) are
// cast to the contract in ../pine/types.ts.
import type { CrosshairApi } from "./crosshairLink";
import type { DrawingApi } from "../drawings/types";
import type { CompareTarget } from "./compareFeed";
import type { AppearanceColors } from "./look";
import type { PriceScaleApi } from "./priceScale";
import type { TradingLineEvent } from "../paper/lines";
import type { PracticeEngine } from "../paper/practice";
import type { RunStrategyResult, TradeMarkerJson } from "../strategy/types";
import type {
  AddIndicatorResult,
  BuiltinIndicator,
  DataRequest,
  IndicatorState,
  PineCompileResult,
  PineImport,
  PineLog,
  PineRequestsResult,
  PineUpgradeResult,
  PineDrawings,
} from "../pine/types";

// Price scale: crates/AGENTS.md, "TypeScript contract: price scale" (priceScale.ts).
/** Bar replay (crates/AGENTS.md, "TypeScript contract: bar replay"). */
export interface ReplayApi {
  startReplay(time: number): void;
  /** Goes on to another chart's replay time, bar by bar. */
  followReplay(time: number): void;
  stopReplay(): void;
  replay(): { time: number; canStep: boolean; waiting: boolean } | undefined;
  stepReplay(): boolean;
  replayTimeAt(x: number): number | undefined;
  setPickingReplay(picking: boolean): void;
  /** The symbol's bars on the chart (flat), in a replay without later ones. */
  sourceBars(): Float64Array;
}

export interface CandelaChart
  extends DrawingApi, PriceScaleApi, CompareTarget, ReplayApi, CrosshairApi {
  free(): void;
  addIndicator(source: string, inputsJson: string): AddIndicatorResult;
  removeIndicator(id: number): boolean;
  setIndicatorInputs(id: number, inputsJson: string): boolean;
  setIndicatorVisible(id: number, visible: boolean): boolean;
  indicators(): IndicatorState[];
  /** `log.*()` messages of an indicator, oldest first; `null` for an unknown id. */
  indicatorLogs(id: number): PineLog[] | null;
  /** Pine drawing objects after the indicator's last update; null for an unknown id. */
  indicatorDrawings(id: number): PineDrawings | null;
  /** Tooltip of the Pine label or table cell at (x, y) (CSS px); the chart shows it itself. */
  pineTooltipAt(x: number, y: number): string | undefined;
  /** Status line hit (CSS px). */
  indicatorAt(x: number, y: number): number | undefined;
  /** CSS cursor for the pointer at (x, y). */
  cursorAt(x: number, y: number): string;
  setScriptContext(json: string): void;
  // Requested data (crates/AGENTS.md, "TypeScript contract: requested data").
  pendingRequests(): DataRequest[];
  requestedSeries(): DataRequest[];
  setRequestBars(
    symbol: string,
    timeframe: string,
    flat: Float64Array,
    lastForming: boolean,
  ): boolean;
  updateRequestBar(
    symbol: string,
    timeframe: string,
    t: number,
    o: number,
    h: number,
    l: number,
    c: number,
    v: number,
    confirmed: boolean,
  ): boolean;
  setRequestError(symbol: string, timeframe: string, message: string): boolean;
  setRequestSymbolInfo(symbol: string, json: string): void;
  clearRequestData(): void;
  // Trading overlays (crates/AGENTS.md, "TypeScript contract: trading overlays").
  /** `TradingLineJson[]`; throws for invalid entries (nothing changes then). */
  setTradingLines(json: string): void;
  /** Take semantics, oldest first; poll once per frame. */
  takeTradingLineEvents(): TradingLineEvent[];
  setTickSize(tick?: number | null): void;
  // View and status lines (crates/AGENTS.md, "TypeScript contract: view and status lines").
  /** Price at a y position (CSS px) in the price pane. */
  priceAt(y: number): number;
  setNewerAvailable(newer: boolean): void;
  wantsHistoryAfter(): number | undefined;
  appendBars(data: Float64Array, reachedLatest: boolean): number;
  newerRequestFailed(): void;
  /** Take semantics: the user asked for the latest bar while a window is shown. */
  takeLatestRequest(): boolean;
  viewEnd(): ViewEnd | undefined;
  scrollToViewEnd(time: number): void;
  centerOnTime(time: number): void;
  /** The part of time on the chart, for charts that follow it. */
  viewSpan(): ViewSpan | undefined;
  /**
   * Goes to the `ViewSpan` of another chart: the same stretch of time with `sameInterval`,
   * else the same time at the right edge. Bars loaded later put it right.
   */
  followView(
    from: number,
    to: number,
    bars: number,
    space: number,
    live: boolean,
    sameInterval: boolean,
  ): void;
  /** Take semantics: the user moved the view along the time axis. */
  takeViewMove(): boolean;
  /** Area of the title in the status line (CSS px). */
  titleRect(): StatusRow["rect"] | undefined;
  /** Whether a press there is for the title: ask before `pointerDown`. */
  titleAt(x: number, y: number): boolean;
  setVolume(listed: boolean, visible: boolean): void;
  statusRows(): StatusRow[];
  /** `TradeMarkerJson[]`; throws for invalid entries. */
  setTradeMarkers(json: string): void;
  clearTradeMarkers(): void;
  /** Older bars, oldest first; returns how many were added (0 = start of history). */
  prependBars(data: Float64Array): number;
  /** Time of the first bar when older bars are needed (once per request). */
  wantsHistoryBefore(): number | undefined;
  historyRequestFailed(): void;
  backend(): string;
  fit(): void;
  resetView(): void;
  /** Shows bars from `fromMs` (UTC) to the latest one; fits all if before the first bar. */
  showSince(fromMs: number): void;
  needsRender(): boolean;
  nextDeadline(): number | undefined;
  pinch(cx: number, cy: number, scale: number): void;
  pointerCancel(id: number): void;
  /** Trailing modifiers: Shift constrains drawings, Mod toggles the magnet. */
  pointerDown(
    id: number,
    type: string,
    button: number,
    x: number,
    y: number,
    t: number,
    ...mods: Modifiers
  ): void;
  pointerLeave(): void;
  pointerMove(
    id: number,
    type: string,
    x: number,
    y: number,
    t: number,
    ...mods: Modifiers
  ): void;
  pointerUp(
    id: number,
    type: string,
    button: number,
    x: number,
    y: number,
    t: number,
    ...mods: Modifiers
  ): void;
  render(): boolean;
  /** Draws even if nothing changed; the canvas can be copied in the same task only. */
  redraw(): boolean;
  resize(cssWidth: number, cssHeight: number, dpr: number): void;
  setAppleKeymap(apple: boolean): void;
  setBars(data: Float64Array): void;
  // Chart type and appearance (crates/AGENTS.md, same name; look.ts).
  /** `ChartTypeJson`; throws for an unknown type. */
  setChartType(json: string): void;
  /** Why the type cannot be shown (too many bricks); the status line shows it too. */
  chartTypeError(): string | undefined;
  /** `AppearanceJson`; throws for an invalid colour. */
  setAppearance(json: string): void;
  setPricePrecision(decimals?: number | null): void;
  setTheme(theme: string): void;
  setTitle(title: string): void;
  tick(nowMs: number): void;
  updateLastBar(
    t: number,
    o: number,
    h: number,
    l: number,
    c: number,
    v: number,
    /** The bar's final update: indicators run its confirmed close. */
    closed?: boolean,
  ): boolean;
  wheel(
    x: number,
    y: number,
    dx: number,
    dy: number,
    shift: boolean,
    ctrl: boolean,
    alt: boolean,
    meta: boolean,
  ): void;
}

/** Where the view ends: last instant of the bar at the right edge. */
export interface ViewEnd {
  time: number;
  /** The latest bar is on screen and the view follows new bars. */
  live: boolean;
}

/** The part of time on a chart. */
export interface ViewSpan {
  /** Time at the left edge (UTC ms). */
  from: number;
  /** Time at the right edge; when `live`, the time of the latest bar. */
  to: number;
  /** Bars that fit between the edges. */
  bars: number;
  /** Empty bars right of the latest one. */
  space: number;
  live: boolean;
}

/** A status line at the top left of a pane, with its area in CSS px. */
export type StatusRow = {
  rect: { x: number; y: number; w: number; h: number };
  visible: boolean;
} & (
  { kind: "volume" } | { kind: "compare"; id: number } | { kind: "indicator"; id: number }
);

/** shiftKey, ctrlKey, altKey, metaKey. */
type Modifiers = [shift?: boolean, ctrl?: boolean, alt?: boolean, meta?: boolean];
const mods = (e: MouseEvent): Modifiers => [e.shiftKey, e.ctrlKey, e.altKey, e.metaKey];

interface WasmModule {
  appearanceColors(json: string, theme: string): AppearanceColors;
  default: (input?: unknown) => Promise<unknown>;
  createChart: (canvas: HTMLCanvasElement) => Promise<CandelaChart>;
  compilePine: (source: string) => PineCompileResult;
  upgradePine: (source: string) => PineUpgradeResult;
  setPineLibraries: (json: string) => number;
  pineImports: (source: string) => PineImport[];
  listBuiltinIndicators: () => BuiltinIndicator[];
  builtinIndicatorSource: (id: string) => string | undefined;
  runStrategy: (
    source: string,
    inputsJson: string,
    flatBars: Float64Array,
    contextJson: string,
    propsJson?: string | null,
    requestDataJson?: string | null,
    replayTime?: number | null,
  ) => RunStrategyResult;
  pineRequests: (
    source: string,
    inputsJson: string,
    contextJson: string,
    lastBarTime?: number | null,
  ) => PineRequestsResult;
  tradeMarkersFromFills: (json: string) => TradeMarkerJson[];
  formatAlertMessage: (template: string, placeholdersJson: string) => string;
  previewTimeframe: PineEngine["previewTimeframe"];
  PracticeAccount: new (configJson: string) => PracticeEngine;
}

/** Pine functions that need no chart (editor diagnostics, the built-in library). */
export interface PineEngine {
  compilePine(source: string): PineCompileResult;
  /** The automatic v4/v5 → v6 upgrade that compilePine applies, as source. */
  upgradePine(source: string): PineUpgradeResult;
  /**
   * Library sources `import` resolves to in every later compile (here and on
   * the chart): `{ "owner/Name/version": source }`. Replaces the previous set.
   */
  setPineLibraries(json: string): number;
  /** The `import` statements of a source (also one that does not compile). */
  pineImports(source: string): PineImport[];
  listBuiltinIndicators(): BuiltinIndicator[];
  builtinIndicatorSource(id: string): string | undefined;
  /**
   * Backtest; throws only for malformed JSON or a bar array not a multiple of 6.
   * `requestDataJson` carries the series of the script's `request.*` calls.
   */
  runStrategy(
    source: string,
    inputsJson: string,
    flatBars: Float64Array,
    contextJson: string,
    requestDataJson?: string,
    /** Hides requested bars that closed after it; `flatBars` has to end there already. */
    replayTime?: number,
  ): RunStrategyResult;
  /** The series a script requests (`request.security`), found by a dry run. */
  pineRequests(
    source: string,
    inputsJson: string,
    contextJson: string,
    lastBarTime?: number,
  ): PineRequestsResult;
  /** The report's fills as chart markers. */
  tradeMarkersFromFills(fillsJson: string): TradeMarkerJson[];
  /** Expands `{{...}}` placeholders of an alert message (docs/pine.md#message-placeholders). */
  formatAlertMessage(template: string, placeholdersJson: string): string;
  /**
   * Bars of `target` built from bars of a smaller timeframe, for a market with this
   * IANA timezone and session; undefined when they cannot be built from them.
   */
  previewTimeframe(
    flat: Float64Array,
    base: string,
    target: string,
    timezone: string,
    session: string,
  ): Float64Array | undefined;
  /** What every colour of an `AppearanceJson` is in a theme. */
  appearanceColors(json: string, theme: string): AppearanceColors;
  /** The account of a bar replay with these settings (`PaperAccountConfig`); throws. */
  openPractice(configJson: string): PracticeEngine;
}

const packages = import.meta.glob<WasmModule>("../wasm-pkg/candela_wasm.js");
let modulePromise: Promise<WasmModule> | undefined;

/** Thrown when src/wasm-pkg has not been built. */
export class EngineMissingError extends Error {
  constructor() {
    super("Chart engine not built. Run `pnpm wasm` in apps/web.");
  }
}

function loadModule(): Promise<WasmModule> {
  const load = packages["../wasm-pkg/candela_wasm.js"];
  if (!load) return Promise.reject(new EngineMissingError());
  modulePromise ??= (async () => {
    const mod = await load();
    await mod.default();
    return mod;
  })().catch((err: unknown) => {
    modulePromise = undefined;
    throw err;
  });
  return modulePromise;
}

/** Loads the engine (once) and returns its Pine functions. */
export async function loadPine(): Promise<PineEngine> {
  const mod = await loadModule();
  return {
    compilePine: (source) => mod.compilePine(source),
    upgradePine: (source) => mod.upgradePine(source),
    setPineLibraries: (json) => mod.setPineLibraries(json),
    pineImports: (source) => mod.pineImports(source),
    listBuiltinIndicators: () => mod.listBuiltinIndicators(),
    builtinIndicatorSource: (id) => mod.builtinIndicatorSource(id),
    runStrategy: (source, inputs, bars, ctx, requestData, replayTime) =>
      mod.runStrategy(
        source,
        inputs,
        bars,
        ctx,
        undefined,
        requestData ?? "",
        replayTime,
      ),
    pineRequests: (source, inputs, ctx, lastBarTime) =>
      mod.pineRequests(source, inputs, ctx, lastBarTime),
    tradeMarkersFromFills: (json) => mod.tradeMarkersFromFills(json),
    formatAlertMessage: (template, json) => mod.formatAlertMessage(template, json),
    previewTimeframe: (flat, base, target, tz, session) =>
      mod.previewTimeframe(flat, base, target, tz, session),
    appearanceColors: (json, theme) => mod.appearanceColors(json, theme),
    openPractice: (configJson) => new mod.PracticeAccount(configJson),
  };
}

export interface MountOptions {
  /** Runs after every frame (history paging polls the chart here). */
  afterRender?: (chart: CandelaChart) => void;
  /** A click or tap that did not move (status line hits). CSS px. */
  onTap?: (x: number, y: number, e: PointerEvent) => void;
  /** The same on the title in the status line, instead of `onTap`. */
  onTitle?: () => void;
  /** The mouse moved over the canvas without a button pressed. CSS px. */
  onHover?: (x: number, y: number) => void;
  /** Right click with a mouse (chart context menu). CSS px. */
  onContextMenu?: (x: number, y: number, e: MouseEvent) => void;
}

/** A press shorter and smaller than this is a tap, not a pan. */
const TAP_SLOP_PX = 5;
const TAP_MAX_MS = 500;

export interface MountedChart {
  chart: CandelaChart;
  /** Ask for a frame (after setBars/updateLastBar/setTheme...). */
  invalidate(): void;
  /** Copies what the chart shows right now; undefined when it could not be drawn. */
  capture(): HTMLCanvasElement | undefined;
  dispose(): void;
}

const isApple =
  /Mac|iPhone|iPad/.test(navigator.platform) || /Mac OS X/.test(navigator.userAgent);

/** Creates a chart on `canvas` and attaches every input handler. */
export async function mountChart(
  canvas: HTMLCanvasElement,
  options: MountOptions = {},
): Promise<MountedChart> {
  const mod = await loadModule();
  const chart = await mod.createChart(canvas);
  chart.setAppleKeymap(isApple);
  chart.resize(canvas.clientWidth, canvas.clientHeight, devicePixelRatio);

  let disposed = false;
  let frame = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const draw = () => {
    frame = 0;
    if (disposed) return;
    chart.tick(performance.now());
    try {
      chart.render();
    } catch (err) {
      console.error("chart render failed", err);
    }
    options.afterRender?.(chart);
    // Timers (touch long press) need a tick even when nothing moves.
    const deadline = chart.nextDeadline();
    clearTimeout(timer);
    if (deadline !== undefined) {
      timer = setTimeout(invalidate, Math.max(0, deadline - performance.now()));
    }
  };
  const invalidate = () => {
    if (!frame && !disposed) frame = requestAnimationFrame(draw);
  };

  const ac = new AbortController();
  const on = <K extends keyof HTMLElementEventMap>(
    type: K,
    fn: (e: HTMLElementEventMap[K]) => void,
    opts: AddEventListenerOptions = {},
  ) =>
    canvas.addEventListener(
      type,
      (e) => {
        fn(e);
        invalidate();
      },
      { ...opts, signal: ac.signal },
    );

  canvas.style.touchAction = "none";
  canvas.tabIndex = 0;
  const presses = new Map<number, { x: number; y: number; t: number; title: boolean }>();
  let multiTouch = false; // a pinch is never a tap
  let cursor = "";
  const setCursor = (x: number, y: number) => {
    const c = chart.cursorAt(x, y);
    if (c !== cursor) canvas.style.cursor = cursor = c;
  };
  on("pointerdown", (e) => {
    if (presses.size > 0) multiTouch = true;
    // Asked now: this press may end a drawing, and the tool with it.
    const title = chart.titleAt(e.offsetX, e.offsetY);
    presses.set(e.pointerId, { x: e.offsetX, y: e.offsetY, t: e.timeStamp, title });
    canvas.setPointerCapture(e.pointerId);
    canvas.focus({ preventScroll: true });
    chart.pointerDown(
      e.pointerId,
      e.pointerType,
      e.button,
      e.offsetX,
      e.offsetY,
      e.timeStamp,
      ...mods(e),
    );
  });
  on("pointermove", (e) => {
    // Coalesced events keep fast drags smooth without extra frames. The list
    // can be empty (untrusted events, some browsers): then use the event itself.
    const coalesced = e.getCoalescedEvents?.() ?? [];
    for (const p of coalesced.length ? coalesced : [e]) {
      chart.pointerMove(
        p.pointerId,
        p.pointerType,
        p.offsetX,
        p.offsetY,
        p.timeStamp,
        ...mods(e),
      );
    }
    if (e.pointerType === "mouse") {
      setCursor(e.offsetX, e.offsetY);
      if (e.buttons === 0) options.onHover?.(e.offsetX, e.offsetY);
    }
  });
  on("pointerup", (e) => {
    chart.pointerUp(
      e.pointerId,
      e.pointerType,
      e.button,
      e.offsetX,
      e.offsetY,
      e.timeStamp,
      ...mods(e),
    );
    const p = presses.get(e.pointerId);
    presses.delete(e.pointerId);
    const wasMulti = multiTouch;
    if (presses.size === 0) multiTouch = false;
    if (
      p &&
      !wasMulti &&
      presses.size === 0 &&
      e.button <= 0 &&
      Math.hypot(e.offsetX - p.x, e.offsetY - p.y) < TAP_SLOP_PX &&
      e.timeStamp - p.t < TAP_MAX_MS
    ) {
      if (p.title) options.onTitle?.();
      else options.onTap?.(e.offsetX, e.offsetY, e);
    }
    if (e.pointerType === "mouse") setCursor(e.offsetX, e.offsetY);
  });
  on("pointercancel", (e) => {
    presses.delete(e.pointerId);
    if (presses.size === 0) multiTouch = false;
    chart.pointerCancel(e.pointerId);
  });
  on("pointerleave", (e) => {
    if (e.pointerType === "mouse") chart.pointerLeave();
  });
  on(
    "wheel",
    (e) => {
      e.preventDefault();
      const k = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? canvas.clientHeight : 1;
      chart.wheel(
        e.offsetX,
        e.offsetY,
        e.deltaX * k,
        e.deltaY * k,
        e.shiftKey,
        e.ctrlKey,
        e.altKey,
        e.metaKey,
      );
    },
    { passive: false },
  );
  canvas.addEventListener(
    "contextmenu",
    (e) => {
      if (!options.onContextMenu) return;
      e.preventDefault();
      options.onContextMenu(e.offsetX, e.offsetY, e);
    },
    { signal: ac.signal },
  );
  on("keydown", (e) => {
    if (chart.key(e.code, e.shiftKey, e.ctrlKey, e.altKey, e.metaKey)) e.preventDefault();
  });
  // Safari trackpad pinch (not delivered as ctrl+wheel there).
  let lastScale = 1;
  canvas.addEventListener(
    "gesturestart",
    (e) => {
      e.preventDefault();
      lastScale = 1;
    },
    { signal: ac.signal },
  );
  canvas.addEventListener(
    "gesturechange",
    (e) => {
      e.preventDefault();
      const g = e as Event & { scale: number; clientX: number; clientY: number };
      const r = canvas.getBoundingClientRect();
      chart.pinch(g.clientX - r.left, g.clientY - r.top, g.scale / lastScale);
      lastScale = g.scale;
      invalidate();
    },
    { signal: ac.signal },
  );

  const ro = new ResizeObserver(() => {
    chart.resize(canvas.clientWidth, canvas.clientHeight, devicePixelRatio);
    // A new size clears the canvas. This runs after the frame's callbacks and before it is
    // painted, so waiting for the next frame would show an empty chart in between.
    cancelAnimationFrame(frame);
    draw();
  });
  ro.observe(canvas);

  invalidate();
  return {
    chart,
    invalidate,
    capture() {
      // A changed surface (resize, lost context) is set up again by the first try.
      if (disposed || !(chart.redraw() || chart.redraw())) return undefined;
      const copy = document.createElement("canvas");
      copy.width = canvas.width;
      copy.height = canvas.height;
      copy.getContext("2d")?.drawImage(canvas, 0, 0);
      return copy;
    },
    dispose() {
      disposed = true;
      ac.abort();
      ro.disconnect();
      cancelAnimationFrame(frame);
      clearTimeout(timer);
      chart.free();
    },
  };
}
