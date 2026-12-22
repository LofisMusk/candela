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
import { splitSymbol, symbolVenue, timeframeLabel } from "../market/format";
import { quotes, watchQuote } from "../market/quotes";
import { marketStream } from "../market/stream";
import type { IndicatorRef } from "../pine/storage";
import {
  VOLUME_UID,
  chartIndicators,
  chartIndicatorsSnapshot,
  setIndicatorViews,
  setLogReader,
} from "../pine/store";
import { findRange } from "../market/ranges";
import {
  activeLook,
  chartBackgroundVar,
  dateRequest,
  pendingRange,
  setPendingRange,
  symbol,
  theme,
  timeframe,
  volumePref,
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
  type StatusRow,
} from "./engine";
import { ensureLibraries, librariesRevision } from "../pine/libraries";
import { HistoryPager } from "./history";
import { IndicatorSync } from "./indicatorSync";
import { RequestFeed } from "./requests";
import { scriptContext } from "./scriptContext";
import LegendButtons from "./LegendButtons";
import { LiveFeed } from "./liveFeed";
import { chartTypeJson, chartTypeSuffix } from "./look";
import { chartSeries, seriesChanged } from "./series";
import { lineError, useTradingLines } from "../paper/linesSync";
import { priceScale } from "./priceScale";
import { strategyMarkers } from "../strategy/store";
import { HISTORY_BARS, NewerPager, SeriesCache, covers, planLoad } from "./window";
import "./chart.css";

/** Fewer preview bars than this look worse than the old chart for a moment longer. */
const MIN_PREVIEW_BARS = 60;
const NOTICE_MS = 6000;

/** Where to put the view once bars are on the chart. */
type Goal =
  | { at: "latest" }
  /** The bar open at `time` in the middle (go to date). */
  | { at: "center"; time: number }
  /** The bar open at `time` at the right edge (timeframe change). */
  | { at: "end"; time: number };

/** What a right click hit, with its client coordinates. */
export type ChartTarget = { x: number; y: number } & (
  | { on: "priceAxis" }
  /** An indicator's or the volume's (`VOLUME_UID`) status line. */
  | { on: "indicator"; uid: string }
  | { on: "drawing"; id: string }
  /** Anywhere else; the price only over the price pane. */
  | { on: "pane"; price?: number }
);

export interface ChartViewProps {
  /** A click or tap on an indicator's status line (client coordinates). */
  onIndicatorTap?: (uid: string, clientX: number, clientY: number) => void;
  /** The settings button of an indicator's status line (mouse). */
  onIndicatorSettings?: (uid: string) => void;
  /** Right click on the chart (desktop). */
  onContextMenu?: (target: ChartTarget) => void;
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

  // Newer pages of a window of the past (go to date); see window.ts.
  let feed: LiveFeed | undefined;
  /** Loads the active series again and puts the view at the goal. */
  let reload: ((goal: Goal) => void) | undefined;
  /** The chart shows bars that end before the present. */
  let windowed = false;
  const newerPager = new NewerPager({
    fetchRange: (from, to, signal) =>
      getBars({ ...series, from, to, signal }).then((r) => flattenBars(r.bars)),
    onReaching: () => feed?.loading(),
    onPage: (flat, reached) => {
      chartSeries.append(flat);
      if (reached) {
        windowed = false;
        feed?.loaded();
      } else feed?.detach();
      seriesChanged();
      refreshViews();
      mounted()?.invalidate();
    },
  });
  const cache = new SeriesCache();

