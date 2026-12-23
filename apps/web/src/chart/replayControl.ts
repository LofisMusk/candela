// Bar replay: the chart as it was at an earlier time, bar by bar. The engine hides
// everything after the replay time (crates/chart/src/replay.rs); this is its remote
// control: picking the start, playing, and what the rest of the app has to know. Not
// saved: a reload of the page is back at the present.
//
// There is one replay time for every chart on the page. The chart the replay started on
// leads: its bars are the steps, and the practice account trades its symbol. The others
// follow its time and never set it.
import { batch, createSignal } from "solid-js";

export interface ReplaySpeed {
  /** Milliseconds per bar. */
  ms: number;
  label: string;
}
export const REPLAY_SPEEDS: readonly ReplaySpeed[] = [
  { ms: 100, label: "10 bars/s" },
  { ms: 200, label: "5 bars/s" },
  { ms: 500, label: "2 bars/s" },
  { ms: 1000, label: "1 bar/s" },
  { ms: 3000, label: "1 bar/3 s" },
];
/** Bars are still loading: look again after this long. */
const WAIT_MS = 150;

/** What a step did: `waiting` = the next bars are loading, `end` = no closed bar is left. */
export type StepResult = "stepped" | "waiting" | "end";

/** A chart's side (ChartView). */
export interface ReplayHost {
  /** Shows the chart as it was at `time`, loading other bars if needed. */
  jump(time: number): void;
  /** The leading chart went on to `time`. */
  follow(time: number): void;
  step(): StepResult;
  /** Back to the latest bars. */
  leave(): void;
  /** The engine's replay time and whether it has reached the last closed bar. */
  state(): { time: number; end: boolean } | undefined;
  /** Whether every bar from the replay time to `time` is loaded. */
  covers(time: number): boolean;
}

/** Follows the replay: the practice account (src/paper/practice.ts). */
export interface ReplayWatcher {
  /**
   * The replay is about to start (`from` undefined) or to go from `from` to `to`. Returns
   * `false` to stop it, e.g. to ask the user first; `go` moves it later.
   */
  moving(to: number, from: number | undefined, go: () => void): boolean;
  /** The replay is over. */
  ended(): void;
}

export class ReplayControl {
  private readonly timeSignal = createSignal<number>();
  private readonly pickingSignal = createSignal(false);
  private readonly playingSignal = createSignal(false);
  private readonly speedSignal = createSignal(REPLAY_SPEEDS[3]!.ms);
  private readonly endSignal = createSignal(false);
  private readonly jumpsSignal = createSignal(0);
  private readonly leaderSignal = createSignal<string>();
  private readonly hosts = new Map<string, ReplayHost>();
  private watcher: ReplayWatcher | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private readonly notify: (text: string) => void = () => undefined,
    private readonly now: () => number = Date.now,
    /** Id of the chart a replay starts on unless `jump` names one. */
    private readonly activeId: () => string = () => "",
  ) {}

  /** The replay time (UTC ms), undefined without a replay. */
  readonly time = this.timeSignal[0];
  readonly picking = this.pickingSignal[0];
  readonly playing = this.playingSignal[0];
  readonly speed = this.speedSignal[0];
  /** Id of the chart that leads the replay; undefined without one. */
  readonly leader = this.leaderSignal[0];
  /** The latest closed bar is on the chart. */
  readonly atEnd = this.endSignal[0];
  /** Changes when the replay starts, jumps or ends, not with each step. */
  readonly jumps = this.jumpsSignal[0];

  /** A replay runs or its start is being picked: the chart is not the live market's. */
  active(): boolean {
    return this.picking() || this.time() !== undefined;
  }

  /** Binds a chart; a replay goes on where it was. Returns the unbind. */
  bind(id: string, host: ReplayHost): () => void {
    this.hosts.set(id, host);
    return () => {
      if (this.hosts.get(id) !== host) return;
      this.hosts.delete(id);
      if (id === this.leader()) this.pause();
      // Nothing is left to click on.
      if (!this.hosts.size) this.pick(false);
    };
  }

  private get host(): ReplayHost | undefined {
    const id = this.leader();
    return id === undefined ? undefined : this.hosts.get(id);
  }

  private followers(): ReplayHost[] {
    return [...this.hosts].filter(([id]) => id !== this.leader()).map(([, h]) => h);
  }

  watch(watcher: ReplayWatcher): void {
    this.watcher = watcher;
  }

  /** Whether the chart can go to `time` without a gap in the bars. */
  covers(time: number): boolean {
    return this.host?.covers(time) ?? false;
  }

  /** The next click on the chart is the start (or the place to jump to). */
  pick(on: boolean): void {
    if (on) this.pause();
    this.pickingSignal[1](on);
  }

  /**
   * Starts the replay at `time` or moves the running one there. `chart` is where the user
   * picked the time; it leads a replay that starts, a running one keeps its leader.
   */
  jump(time: number, chart = this.activeId()): void {
    this.pause();
    this.pickingSignal[1](false);
    const to = Math.min(time, this.now());
    if (this.time() === undefined) this.leaderSignal[1](chart);
    if (this.watcher?.moving(to, this.time(), () => this.move(to)) !== false)
      this.move(to);
  }

  private move(to: number): void {
    this.pause();
    batch(() => {
      this.timeSignal[1](to);
      this.jumpsSignal[1]((n) => n + 1);
    });
    // The others first: nothing on the page is later than the leading chart.
    for (const h of this.followers()) h.jump(to);
    this.host?.jump(to);
    this.poll();
  }

  /** Call after every frame: live bars and loaded pages change what is left. */
  poll(): void {
    const s = this.time() === undefined ? undefined : this.host?.state();
    if (!s) return;
    const moved = s.time !== this.time();
    this.timeSignal[1](s.time);
    this.endSignal[1](s.end);
    if (moved) for (const h of this.followers()) h.follow(s.time);
  }

  step(): void {
    this.pause();
    if (this.time() !== undefined && this.advance() === "end") this.reportEnd();
  }

  private advance(): StepResult {
    const result = this.host?.step() ?? "waiting";
    if (result === "stepped") this.poll();
    return result;
  }

  private reportEnd(): void {
    this.endSignal[1](true);
    this.notify("The replay is at the latest closed bar.");
  }

  play(): void {
    if (this.time() === undefined || this.playing()) return;
    this.pickingSignal[1](false);
    this.playingSignal[1](true);
    this.tick();
  }

  pause(): void {
    clearTimeout(this.timer);
    this.playingSignal[1](false);
  }

  toggle(): void {
    if (this.playing()) this.pause();
    else this.play();
  }

  setSpeed(ms: number): void {
    this.speedSignal[1](ms);
    if (!this.playing()) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.tick(), ms);
  }

  private tick(): void {
    const result = this.advance();
    if (result === "end") {
      this.pause();
      return this.reportEnd();
    }
    const ms = result === "waiting" ? Math.min(WAIT_MS, this.speed()) : this.speed();
    this.timer = setTimeout(() => this.tick(), ms);
  }

  leave(): void {
    this.pause();
    this.pickingSignal[1](false);
    if (this.time() === undefined) return;
    batch(() => {
      this.watcher?.ended();
      this.timeSignal[1](undefined);
      this.endSignal[1](false);
      this.jumpsSignal[1]((n) => n + 1);
    });
    for (const h of this.hosts.values()) h.leave();
    this.leaderSignal[1](undefined);
  }
}
