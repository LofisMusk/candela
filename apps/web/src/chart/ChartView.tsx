import { Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import { isApiError } from "../api";
import { flattenBars, getBars } from "../market/api";
import { splitSymbol, timeframeLabel } from "../market/format";
import { quotes, watchQuote } from "../market/quotes";
import { marketStream } from "../market/stream";
import { symbol, theme, timeframe } from "../state/workspace";
import { EngineMissingError, mountChart, type MountedChart } from "./engine";
import "./chart.css";

const HISTORY_BARS = 2000;

/**
 * The chart for the workspace's symbol and timeframe: history from GET /bars,
 * then live bar updates from the WebSocket.
 */
export default function ChartView() {
  let canvas!: HTMLCanvasElement;
  const [mounted, setMounted] = createSignal<MountedChart>();
  const [failure, setFailure] = createSignal<string>();
  const [loading, setLoading] = createSignal(false);
  const [dataError, setDataError] = createSignal<string>();

  onMount(() => {
    let disposed = false;
    mountChart(canvas)
      .then((m) => {
        if (disposed) m.dispose();
        else setMounted(m);
      })
      .catch((err: unknown) => {
        setFailure(
          err instanceof EngineMissingError
            ? err.message
            : `The chart could not start: ${err instanceof Error ? err.message : String(err)}`,
        );
      });
    onCleanup(() => {
      disposed = true;
      mounted()?.dispose();
    });
  });

  // Theme follows the app.
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    m.chart.setTheme(theme());
    m.invalidate();
  });

  // Status line title and price precision.
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    const sym = symbol();
    const q = quotes[sym];
    const { provider, ticker } = splitSymbol(sym);
    const exchange = q?.exchange ?? provider;
    const delayed = q?.delayedMinutes ? ` · ${q.delayedMinutes} min delayed` : "";
    m.chart.setTitle(
      `${ticker} · ${timeframeLabel(timeframe())} · ${exchange}${delayed}`,
    );
    m.chart.setPricePrecision(q ? q.decimals : null);
    m.invalidate();
  });

  // Keeps the quote (name, precision) for the active symbol.
  createEffect(() => {
    const stop = watchQuote(symbol());
    onCleanup(stop);
  });

  // History + live bars; restarts when the symbol, timeframe or chart changes.
  createEffect(
    on([mounted, symbol, timeframe], ([m, sym, tf]) => {
      if (!m) return;
      const abort = new AbortController();
      let loaded = false;
      const pending: Parameters<typeof m.chart.updateLastBar>[] = [];

      const load = () => {
        setLoading(true);
        setDataError(undefined);
        getBars({ symbol: sym, timeframe: tf, limit: HISTORY_BARS, signal: abort.signal })
          .then((res) => {
            m.chart.setBars(flattenBars(res.bars));
            m.chart.resetView();
            loaded = true;
            for (const args of pending.splice(0)) m.chart.updateLastBar(...args);
            m.invalidate();
          })
          .catch((err: unknown) => {
            if (abort.signal.aborted) return;
            m.chart.setBars(new Float64Array());
            m.invalidate();
            setDataError(isApiError(err) ? err.message : "Could not load bars.");
          })
          .finally(() => {
            if (!abort.signal.aborted) setLoading(false);
          });
      };

      const unsubscribe = marketStream.subscribe(sym, tf, (e) => {
        if (e.type === "bar" && e.timeframe === tf) {
          const b = e.bar;
          const args: Parameters<typeof m.chart.updateLastBar> = [
            b.time,
            b.open,
            b.high,
            b.low,
            b.close,
            b.volume,
          ];
          if (!loaded) pending.push(args);
          else {
            m.chart.updateLastBar(...args);
            m.invalidate();
          }
        } else if (e.type === "lagged") {
          loaded = false;
          load();
        }
      });
      load();
      onCleanup(() => {
        abort.abort();
        unsubscribe();
      });
    }),
  );

  return (
    <div class="chart-view">
      <canvas ref={canvas} class="chart-canvas" aria-label="Price chart" />
      <Show when={failure()}>
        <div class="chart-overlay">{failure()}</div>
      </Show>
      <Show when={!failure() && dataError()}>
        <div class="chart-overlay">{dataError()}</div>
      </Show>
      <Show when={!failure() && !dataError() && (loading() || !mounted())}>
        <div class="chart-loading" role="progressbar" aria-label="Loading" />
      </Show>
    </div>
  );
}
