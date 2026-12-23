// The replay time belongs to the page, bars to a chart: a chart that loads during a replay
// (another symbol or interval, a chart that was just added) has to get the time first.
import type { ReplayApi } from "./engine";

type Target = Pick<ReplayApi, "replay" | "startReplay" | "sourceBars"> & {
  setBars(flat: Float64Array): void;
};

/** Gives the engine the replay time, if there is a replay and it has another time. */
export function takeReplayTime(chart: Target, time: number | undefined): void {
  if (time !== undefined && chart.replay()?.time !== time) chart.startReplay(time);
}

/**
 * Puts loaded bars on a chart and returns those that may be known: in a replay the engine
 * keeps the later ones for the steps, so nothing else gets to see them.
 */
export function setBarsAt(
  chart: Target,
  flat: Float64Array,
  time: number | undefined,
): Float64Array {
  takeReplayTime(chart, time);
  chart.setBars(flat);
  return time === undefined ? flat : chart.sourceBars();
}
