// The charts on screen (desktop). One is active: the toolbar, the panels and the shortcuts
// work on it. A press or the keyboard focus on a chart makes it active.
import { For, Show, splitProps, type JSX } from "solid-js";
import ChartView, { type ChartViewProps } from "../chart/ChartView";
import { splitSymbol, timeframeLabel } from "../market/format";
import type { ChartState } from "../state/chartState";
import { chartList } from "../state/workspace";
import "./ChartGrid.css";

interface ViewProps extends Omit<ChartViewProps, "chart"> {
  /** What floats over the active chart. */
  overlay: () => JSX.Element;
}

export default function ChartGrid(props: ViewProps) {
  return (
    <div class="cg" data-kind={chartList.kind()}>
      <For each={chartList.shown()}>{(chart) => <Cell chart={chart} {...props} />}</For>
    </div>
  );
}

function Cell(props: ViewProps & { chart: ChartState }) {
  const [own, view] = splitProps(props, ["chart", "overlay"]);
  const chart = own.chart;
  const several = () => chartList.shown().length > 1;
  const active = () => several() && chartList.active() === chart;
  const listen = (cell: HTMLElement) => {
    const activate = () => chartList.activate(chart);
    // Before the chart and its buttons get the event: they act on the active chart.
    cell.addEventListener("pointerdown", activate, { capture: true });
    cell.addEventListener("focusin", activate, { capture: true });
  };
  return (
    <div
      ref={listen}
      class="cg-cell"
      classList={{ active: active() }}
      role="group"
      aria-label={`Chart ${splitSymbol(chart.symbol()).ticker}, ${timeframeLabel(chart.timeframe())}`}
      aria-current={active() ? "true" : undefined}
    >
      <ChartView chart={chart} {...view} />
      <Show when={chartList.active() === chart}>{own.overlay()}</Show>
    </div>
  );
}
