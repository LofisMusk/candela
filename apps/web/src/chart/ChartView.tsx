import {
  Show,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
} from "solid-js";
import { isApiError } from "../api";
import { flattenBars, getBars } from "../market/api";
import {
  splitSymbol,
  symbolExchange,
  symbolSource,
  timeframeLabel,
} from "../market/format";
import { quotes, watchQuote } from "../market/quotes";
import { marketStream } from "../market/stream";
import type { IndicatorRef } from "../pine/storage";
import {
  chartIndicators,
  chartIndicatorsSnapshot,
  setIndicatorViews,
  setLogReader,
} from "../pine/store";
import { findRange } from "../market/ranges";
import {
  pendingRange,
  setPendingRange,
  symbol,
  theme,
  timeframe,
} from "../state/workspace";
import {
  bindDrawings,
  drawingsSyncProblem,
  loadSymbolDrawings,
  pollDrawings,
} from "../drawings/store";
import {
  EngineMissingError,
  loadPine,
  mountChart,
  type MountedChart,
  type PineEngine,
} from "./engine";
import { ensureLibraries, librariesRevision } from "../pine/libraries";
import { HistoryPager } from "./history";
import { IndicatorSync } from "./indicatorSync";
import { RequestFeed } from "./requests";
import { scriptContext } from "./scriptContext";
import { LiveFeed } from "./liveFeed";
import { chartSeries, seriesChanged } from "./series";
import { lineError, useTradingLines } from "../paper/linesSync";
import { priceScale } from "./priceScale";
import { strategyMarkers } from "../strategy/store";
import "./chart.css";

const HISTORY_BARS = 2000;

export interface ChartViewProps {
  /** A click or tap on an indicator's status line (client coordinates). */
  onIndicatorTap?: (uid: string, clientX: number, clientY: number) => void;
  /**
   * Right click on the chart (desktop): client coordinates, the price at the
   * pointer when the engine can tell (else undefined), and whether it was on a
   * price axis (the scale menu) rather than a pane.
   */
  onContextMenu?: (
    clientX: number,
    clientY: number,
    price: number | undefined,
    onPriceAxis: boolean,
  ) => void;
}

/**
 * The chart for the workspace's symbol and timeframe: history from GET /bars
 * (older pages while scrolling back), live bar updates from the WebSocket, and
 * the indicators from the Pine store.
 */
