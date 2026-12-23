import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ReplayControl, type ReplayHost, type StepResult } from "./replayControl";

/** A chart with a closed bar at 1, 2, ... `last`; `loaded` says how far it can step. */
class FakeHost implements ReplayHost {
  time: number | undefined;
  last = 10;
  loaded = 10;
  calls: string[] = [];
  jump(time: number) {
    this.time = time;
    this.calls.push(`jump ${time}`);
  }
  step(): StepResult {
    if (this.time! >= this.last) return "end";
    if (this.time! >= this.loaded) return "waiting";
    this.time!++;
    return "stepped";
  }
  leave() {
    this.time = undefined;
    this.calls.push("leave");
  }
  state() {
    return this.time === undefined
      ? undefined
      : { time: this.time, end: this.time >= this.last };
  }
  covers(time: number) {
    return time <= this.loaded;
  }
}

describe("ReplayControl", () => {
  let host: FakeHost;
  let replay: ReplayControl;
  let notices: string[];
  beforeEach(() => {
    vi.useFakeTimers();
    host = new FakeHost();
    notices = [];
    replay = new ReplayControl(
      (t) => notices.push(t),
      () => 100,
    );
    replay.bind(host);
  });
  afterEach(() => vi.useRealTimers());

  it("starts where the user picks, never in the future", () => {
    replay.pick(true);
    expect(replay.active()).toBe(true);
    expect(replay.time()).toBeUndefined();
    replay.jump(4);
    expect([replay.picking(), replay.time(), replay.jumps()]).toEqual([false, 4, 1]);
    replay.jump(500);
    expect(host.calls).toEqual(["jump 4", "jump 100"]);
  });

  it("steps one bar and says when there is no other", () => {
    replay.jump(8);
    replay.step();
    expect([replay.time(), replay.atEnd()]).toEqual([9, false]);
    replay.step();
    expect([replay.time(), replay.atEnd()]).toEqual([10, true]);
    expect(notices).toEqual([]);
    replay.step();
    expect(notices).toHaveLength(1);
    // The live bar closes.
    host.last = 11;
    replay.poll();
    expect(replay.atEnd()).toBe(false);
    expect(replay.jumps()).toBe(1);
  });

  it("plays at the chosen speed and stops at the end", () => {
    replay.jump(5);
    replay.setSpeed(1000);
    replay.play();
    expect(replay.time()).toBe(6);
    vi.advanceTimersByTime(2000);
    expect(replay.time()).toBe(8);
    replay.setSpeed(100);
    vi.advanceTimersByTime(100);
    expect(replay.time()).toBe(9);
    replay.toggle();
    vi.advanceTimersByTime(5000);
    expect([replay.time(), replay.playing()]).toEqual([9, false]);
    replay.toggle();
    vi.advanceTimersByTime(1000);
    expect([replay.time(), replay.playing()]).toEqual([10, false]);
    expect(notices).toHaveLength(1);
  });

  it("waits for bars that are loading and goes on by itself", () => {
    host.loaded = 6;
    replay.jump(5);
    replay.setSpeed(1000);
    replay.play();
    vi.advanceTimersByTime(3000);
    expect([replay.time(), replay.playing()]).toEqual([6, true]);
    host.loaded = 10;
    vi.advanceTimersByTime(150);
    expect(replay.time()).toBe(7);
  });

  it("leaving, jumping and picking stop playing", () => {
    replay.jump(2);
    replay.play();
    replay.pick(true);
    expect([replay.playing(), replay.time()]).toEqual([false, 3]);
    replay.play();
    expect(replay.picking()).toBe(false);
    replay.jump(1);
    expect(replay.playing()).toBe(false);
    replay.play();
    replay.leave();
    vi.advanceTimersByTime(5000);
    expect(replay.time()).toBeUndefined();
    expect(replay.active()).toBe(false);
    expect(host.calls.at(-1)).toBe("leave");
    replay.leave();
    expect(host.calls.filter((c) => c === "leave")).toHaveLength(1);
  });

  it("keeps the replay time while no chart is mounted", () => {
    const unbind = replay.bind(host);
    replay.jump(3);
    replay.play();
    unbind();
    expect([replay.time(), replay.playing()]).toEqual([4, false]);
    replay.step();
    replay.poll();
    expect(replay.time()).toBe(4);
    const next = new FakeHost();
    next.time = 4;
    replay.bind(next);
    replay.step();
    expect(replay.time()).toBe(5);
  });

  it("asks its watcher before every move and tells it about the end", () => {
    const log: string[] = [];
    let free = true;
    let go = () => {};
    replay.watch({
      moving(to, from, move) {
        log.push(`${from} to ${to}`);
        go = move;
        return free;
      },
      ended: () => log.push(`ended at ${replay.time()}`),
    });
    replay.jump(5);
    replay.play();
    free = false;
    replay.jump(3);
    expect([replay.time(), replay.playing(), replay.jumps()]).toEqual([6, false, 1]);
    go();
    expect([replay.time(), replay.jumps()]).toEqual([3, 2]);
    replay.step();
    replay.leave();
    replay.leave();
    expect(log).toEqual(["undefined to 5", "6 to 3", "ended at 4"]);
  });
});
