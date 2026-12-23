import { describe, expect, it, vi } from "vitest";

vi.mock("../state/workspace", () => ({
  chartList: { sync: () => ({}), shown: () => [], active: () => ({}) },
}));

import type { ViewSpan } from "./engine";
import { ViewLink, within, type LoadedBars, type SharedView } from "./viewLink";

const HOUR = 3_600_000;
const span = (to: number, live = false): ViewSpan => ({
  from: to - 100,
  to,
  bars: 100,
  space: live ? 5 : -20,
  live,
});

function setup(on = true) {
  const state = { on, active: "a" };
  const link = new ViewLink(
    () => state.on,
    () => state.active,
  );
  const open = (id: string, to = 1000, timeframe = "5") => {
    const c = {
      at: span(to, true) as ViewSpan | undefined,
      moved: false,
      timeframe,
      went: [] as SharedView[],
      viewSpan: () => c.at,
      takeViewMove: () => {
        const { moved } = c;
        c.moved = false;
        return moved;
      },
      /** The user moves the chart, and a frame is drawn. */
      move: (time: number) => {
        c.at = span(time);
        c.moved = true;
        c.poll();
      },
      poll: () => {},
    };
    const bound = link.bind({
      id,
      chart: c,
      timeframe: () => c.timeframe,
      follow: (v) => {
        c.went.push(v);
        c.at = v;
      },
    });
    return Object.assign(c, bound);
  };
  return { state, link, open };
}

describe("ViewLink", () => {
  it("sends the others where the user moved a chart", () => {
    const { open } = setup();
    const [a, b, c] = [open("a"), open("b"), open("c", 1000, "60")];
    a.move(500);
    expect(a.went).toEqual([]);
    expect(b.went).toEqual([{ ...span(500), timeframe: "5" }]);
    expect(c.went).toEqual(b.went);
    // Any chart can lead, also one that is not active.
    c.move(300);
    expect(a.went).toEqual([{ ...span(300), timeframe: "60" }]);
    expect(b.went).toHaveLength(2);
    expect(c.went).toHaveLength(1);
  });

  it("does not take following, ticks and new bars for moves", () => {
    const { open } = setup();
    const [a, b] = [open("a"), open("b")];
    a.move(500);
    for (let i = 0; i < 3; i++) {
      b.poll();
      a.poll();
    }
    // New bars: both views go on by themselves.
    a.at = span(1100, true);
    b.at = span(1200, true);
    a.poll();
    b.poll();
    expect([a.went.length, b.went.length]).toEqual([0, 1]);
  });

  it("shares the stretch of time again when the leading chart got another size", () => {
    const { open } = setup();
    const [a, b] = [open("a"), open("b")];
    a.move(500);
    a.at = { ...span(500), from: 450, bars: 50 };
    a.poll();
    a.poll();
    expect(b.went.map((v) => v.from)).toEqual([400, 450]);
    // The other one's size is its own business.
    b.at = { ...b.at!, bars: 20 };
    b.poll();
    expect(a.went).toEqual([]);
  });

  it("starts from the active chart when it is turned on", () => {
    const { state, link, open } = setup(false);
    const [a, b] = [open("a"), open("b")];
    b.move(400);
    a.move(500);
    expect([a.went, b.went]).toEqual([[], []]);
    state.active = "b";
    state.on = true;
    link.start();
    expect(a.went).toEqual([{ ...span(400), timeframe: "5" }]);
    expect(b.went).toEqual([]);
    // The moves from before do not count any more.
    a.poll();
    b.poll();
    expect(b.went).toEqual([]);
  });

  it("puts a chart with other bars where the others are", () => {
    const { open } = setup();
    const [a, b] = [open("a"), open("b")];
    a.move(500);
    expect(b.view()?.to).toBe(500);
    b.at = span(1000, true);
    b.moved = true;
    b.loaded(false);
    expect(b.went).toHaveLength(2);
    expect(b.at.to).toBe(500);
    expect(a.went).toEqual([]);
    // The leading chart, too: another symbol does not move the time.
    a.at = span(1000, true);
    a.loaded(false);
    expect(a.at.to).toBe(500);
    expect(b.went).toHaveLength(2);
  });

  it("follows a chart that loaded the bars the user asked for", () => {
    const { open } = setup();
    const [a, b] = [open("a"), open("b")];
    a.move(500);
    b.at = span(200);
    b.loaded(true);
    expect(a.went.map((v) => v.to)).toEqual([200]);
    expect(b.went).toHaveLength(1);
  });

  it("starts with the active chart, whichever loads first", () => {
    for (const order of ["ab", "ba"]) {
      const { open } = setup();
      const charts = { a: open("a", 1000), b: open("b", 2000) };
      for (const id of order) charts[id as "a" | "b"].loaded(false);
      expect(charts.a.went).toEqual([]);
      expect(charts.b.went.at(-1)?.to).toBe(1000);
    }
  });

  it("lets a chart alone when it is the only one", () => {
    const { open } = setup();
    const a = open("a");
    const b = open("b");
    b.move(500);
    b.unbind();
    expect(a.view()).toBeUndefined();
    a.loaded(false);
    expect(a.went).toHaveLength(1);
  });

  it("does not lead without bars", () => {
    const { open } = setup();
    const [a, b] = [open("a"), open("b")];
    a.at = undefined;
    a.moved = true;
    a.poll();
    expect(b.went).toEqual([]);
  });
});

describe("within", () => {
  const bars: LoadedBars = {
    timeframe: "60",
    first: 10_000 * HOUR,
    last: 12_000 * HOUR,
    oldest: false,
    latest: true,
  };

  it("is the time on the chart, and one page before it", () => {
    expect(within(span(11_000 * HOUR), bars)).toBe(true);
    expect(within(span(9_500 * HOUR), bars)).toBe(true);
    expect(within(span(8_000 * HOUR), bars)).toBe(false);
    // Nothing comes before the first bar: the chart shows that one.
    expect(within(span(8_000 * HOUR), { ...bars, oldest: true })).toBe(true);
  });

  it("is one page after a window of the past", () => {
    const past = { ...bars, latest: false };
    expect(within(span(12_500 * HOUR), past)).toBe(true);
    expect(within(span(14_000 * HOUR), past)).toBe(false);
    expect(within(span(14_000 * HOUR), bars)).toBe(true);
    // The latest bar is only on the chart if the bars go up to it.
    expect(within(span(14_000 * HOUR, true), past)).toBe(false);
    expect(within(span(14_000 * HOUR, true), bars)).toBe(true);
  });
});
