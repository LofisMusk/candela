// The stretch of time on the chart, for loading what scripts request.
import { replay } from "./replay";
import { timeframeMs, type ChartSpan } from "./requests";
import { chartSeries } from "./series";

export const chartSpan = (): ChartSpan => ({
  start: chartSeries.length ? chartSeries.bars()[0] : undefined,
  end: chartSeries.loadedTo,
  replay: replay.time(),
  barMs: timeframeMs(chartSeries.timeframe),
});
