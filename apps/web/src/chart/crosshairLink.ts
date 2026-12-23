// The crosshair of one chart on the others: a line at the same time. The engine draws it
// (`linkCrosshair`); this passes the time on. One per page.
import { chartList } from "../state/workspace";

export interface CrosshairApi {
  /** Time of the bar under the chart's own crosshair (UTC ms). */
  crosshairTime(): number | undefined;
  /** Marks a time from another chart; undefined removes the mark. */
  linkCrosshair(time: number | undefined): void;
}

interface Member {
  chart: CrosshairApi;
  invalidate: () => void;
}

export class CrosshairLink {
  private readonly members = new Set<Member>();
  /** The chart under the pointer. */
  private source: Member | undefined;
  private time: number | undefined;

  constructor(private readonly on: () => boolean) {}

  /** Adds a chart. Call `poll` after its every frame. */
  bind(chart: CrosshairApi, invalidate: () => void) {
    const me: Member = { chart, invalidate };
    this.members.add(me);
    return {
      poll: () => this.poll(me),
      unbind: () => {
        this.members.delete(me);
        if (this.source === me) this.show(undefined, undefined);
      },
    };
  }

  private poll(me: Member): void {
    const time = this.on() ? me.chart.crosshairTime() : undefined;
    if (time !== undefined) {
      if (this.source !== me || this.time !== time) this.show(me, time);
    } else if (this.source === me) this.show(undefined, undefined);
  }

  private show(source: Member | undefined, time: number | undefined): void {
    this.source = source;
    this.time = time;
    for (const m of this.members) {
      m.chart.linkCrosshair(m === source ? undefined : time);
      if (m !== source) m.invalidate();
    }
  }
}

export const crosshairLink = new CrosshairLink(() => chartList.sync().crosshair);