export default function ChartView(props: ChartViewProps) {
  let canvas!: HTMLCanvasElement;
  const [mounted, setMounted] = createSignal<MountedChart>();
  const [sync, setSync] = createSignal<IndicatorSync>();
  const [pine, setPine] = createSignal<PineEngine>();
  const [failure, setFailure] = createSignal<string>();
  const [loading, setLoading] = createSignal(false);
  const [olderLoading, setOlderLoading] = createSignal(false);
  const [olderError, setOlderError] = createSignal<string>();
  const [dataError, setDataError] = createSignal<string>();

  // The series older pages are fetched for; set when a series (re)loads.
  let series = { symbol: symbol(), timeframe: timeframe() };
  const pager = new HistoryPager({
    fetchOlder: (to, limit, signal) =>
      getBars({ ...series, to, limit, signal }).then((r) => flattenBars(r.bars)),
    onChange: () => {
      refreshViews();
      mounted()?.invalidate();
    },
    onBusy: setOlderLoading,
    // Retrying cannot help until the month (and the budget) starts over.
    isPermanent: (err) => isApiError(err, "databento_budget_exceeded"),
    onError: (err) => setOlderError(isApiError(err) ? err.message : undefined),
  });

  const refreshViews = () => {
    const s = sync();
    if (s) setIndicatorViews(s.views());
  };

  // Other symbols/timeframes requested by scripts (request.security): loaded
  // from GET /bars, kept live over the WebSocket.
  const requestFeed = new RequestFeed({
    fetchBars: (q) => getBars(q).then((r) => flattenBars(r.bars)),
    subscribe: (sym, tf, listener) => marketStream.subscribe(sym, tf, listener),
    chartStart: () => (chartSeries.length ? chartSeries.bars()[0] : undefined),
    onChange: () => {
      refreshViews();
      mounted()?.invalidate();
    },
  });

  const pollTradingLines = useTradingLines(mounted);

  onMount(() => {
    let disposed = false;
    let unbindDrawings: (() => void) | undefined;
    let unbindScale: (() => void) | undefined;
    Promise.all([
      mountChart(canvas, {
        afterRender: () => {
          pager.poll();
          requestFeed.poll();
          pollDrawings();
          pollTradingLines();
          priceScale.poll();
        },
        onTap: (x, y, e) => {
          const m = mounted();
          const id = m?.chart.indicatorAt(x, y);
          const uid = id === undefined ? undefined : sync()?.uidOf(id);
          if (uid) props.onIndicatorTap?.(uid, e.clientX, e.clientY);
        },
        onContextMenu: props.onContextMenu
          ? (x, y, e) => {
              const p = mounted()?.chart.priceAt?.(y);
              props.onContextMenu?.(
                e.clientX,
                e.clientY,
                p !== undefined && Number.isFinite(p) ? p : undefined,
                priceScale.onPriceAxis(x, y),
              );
            }
          : undefined,
      }),
      loadPine(),
    ])
      .then(([m, pine]) => {
        if (disposed) return m.dispose();
        const sourceOf = (ref: IndicatorRef) =>
          ref.kind === "builtin" ? pine.builtinIndicatorSource(ref.id) : ref.source;
        const s = new IndicatorSync(m.chart, sourceOf, librariesRevision);
        setPine(pine);
        setSync(s);
        setLogReader(() => (uid: string) => s.logs(uid));
        unbindDrawings = bindDrawings(m.chart, m.invalidate);
        unbindScale = priceScale.bind(m.chart, m.invalidate);
        setMounted(m);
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
      unbindDrawings?.();
      unbindScale?.();
      pager.dispose();
      requestFeed.dispose();
      sync()?.clear();
      setIndicatorViews({});
      setLogReader(() => () => []);
      // chartSeries keeps the last bars: on phones the chart unmounts on other
      // tabs and the strategy tester (More → Strategy Tester) still reads them.
      mounted()?.dispose();
    });
  });

  // Drawings belong to the symbol (timeframe changes keep them).
  createEffect(
    on([mounted, symbol], ([m, sym]) => {
      if (m) loadSymbolDrawings(sym);
    }),
  );

  // The strategy tester's trades.
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    const markers = strategyMarkers();
    try {
      if (markers.length) m.chart.setTradeMarkers(JSON.stringify(markers));
      else m.chart.clearTradeMarkers();
    } catch (err) {
      console.error("setTradeMarkers failed", err);
    }
    m.invalidate();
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
    const { ticker } = splitSymbol(sym);
    const exchange = symbolExchange(sym, q?.exchange);
    const source = symbolSource(sym);
    const via = source && source !== exchange ? ` · ${source}` : "";
    const delayed = q?.delayedMinutes ? ` · ${q.delayedMinutes} min delayed` : "";
    m.chart.setTitle(
      `${ticker} · ${timeframeLabel(timeframe())} · ${exchange}${via}${delayed}`,
    );
    m.chart.setPricePrecision(q ? q.decimals : null);
    m.invalidate();
  });

  // Keeps the quote (name, precision, session) for the active symbol.
  createEffect(() => {
    const stop = watchQuote(symbol());
    onCleanup(stop);
  });

  // syminfo.* and timeframe.period for scripts; set only when it changes, since
  // it recomputes every indicator.
  const context = createMemo(() =>
    JSON.stringify(scriptContext(symbol(), timeframe(), quotes[symbol()])),
  );
  createEffect(
    on([mounted, context], ([m, ctx]) => {
      if (!m) return;
      m.chart.setScriptContext(ctx);
      requestFeed.poll();
      refreshViews();
      m.invalidate();
    }),
  );

  // Indicators: the store's list, re-applied on every change and every mount.
  createEffect(
    on(
      [mounted, sync, () => JSON.stringify(chartIndicators()), librariesRevision],
      ([m, s]) => {
        if (!m || !s) return;
        const list = chartIndicatorsSnapshot();
        const engine = pine();
        if (engine)
          void ensureLibraries(
            engine,
            list.map((i) => (i.ref.kind === "script" ? i.ref.source : undefined)),
          );
        if (s.sync(list)) m.invalidate();
        requestFeed.poll();
        refreshViews();
      },
    ),
  );

  /**
   * Applies a pending range button once bars of its timeframe are on the chart;
   * returns whether the view was set (otherwise the caller resets it).
   */
  const applyRange = (m: MountedChart): boolean => {
    const range = findRange(pendingRange() ?? "");
    if (!range || series?.timeframe !== range.timeframe || series.symbol !== symbol())
      return false;
    setPendingRange(null);
    const since = range.since(Date.now());
    if (since === null) m.chart.fit();
    else m.chart.showSince(since);
    m.invalidate();
    return true;
  };

  // A range button for the timeframe already loaded applies at once.
  createEffect(
    on(pendingRange, () => {
      const m = mounted();
      if (m) applyRange(m);
    }),
  );

  // History + live bars; restarts when the symbol, timeframe or chart changes.
  createEffect(
    on([mounted, symbol, timeframe], ([m, sym, tf]) => {
      if (!m) return;
      const abort = new AbortController();
      // Requested series belong to the chart's series: start over.
      requestFeed.reset(m.chart);
      m.chart.clearRequestData();
      const load = () => {
        feed.loading();
        pager.cancel();
        setLoading(true);
        setDataError(undefined);
        getBars({ symbol: sym, timeframe: tf, limit: HISTORY_BARS, signal: abort.signal })
          .then((res) => {
            series = { symbol: sym, timeframe: tf };
            const flat = flattenBars(res.bars);
            m.chart.setBars(flat);
            chartSeries.set(sym, tf, flat);
            // Older pages go to the chart and to the series copy (strategy tester).
            pager.reset({
              wantsHistoryBefore: () => m.chart.wantsHistoryBefore(),
              historyRequestFailed: () => m.chart.historyRequestFailed(),
              prependBars: (older) => {
                const n = m.chart.prependBars(older);
                if (chartSeries.prepend(older)) seriesChanged();
                requestFeed.extendHistory();
                return n;
              },
            });
            if (!applyRange(m)) m.chart.resetView();
            feed.loaded();
            seriesChanged();
            requestFeed.extendHistory();
            requestFeed.poll();
            refreshViews();
            m.invalidate();
          })
          .catch((err: unknown) => {
            if (abort.signal.aborted) return;
            m.chart.setBars(new Float64Array());
            chartSeries.set(sym, tf, new Float64Array());
            seriesChanged();
            m.invalidate();
            setDataError(isApiError(err) ? err.message : "Could not load bars.");
          })
          .finally(() => {
            if (!abort.signal.aborted) setLoading(false);
          });
      };

      // Ticks, closes and gaps: see liveFeed.ts.
      const feed = new LiveFeed(m.chart, chartSeries, tf, {
        reload: load,
        barOpened: seriesChanged,
        invalidate: () => m.invalidate(),
      });
      const unsubscribe = marketStream.subscribe(sym, tf, (e) => feed.onEvent(e));
      load();
      onCleanup(() => {
        abort.abort();
        pager.cancel();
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
      <Show when={lineError()}>
        <div class="chart-older chart-line-error" role="alert">
          {lineError()}
        </div>
      </Show>
      <Show when={drawingsSyncProblem()}>
        {(p) => (
          <div class="chart-older chart-sync-error" role="status">
            Drawings not synced: {p().message}
          </div>
        )}
      </Show>
      <Show when={olderLoading()}>
        <div class="chart-older" role="status">
          Loading older bars…
        </div>
      </Show>
      <Show when={!olderLoading() && olderError()}>
        <div class="chart-older chart-line-error" role="status">
          No older bars: {olderError()}
        </div>
      </Show>
    </div>
  );
}
