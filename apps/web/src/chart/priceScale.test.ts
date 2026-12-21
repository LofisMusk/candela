import { describe, expect, it } from "vitest";
import {
  DEFAULT_SCALE_PREFS,
  PriceScaleControls,
  SCALE_PREFS_KEY,
  parseScalePrefs,
  serializeScalePrefs,
  toggledMode,
  type ChartHit,
  type PriceScaleApi,
  type PriceScaleMode,
  type PriceScaleState,
} from "./priceScale";

/** Behaves like candela-wasm: state plus take-on-change reporting. */
class FakeChart implements PriceScaleApi {
  mode: PriceScaleMode = "normal";
  inv = false;
  auto = [true, true];
  private reported: string | undefined;
  calls: string[] = [];

  setPriceScaleMode(mode: PriceScaleMode) {
    this.calls.push(`mode:${mode}`);
    this.mode = mode;
  }
  priceScaleMode() {
    return this.mode;
  }
  setAutoScale(auto: boolean) {
    this.auto[0] = auto;
  }
  autoScale() {
    return this.auto[0] ?? true;
  }
  setPaneAutoScale(pane: number, auto: boolean) {
    if (pane < this.auto.length) this.auto[pane] = auto;
  }
  setInverted(inverted: boolean) {
    this.calls.push(`inverted:${inverted}`);
    this.inv = inverted;
  }
  inverted() {
    return this.inv;
  }
  priceScaleState(): PriceScaleState {
    return {
      mode: this.mode,
      inverted: this.inv,
      autoScale: this.auto[0] ?? true,
      paneAutoScale: [...this.auto],
    };
  }
  takePriceScaleChange() {
    const s = this.priceScaleState();
    const key = JSON.stringify(s);
    if (key === this.reported) return undefined;
    this.reported = key;
    return s;
  }
  hitAt(x: number): ChartHit {
    return x > 500 ? { area: "priceAxis", pane: 0 } : { area: "pane", pane: 0 };
  }
  resetView() {
    this.auto = this.auto.map(() => true);
  }
  /** What a vertical drag does inside the engine. */
  userDrag() {
    this.auto[0] = false;
  }
}

class MemoryStorage {
  data = new Map<string, string>();
  writes = 0;
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.writes++;
    this.data.set(k, v);
  }
}

const noop = () => {};

describe("scale prefs", () => {
  it("parses saved layouts and falls back to defaults", () => {
    expect(parseScalePrefs(null)).toEqual(DEFAULT_SCALE_PREFS);
    expect(parseScalePrefs("{")).toEqual(DEFAULT_SCALE_PREFS);
    expect(parseScalePrefs('{"version":2,"layouts":{}}')).toEqual(DEFAULT_SCALE_PREFS);
    expect(
      parseScalePrefs(
        '{"version":1,"layouts":{"default":{"mode":"log","inverted":true}}}',
      ),
    ).toEqual({ mode: "log", inverted: true });
    expect(
      parseScalePrefs(
        '{"version":1,"layouts":{"default":{"mode":"weird","inverted":1}}}',
      ),
    ).toEqual(DEFAULT_SCALE_PREFS);
  });

  it("keeps other layouts when saving", () => {
    const raw = '{"version":1,"layouts":{"other":{"mode":"percent","inverted":false}}}';
    const out = serializeScalePrefs(raw, { mode: "log", inverted: true });
    expect(parseScalePrefs(out)).toEqual({ mode: "log", inverted: true });
    expect(parseScalePrefs(out, "other")).toEqual({ mode: "percent", inverted: false });
  });

  it("treats % and log as one mode", () => {
    expect(toggledMode("normal", "log")).toBe("log");
    expect(toggledMode("log", "log")).toBe("normal");
    expect(toggledMode("log", "percent")).toBe("percent");
  });
});

describe("PriceScaleControls", () => {
  it("does nothing until a chart is bound", () => {
    const c = new PriceScaleControls(new MemoryStorage());
    expect(c.ready()).toBe(false);
    c.toggleAuto();
    c.toggleMode("log");
    expect(c.state().autoScale).toBe(true);
    expect(c.state().mode).toBe("normal");
    expect(c.onPriceAxis(600, 10)).toBe(false);
  });

  it("applies the saved mode and inversion to a new chart", () => {
    const storage = new MemoryStorage();
    storage.setItem(
      SCALE_PREFS_KEY,
      serializeScalePrefs(null, { mode: "percent", inverted: true }),
    );
    const c = new PriceScaleControls(storage);
    // The buttons show the saved mode before the engine is ready.
    expect(c.state().mode).toBe("percent");
    const chart = new FakeChart();
    let frames = 0;
    c.bind(chart, () => frames++);
    expect(chart.calls).toEqual(["mode:percent", "inverted:true"]);
    expect(c.ready()).toBe(true);
    expect(c.state()).toMatchObject({ mode: "percent", inverted: true, autoScale: true });
    expect(frames).toBe(1);
  });

  it("toggles the buttons and follows the chart", () => {
    const storage = new MemoryStorage();
    const c = new PriceScaleControls(storage);
    const chart = new FakeChart();
    c.bind(chart, noop);

    c.toggleMode("log");
    expect(c.state().mode).toBe("log");
    c.toggleMode("percent");
    expect(c.state().mode).toBe("percent");
    c.toggleMode("percent");
    expect(c.state().mode).toBe("normal");

    c.toggleAuto();
    expect(c.state().autoScale).toBe(false);
    c.toggleAuto();
    expect(c.state().autoScale).toBe(true);

    // A drag inside the chart turns auto off; the next frame's poll shows it.
    chart.userDrag();
    expect(c.state().autoScale).toBe(true);
    c.poll();
    expect(c.state().autoScale).toBe(false);
    // Alt+R (or the menu's reset) turns it on in every pane.
    chart.auto[1] = false;
    c.resetView();
    expect(c.state().paneAutoScale).toEqual([true, true]);

    c.toggleInverted();
    expect(c.state().inverted).toBe(true);
    expect(c.onPriceAxis(600, 10)).toBe(true);
    expect(c.onPriceAxis(100, 10)).toBe(false);
  });

  it("saves mode and inversion, not auto-scale", () => {
    const storage = new MemoryStorage();
    const c = new PriceScaleControls(storage);
    const chart = new FakeChart();
    c.bind(chart, noop);
    expect(storage.writes).toBe(0);
    c.toggleAuto();
    expect(storage.writes).toBe(0);
    // Alt+L handled by the engine itself
    chart.mode = "log";
    c.poll();
    expect(parseScalePrefs(storage.getItem(SCALE_PREFS_KEY))).toEqual({
      mode: "log",
      inverted: false,
    });
    const writes = storage.writes;
    c.poll();
    expect(storage.writes).toBe(writes);
    // A remount picks it up.
    const again = new PriceScaleControls(storage);
    const chart2 = new FakeChart();
    again.bind(chart2, noop);
    expect(chart2.mode).toBe("log");
  });

  it("unbinding an old chart leaves a newer one bound", () => {
    const c = new PriceScaleControls(new MemoryStorage());
    const a = new FakeChart();
    const b = new FakeChart();
    const unbindA = c.bind(a, noop);
    const unbindB = c.bind(b, noop);
    unbindA();
    expect(c.ready()).toBe(true);
    c.toggleMode("log");
    expect(b.mode).toBe("log");
    expect(a.mode).toBe("normal");
    unbindB();
    expect(c.ready()).toBe(false);
  });
});
