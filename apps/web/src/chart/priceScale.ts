// Price scale controls: the `%` / `log` / `auto` buttons, the price-axis menu
// and the phone's scale sheet. The chart owns the state (a vertical drag turns
// auto-scale off, a double click on the price axis turns it on, Alt+L/P/I/R
// work inside the engine), so the buttons follow `takePriceScaleChange()`,
// which ChartView polls after every frame, instead of keeping their own copy.
// Mode and inversion are chart settings and persist; auto-scale does not (new
// bars turn it back on). Contract: crates/AGENTS.md, "TypeScript contract:
// price scale".
import { createSignal, type Accessor } from "solid-js";

export type PriceScaleMode = "normal" | "log" | "percent";

export interface PriceScaleState {
  mode: PriceScaleMode;
  inverted: boolean;
  /** Price pane. */
  autoScale: boolean;
  /** Every pane, price pane first. */
  paneAutoScale: boolean[];
}

export type ChartHit =
  | { area: "pane" | "priceAxis" | "separator"; pane: number }
  | { area: "timeAxis" | "none" };

/** The engine's price scale bindings (`CandelaChart`). */
export interface PriceScaleApi {
  setPriceScaleMode(mode: PriceScaleMode): void;
  priceScaleMode(): PriceScaleMode;
  setAutoScale(auto: boolean): void;
  autoScale(): boolean;
  setPaneAutoScale(pane: number, auto: boolean): void;
  setInverted(inverted: boolean): void;
  inverted(): boolean;
  priceScaleState(): PriceScaleState;
  /** Changed since the last call (the first call always returns it). */
  takePriceScaleChange(): PriceScaleState | undefined;
  hitAt(x: number, y: number): ChartHit;
  resetView(): void;
}

/** Saved per chart: `layouts` in the stored value holds them by chart id. */
export interface ScalePrefs {
  mode: PriceScaleMode;
  inverted: boolean;
}

export const SCALE_PREFS_KEY = "candela.chart-scale.v1";
const FIRST_CHART = "default";

export const DEFAULT_SCALE_PREFS: ScalePrefs = { mode: "normal", inverted: false };

const isMode = (v: unknown): v is PriceScaleMode =>
  v === "normal" || v === "log" || v === "percent";

/** Reads `{ version: 1, layouts: { [chartId]: ScalePrefs } }`; anything unusable is the default. */
export function parseScalePrefs(raw: string | null, chartId = FIRST_CHART): ScalePrefs {
  if (!raw) return DEFAULT_SCALE_PREFS;
  try {
    const v = JSON.parse(raw) as { version?: unknown; layouts?: Record<string, unknown> };
    if (v.version !== 1 || typeof v.layouts !== "object" || v.layouts === null)
      return DEFAULT_SCALE_PREFS;
    const p = v.layouts[chartId] as Partial<ScalePrefs> | undefined;
    return {
      mode: isMode(p?.mode) ? p.mode : "normal",
      inverted: p?.inverted === true,
    };
  } catch {
    return DEFAULT_SCALE_PREFS;
  }
}

/** Writes `prefs` for a chart, keeping the others in `raw`. */
export function serializeScalePrefs(
  raw: string | null,
  prefs: ScalePrefs,
  chartId = FIRST_CHART,
): string {
  let layouts: Record<string, unknown> = {};
  try {
    const v = raw ? (JSON.parse(raw) as { version?: unknown; layouts?: unknown }) : {};
    if (v.version === 1 && typeof v.layouts === "object" && v.layouts !== null)
      layouts = v.layouts as Record<string, unknown>;
  } catch {
    // Unreadable: start over.
  }
  return JSON.stringify({
    version: 1,
    layouts: { ...layouts, [chartId]: { mode: prefs.mode, inverted: prefs.inverted } },
  });
}

/** `%` and `log` are one mode: pressing the active one goes back to normal. */
export function toggledMode(
  current: PriceScaleMode,
  pressed: PriceScaleMode,
): PriceScaleMode {
  return current === pressed ? "normal" : pressed;
}

