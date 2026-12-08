// Loads candela-wasm (built into src/wasm-pkg by `pnpm wasm`) and wires a chart
// to a canvas: pointer, wheel, Safari gesture and key events, resize and an
// on-demand render loop.
//
// The package is found through `import.meta.glob`, which is simply empty when it
// has not been built, so typechecking and `vite build` do not need Rust. Vite
// bundles the JS glue and emits the .wasm as an asset. The interface below
// mirrors the generated candela_wasm.d.ts.

export interface CandelaChart {
  free(): void;
  backend(): string;
  fit(): void;
  resetView(): void;
  key(code: string, shift: boolean, ctrl: boolean, alt: boolean, meta: boolean): boolean;
  needsRender(): boolean;
  nextDeadline(): number | undefined;
  pinch(cx: number, cy: number, scale: number): void;
  pointerCancel(id: number): void;
  pointerDown(
    id: number,
    type: string,
    button: number,
    x: number,
    y: number,
    t: number,
  ): void;
  pointerLeave(): void;
  pointerMove(id: number, type: string, x: number, y: number, t: number): void;
  pointerUp(
    id: number,
    type: string,
    button: number,
    x: number,
    y: number,
    t: number,
  ): void;
  render(): boolean;
  resize(cssWidth: number, cssHeight: number, dpr: number): void;
  setAppleKeymap(apple: boolean): void;
  setBars(data: Float64Array): void;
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

interface WasmModule {
  default: (input?: unknown) => Promise<unknown>;
  createChart: (canvas: HTMLCanvasElement) => Promise<CandelaChart>;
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

export interface MountedChart {
  chart: CandelaChart;
  /** Ask for a frame (after setBars/updateLastBar/setTheme...). */
  invalidate(): void;
  dispose(): void;
}

const isApple =
  /Mac|iPhone|iPad/.test(navigator.platform) || /Mac OS X/.test(navigator.userAgent);

/** Creates a chart on `canvas` and attaches every input handler. */
export async function mountChart(canvas: HTMLCanvasElement): Promise<MountedChart> {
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
  on("pointerdown", (e) => {
    canvas.setPointerCapture(e.pointerId);
    canvas.focus({ preventScroll: true });
    chart.pointerDown(
      e.pointerId,
      e.pointerType,
      e.button,
      e.offsetX,
      e.offsetY,
      e.timeStamp,
    );
  });
  on("pointermove", (e) => {
    // Coalesced events keep fast drags smooth without extra frames.
    for (const p of e.getCoalescedEvents?.() ?? [e]) {
      chart.pointerMove(p.pointerId, p.pointerType, p.offsetX, p.offsetY, p.timeStamp);
    }
  });
  on("pointerup", (e) =>
    chart.pointerUp(
      e.pointerId,
      e.pointerType,
      e.button,
      e.offsetX,
      e.offsetY,
      e.timeStamp,
    ),
  );
  on("pointercancel", (e) => chart.pointerCancel(e.pointerId));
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
    invalidate();
  });
  ro.observe(canvas);

  invalidate();
  return {
    chart,
    invalidate,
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
