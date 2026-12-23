// The stretch of time on a chart, for loading what scripts request.
import { replay } from "./replay";
import { timeframeMs, type ChartSpan } from "./requests";
import type { ChartState } from "../state/chartState";

export const chartSpan = ({ series }: ChartState): ChartSpan => ({
  start: series.length ? series.bars()[0] : undefined,
  end: series.loadedTo,
  replay: replay.time(),
  barMs: timeframeMs(series.timeframe),
});