type PrefsStorage = Pick<Storage, "getItem" | "setItem">;

const INITIAL: PriceScaleState = {
  mode: "normal",
  inverted: false,
  autoScale: true,
  paneAutoScale: [true],
};

export class PriceScaleControls {
  readonly state: Accessor<PriceScaleState>;
  /** Whether a chart is bound (the controls do nothing otherwise). */
  readonly ready: Accessor<boolean>;
  private readonly setState: (s: PriceScaleState) => void;
  private readonly setReady: (r: boolean) => void;
  private chart: PriceScaleApi | undefined;
  private invalidate: () => void = () => {};
  private saved: ScalePrefs;

  constructor(
    private readonly storage: PrefsStorage | undefined,
    private readonly chartId = FIRST_CHART,
  ) {
    this.saved = parseScalePrefs(this.read(), chartId);
    const [state, setState] = createSignal<PriceScaleState>({
      ...INITIAL,
      mode: this.saved.mode,
      inverted: this.saved.inverted,
    });
    const [ready, setReady] = createSignal(false);
    this.state = state;
    this.setState = setState;
    this.ready = ready;
    this.setReady = setReady;
  }

  /** Applies the saved mode and inversion to a newly mounted chart. Returns the unbind. */
  bind(chart: PriceScaleApi, invalidate: () => void): () => void {
    this.chart = chart;
    this.invalidate = invalidate;
    chart.setPriceScaleMode(this.saved.mode);
    chart.setInverted(this.saved.inverted);
    this.setReady(true);
    this.poll();
    invalidate();
    return () => {
      if (this.chart !== chart) return;
      this.chart = undefined;
      this.invalidate = () => {};
      this.setReady(false);
    };
  }

  /** Reads the chart's changes (call after every frame). */
  poll(): void {
    const s = this.chart?.takePriceScaleChange();
    if (!s) return;
    this.save(s);
    this.setState(s);
  }

  /** Mode and inversion as another tab or device has them. */
  restore({ mode, inverted }: ScalePrefs): void {
    if (mode === this.saved.mode && inverted === this.saved.inverted) return;
    this.save({ mode, inverted });
    if (this.chart)
      this.run((c) => {
        c.setPriceScaleMode(mode);
        c.setInverted(inverted);
      });
    else this.setState({ ...this.state(), mode, inverted });
  }

  private save({ mode, inverted }: ScalePrefs): void {
    if (mode === this.saved.mode && inverted === this.saved.inverted) return;
    this.saved = { mode, inverted };
    try {
      this.storage?.setItem(
        SCALE_PREFS_KEY,
        serializeScalePrefs(this.read(), this.saved, this.chartId),
      );
    } catch {
      // Private mode or full storage: keep working in memory.
    }
  }

  /** `%` or `log` button. */
  toggleMode(mode: Exclude<PriceScaleMode, "normal">): void {
    this.run((c) => c.setPriceScaleMode(toggledMode(c.priceScaleMode(), mode)));
  }

  setMode(mode: PriceScaleMode): void {
    this.run((c) => c.setPriceScaleMode(mode));
  }

  /** `auto` button: on fits the visible bars, off keeps the current range. */
  toggleAuto(): void {
    this.run((c) => c.setAutoScale(!c.autoScale()));
  }

  toggleInverted(): void {
    this.run((c) => c.setInverted(!c.inverted()));
  }

  /** What Alt+R does: default spacing, latest bar, auto-scale in every pane. */
  resetView(): void {
    this.run((c) => c.resetView());
  }

  /** Whether (x, y) in CSS px is on a price axis (price-axis context menu). */
  onPriceAxis(x: number, y: number): boolean {
    return this.chart?.hitAt(x, y).area === "priceAxis";
  }

  private run(f: (c: PriceScaleApi) => void): void {
    const c = this.chart;
    if (!c) return;
    f(c);
    this.poll();
    this.invalidate();
  }

  private read(): string | null {
    try {
      return this.storage?.getItem(SCALE_PREFS_KEY) ?? null;
    } catch {
      return null;
    }
  }
}
