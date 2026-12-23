// Time sync: the charts on screen show the same time. The chart the user moves leads, the
// others follow it. What a move is and how a chart follows is the engine's part
// (`takeViewMove`, `followView`); this passes the view on, and `within` tells whether a
// chart has the bars for it. One per page.
import { createEffect, createMemo, createRoot, on } from "solid-js";
import { chartList } from "../state/workspace";
import type { ViewSpan } from "./engine";
import { HISTORY_PAGE } from "./history";
import { timeframeMs } from "./requests";
import { NEWER_PAGE } from "./window";

/** A chart got wider or narrower if the bars that fit on it change by more than this. */
const RESIZED = 0.005;

export interface SharedView extends ViewSpan {
  /** Interval of the chart it comes from. */
  timeframe: string;
}

export interface ViewMember {
  id: string;
  chart: {
    /** The part of time on the chart; undefined without bars. */
    viewSpan(): ViewSpan | undefined;
    /** Take semantics: the user moved the view. */
    takeViewMove(): boolean;
  };
  /** Interval of the bars on the chart. */
  timeframe: () => string | undefined;
  /** Goes to the view of another chart. */
  follow: (view: SharedView) => void;
}

export class ViewLink {
  private readonly members = new Set<ViewMember>();
  private leader: string | undefined;
  private view: SharedView | undefined;
  /** `bars` of the view the others got last. */
  private shared = 0;

  constructor(
    private readonly on: () => boolean,
    private readonly active: () => string,
  ) {}

  /** Adds a chart. */
  bind(me: ViewMember) {
    this.members.add(me);
    return {
      /** Call after its every frame. */
      poll: () => this.poll(me),
      /**
       * Other bars are on the chart: it goes where the others are, unless the user asked
       * for the place it shows now (go to date, a range, back to latest).
       */
      loaded: (asked: boolean) => this.loaded(me, asked),
      /** Where a chart that gets another symbol should start. */
      view: () => (this.on() && this.members.size > 1 ? this.view : undefined),
      unbind: () => void this.members.delete(me),
    };
  }

  /** The switch was turned on: the others go to the active chart's view. */
  start(): void {
    this.leader = this.view = undefined;
    for (const m of this.members) if (m.id === this.active()) this.lead(m);
  }

  private poll(me: ViewMember): void {
    // Taken also while the switch is off, or an old move would count later.
    const moved = me.chart.takeViewMove();
    if (!this.on()) return;
    if (moved) this.lead(me);
    else if (this.leader === me.id && this.read(me)) {
      // New bars move the leading view, too, but the other charts get them on their own.
      // Another size shows another stretch of time.
      if (Math.abs(this.view!.bars / this.shared - 1) > RESIZED) this.lead(me);
    }
  }

  private loaded(me: ViewMember, asked: boolean): void {
    me.chart.takeViewMove();
    if (!this.on()) return;
    const first = !this.view && me.id === this.active();
    if (asked || first || this.members.size < 2) this.lead(me);
    else if (this.view) me.follow(this.view);
  }

  private lead(me: ViewMember): void {
    this.leader = me.id;
    if (!this.read(me)) return;
    this.shared = this.view!.bars;
    for (const m of this.members) if (m !== me) m.follow(this.view!);
  }

  private read(me: ViewMember): boolean {
    const span = me.chart.viewSpan();
    const timeframe = me.timeframe();
    if (!span || timeframe === undefined) return false;
    this.view = { ...span, timeframe };
    return true;
  }
}

/** The bars a chart has. */
export interface LoadedBars {
  timeframe: string;
  /** Open times of the first and last bar. */
  first: number;
  last: number;
  /** There are no older bars. */
  oldest: boolean;
  /** The last bar is the present, or that of the replay. */
  latest: boolean;
}

/**
 * Whether a chart with these bars can go to the view: they are there, or paging brings
 * them with one request. Further away a chart loads a window around the time instead.
 */
export function within(view: ViewSpan, bars: LoadedBars): boolean {
  if (view.live) return bars.latest;
  const bar = timeframeMs(bars.timeframe);
  if (bar === undefined) return true;
  if (view.to <= bars.first)
    return bars.oldest || bars.first - view.to <= HISTORY_PAGE * bar;
  return bars.latest || view.to - bars.last <= NEWER_PAGE * bar;
}

const timeSync = () => chartList.sync().time && chartList.shown().length > 1;

export const viewLink = new ViewLink(timeSync, () => chartList.active().id);

createRoot(() => {
  const isOn = createMemo(timeSync);
  createEffect(on(isOn, (now) => now && viewLink.start(), { defer: true }));
});