  const [notice, setNotice] = createSignal<string>();
  let noticeTimer: ReturnType<typeof setTimeout> | undefined;
  const showNotice = (text: string) => {
    setNotice(text);
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => setNotice(undefined), NOTICE_MS);
  };
  onCleanup(() => clearTimeout(noticeTimer));

  // Status line under the mouse, for its buttons.
  const [hovered, setHovered] = createSignal<{ row: StatusRow; uid: string }>();
  const hover = (x: number, y: number) => {
    const row = mounted()
      ?.chart.statusRows()
      .find(
        ({ rect: r }) =>
          y >= r.y && y < r.y + r.h && x < r.x + r.w + (hovered() ? 90 : 0),
      );
    const uid = row && (row.kind === "volume" ? VOLUME_UID : sync()?.uidOf(row.id));
    if (!row || !uid) setHovered(undefined);
    else if (hovered()?.uid !== uid) setHovered({ row, uid });
  };

  /** The indicator (or `VOLUME_UID`) whose status line is at (x, y) in CSS px. */
  const statusLineAt = (x: number, y: number): string | undefined => {
    const chart = mounted()?.chart;
    const onVolume = chart
      ?.statusRows()
      .some(
        ({ kind, rect: r }) =>
          kind === "volume" && x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h,
      );
    if (onVolume) return VOLUME_UID;
    const id = chart?.indicatorAt(x, y);
    return id === undefined ? undefined : sync()?.uidOf(id);
  };

  /** What is at (x, y) in CSS px, for the context menu. */
  const targetAt = (x: number, y: number, e: MouseEvent): ChartTarget => {
    const at = { x: e.clientX, y: e.clientY };
    const chart = mounted()?.chart;
    if (!chart) return { ...at, on: "pane" };
    if (priceScale.onPriceAxis(x, y)) return { ...at, on: "priceAxis" };
    const uid = statusLineAt(x, y);
    if (uid) return { ...at, on: "indicator", uid };
    const id = chart.drawingAt(x, y);
    if (id) return { ...at, on: "drawing", id };
    const hit = chart.hitAt(x, y);
    const price = hit.area === "pane" && hit.pane === 0 ? chart.priceAt(y) : Number.NaN;
    return { ...at, on: "pane", price: Number.isFinite(price) ? price : undefined };
  };

  const pollTradingLines = useTradingLines(mounted);

  onMount(() => {
    let disposed = false;
    let unbindDrawings: (() => void) | undefined;
    let unbindScale: (() => void) | undefined;
    Promise.all([
      mountChart(canvas, {
        afterRender: () => {
          pager.poll();
          newerPager.poll();
          if (mounted()?.chart.takeLatestRequest()) reload?.({ at: "latest" });
          requestFeed.poll();
          pollDrawings();
          pollTradingLines();
          priceScale.poll();
        },
        onHover: hover,
        onTap: (x, y, e) => {
          const uid = statusLineAt(x, y);
          if (uid) props.onIndicatorTap?.(uid, e.clientX, e.clientY);
        },
        onContextMenu: props.onContextMenu
          ? (x, y, e) => props.onContextMenu?.(targetAt(x, y, e))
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
      newerPager.stop();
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

  // The volume columns: shown, hidden or removed.
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    m.chart.setVolume(volumePref() !== "removed", volumePref() === "shown");
    m.invalidate();
  });

  // Theme follows the app.
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    m.chart.setTheme(theme());
    m.invalidate();
  });

  // Colours over the theme, and the chart type.
  const appearance = createMemo(() => JSON.stringify(activeLook().appearance));
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    m.chart.setAppearance(appearance());
    m.invalidate();
  });
  const chartType = createMemo(() => chartTypeJson(activeLook()));
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    m.chart.setChartType(chartType());
    // Indicators run on the displayed bars.
    refreshViews();
    m.invalidate();
  });

  // Status line title and price precision.
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    const sym = symbol();
    const q = quotes[sym];
    const { ticker } = splitSymbol(sym);
    const venue = symbolVenue(sym, q?.exchange).join(" · ");
    const delayed = q?.delayedMinutes ? ` · ${q.delayedMinutes} min delayed` : "";
    const type = chartTypeSuffix(activeLook().type);
    m.chart.setTitle(
      `${ticker} · ${timeframeLabel(timeframe())}${type} · ${venue}${delayed}`,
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
      if (!m || !pendingRange()) return;
      // Ranges end now: a window of the past has to go first.
      if (windowed && findRange(pendingRange()!)?.timeframe === series.timeframe)
        reload?.({ at: "latest" });
      else applyRange(m);
    }),
  );

  // Go to date: scroll if the bars are there, else load a window around it.
  createEffect(
    on(
      dateRequest,
      (req) => {
        const m = mounted();
        if (!m || !req) return;
        const flat = chartSeries.bars();
        const last = flat[flat.length - 6];
        const loaded =
          shown?.symbol === symbol() &&
          shown.timeframe === timeframe() &&
          chartSeries.symbol === shown.symbol &&
          chartSeries.timeframe === shown.timeframe;
        if (
          loaded &&
          covers(flat, req.time) &&
          (!windowed || (last !== undefined && last > req.time))
        ) {
          m.chart.centerOnTime(req.time);
          m.invalidate();
        } else reload?.({ at: "center", time: req.time });
      },
      { defer: true },
    ),
  );

  /** What the chart shows right now (a preview or the loaded series). */
  let shown: { symbol: string; timeframe: string } | undefined;
  /**
   * The time a timeframe change carried over, and where the view landed. While the user
   * has not scrolled since, the next change starts from the original time, so switching
   * back and forth does not drift to the end of ever larger bars.
   */
  let carried: { time: number; landed: number } | undefined;

  /** The goal that keeps the view where it is. */
  const keepView = (m: MountedChart): Goal => {
    const end = m.chart.viewEnd();
    if (!end || end.live) return { at: "latest" };
    return { at: "end", time: carried?.landed === end.time ? carried.time : end.time };
  };

  const applyGoal = (m: MountedChart, goal: Goal) => {
    carried = undefined;
    if (goal.at === "center") m.chart.centerOnTime(goal.time);
    else if (goal.at === "end") {
      m.chart.scrollToViewEnd(goal.time);
      const landed = m.chart.viewEnd()?.time;
      if (landed !== undefined) carried = { time: goal.time, landed };
    }
  };

  // History + live bars; restarts when the symbol, timeframe or chart changes.
  createEffect(
    on([mounted, symbol, timeframe], ([m, sym, tf]) => {
      if (!m) return;
      let abort = new AbortController();
      // Requested series belong to the chart's series: start over.
      requestFeed.reset(m.chart);
      m.chart.clearRequestData();

      // Shows something of the new timeframe at once: the series as it was last seen, or
      // its bars built from the smaller timeframe on screen. The server's bars replace it.
      const showInterim = (goal: Goal) => {
        const target = goal.at === "latest" ? undefined : goal.time;
        let flat = cache.get(sym, tf);
        if (!flat && chartSeries.symbol === sym && !(windowed && !target)) {
          const { timezone, session } = quotes[sym] ?? {};
          if (timezone && session)
            flat = pine()?.previewTimeframe(
              chartSeries.bars(),
              chartSeries.timeframe,
              tf,
              timezone,
              session,
            );
        }
        if (!flat || flat.length / 6 < MIN_PREVIEW_BARS || !covers(flat, target)) return;
        m.chart.setBars(flat);
        shown = { symbol: sym, timeframe: tf };
        applyGoal(m, goal);
        refreshViews();
        m.invalidate();
      };

      const load = (wanted?: Goal) => {
        abort.abort();
        abort = new AbortController();
        const { signal } = abort;
        live.loading();
        // Paging belongs to the series that is being replaced.
        pager.dispose();
        newerPager.stop();
        setLoading(true);
        setDataError(undefined);
        const sameSymbol = shown?.symbol === sym;
        const goal: Goal =
          wanted ?? (sameSymbol && !pendingRange() ? keepView(m) : { at: "latest" });
        if (sameSymbol && shown?.timeframe !== tf && !pendingRange()) showInterim(goal);
        const plan = planLoad(
          goal.at === "latest" ? undefined : goal.time,
          tf,
          Date.now(),
        );
        const giveUp = (why: string) => {
          showNotice(why);
          load({ at: "latest" });
        };
        getBars({ symbol: sym, timeframe: tf, to: plan.to, limit: HISTORY_BARS, signal })
          .then((res) => {
            const flat = flattenBars(res.bars);
            if (plan.window && flat.length === 0)
              return giveUp(`No ${timeframeLabel(tf)} bars that far back.`);
            // The user may have scrolled the preview meanwhile.
            const moved =
              !wanted && shown?.symbol === sym && !pendingRange() ? keepView(m) : goal;
            const view = plan.window && moved.at === "latest" ? goal : moved;
            const first = shown?.symbol !== sym;
            series = { symbol: sym, timeframe: tf };
            windowed = plan.window;
            m.chart.setBars(flat);
            m.chart.setNewerAvailable(windowed);
            shown = series;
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
            if (applyRange(m)) carried = undefined;
            else if (first && view.at === "latest") m.chart.resetView();
            else applyGoal(m, view);
            if (windowed) {
              newerPager.start(m.chart, tf);
              live.detach();
            } else live.loaded();
            seriesChanged();
            requestFeed.extendHistory();
            requestFeed.poll();
            refreshViews();
            m.invalidate();
          })
          .catch((err: unknown) => {
            if (signal.aborted) return;
            const message = isApiError(err) ? err.message : "Could not load bars.";
            if (plan.window) return giveUp(message);
            m.chart.setBars(new Float64Array());
            shown = undefined;
            windowed = false;
            chartSeries.set(sym, tf, new Float64Array());
            seriesChanged();
            m.invalidate();
            setDataError(message);
          })
          .finally(() => {
            if (!signal.aborted) setLoading(false);
          });
      };

      // Ticks, closes and gaps: see liveFeed.ts.
      const live = new LiveFeed(m.chart, chartSeries, tf, {
        reload: () => load(),
        barOpened: seriesChanged,
        invalidate: () => m.invalidate(),
      });
      feed = live;
      reload = load;
      const unsubscribe = marketStream.subscribe(sym, tf, (e) => live.onEvent(e));
      load();
      onCleanup(() => {
        abort.abort();
        pager.cancel();
        newerPager.stop();
        unsubscribe();
        reload = undefined;
        if (!windowed && chartSeries.length)
          cache.set(chartSeries.symbol, chartSeries.timeframe, chartSeries.bars());
      });
    }),
  );

  return (
    <div class="chart-view" style={chartBackgroundVar()}>
      <canvas
        ref={canvas}
        class="chart-canvas"
        aria-label="Price chart"
        onPointerLeave={(e) => {
          const to = e.relatedTarget;
          if (!(to instanceof Element && to.closest(".lg-buttons")))
            setHovered(undefined);
        }}
      />
      <Show when={hovered()}>
        {(h) => (
          <LegendButtons
            row={h().row}
            uid={h().uid}
            onSettings={props.onIndicatorSettings}
            onClose={() => setHovered(undefined)}
          />
        )}
      </Show>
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
      <Show when={notice()}>
        <div class="chart-older chart-notice" role="status">
          {notice()}
        </div>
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
