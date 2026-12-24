import {
  Show,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  untrack,
} from "solid-js";
import { isApiError } from "../api";
import type { BarsResponse } from "../api/types";
import { flattenBars } from "../market/api";
import {
  providerName,
  splitSymbol,
  symbolSource,
  timeframeLabel,
} from "../market/format";
import { quotes, watchQuote } from "../market/quotes";
import { marketStream } from "../market/stream";
import type { IndicatorRef } from "../pine/storage";
import {
  VOLUME_UID,
  chartIndicators,
  chartIndicatorsSnapshot,
  removeChartIndicator,
  setChartIndicatorVisible,
} from "../pine/store";
import { findRange } from "../market/ranges";
import type { ChartState } from "../state/chartState";
import { activeChart, theme } from "../state/workspace";
import { workspaceSyncProblem } from "../state/workspaceSync";
import {
  bindDrawings,
  drawingsSyncProblem,
  type DrawingBinding,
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
import { loadBars } from "./barLoader";
import { CompareFeed } from "./compareFeed";
import { compared, patchCompared, removeCompared } from "./compareStore";
import { crosshairLink } from "./crosshairLink";
import { HistoryPager } from "./history";
import { IndicatorSync } from "./indicatorSync";
import { RequestFeed, timeframeMs } from "./requests";
import { scriptContext } from "./scriptContext";
import LegendButtons from "./LegendButtons";
import LoadNote from "./LoadNote";
import { LiveFeed, type FeedSeries } from "./liveFeed";
import { chartTypeJson } from "./look";
import { notice, showNotice } from "./notice";
import { chartTitle } from "./title";
import { chartSpan } from "./chartSpan";
import { replay } from "./replay";
import { setBarsAt, takeReplayTime } from "./replayBars";
import {
  SeriesLoad,
  describeProblem,
  type LoadProblem,
  type LoadStatus,
} from "./seriesLoad";
import { SessionUnknown, sessionKnown } from "./sessionKnown";
import { lineError, useTradingLines } from "../paper/linesSync";
import { practice } from "../paper/practiceStore";
import { strategyMarkers } from "../strategy/store";
import { viewLink, within, type SharedView } from "./viewLink";
import { HISTORY_BARS, NewerPager, SeriesCache, covers, planLoad } from "./window";
import "./chart.css";

/** Fewer preview bars than this look worse than the old chart for a moment longer. */
const MIN_PREVIEW_BARS = 60;

/** A replay starts with at least this many bars before it, if there are any. */
const REPLAY_LEAD = 150;

/** How long the leading chart has to rest before a far away one loads other bars. */
const FOLLOW_DELAY_MS = 300;

/** Where to put the view once bars are on the chart. */
type Goal =
  | { at: "latest" }
  /** The bar open at `time` in the middle (go to date). */
  | { at: "center"; time: number }
  /** The bar open at `time` at the right edge (timeframe change). */
  | { at: "end"; time: number };

/**
 * Why other bars are loaded: the user asked for the place (the charts that follow this one
 * go there, too), or another chart is there.
 */
type LoadReason = "user" | "follow";

/** What a right click hit, with its client coordinates. */
export type ChartTarget = { x: number; y: number } & (
  | { on: "priceAxis" }
  /** An indicator's or the volume's (`VOLUME_UID`) status line. */
  | { on: "indicator"; uid: string }
  | { on: "drawing"; id: string }
  /** A compared symbol's status line. */
  | { on: "compare"; symbol: string }
  /** Anywhere else; the price only over the price pane. */
  | { on: "pane"; price?: number }
);

export interface ChartViewProps {
  /** The chart to show; it stays the same for the life of the view. */
  chart: ChartState;
  /** A click or tap on the title (symbol, interval, source) of the chart. */
  onTitle?: () => void;
  /** A click or tap on an indicator's status line (client coordinates). */
  onIndicatorTap?: (uid: string, clientX: number, clientY: number) => void;
  /** The settings button of an indicator's status line (mouse). */
  onIndicatorSettings?: (uid: string) => void;
  /** A click on a compared symbol's status line, or its settings button. */
  onCompare?: () => void;
  /** Right click on the chart (desktop). */
  onContextMenu?: (target: ChartTarget) => void;
}

/**
 * One chart with its symbol and timeframe: history from GET /bars (older pages
 * while scrolling back), live bar updates from the WebSocket, and the indicators
 * from the Pine store.
 */
export default function ChartView(props: ChartViewProps) {
  const own = untrack(() => props.chart);
  const {
    symbol,
    timeframe,
    volumePref,
    activeLook,
    dateRequest,
    pendingRange,
    setPendingRange,
    mounted,
    setMounted,
    priceScale,
    series: chartSeries,
    seriesChanged,
    setIndicatorViews,
    setLogReader,
  } = own;
  /** Messages that are not about a certain chart show on the active one. */
  const isActive = () => activeChart() === own;
  /** Why changes are not reaching the server; one line at a time. */
  const syncProblem = () => {
    const drawings = drawingsSyncProblem(own);
    if (drawings) return `Drawings not synced: ${drawings.message}`;
    return isActive() ? workspaceSyncProblem() : undefined;
  };
  let canvas!: HTMLCanvasElement;
  const [drawings, setDrawings] = createSignal<DrawingBinding>();
  const [sync, setSync] = createSignal<IndicatorSync>();
  const [pine, setPine] = createSignal<PineEngine>();
  const [failure, setFailure] = createSignal<string>();
  const [loadStatus, setLoadStatus] = createSignal<LoadStatus>({});
  const seriesLoad = new SeriesLoad(setLoadStatus);
  /** No bars for the chart's symbol and timeframe yet, and it goes on trying. */
  const loading = createMemo(
    () => !!loadStatus().busy || loadStatus().retryAt !== undefined,
  );
  /** What is on the canvas (if anything) belongs to another symbol or timeframe. */
  const [bare, setBare] = createSignal(true);
  /** The provider behind the chart's symbol, for display. */
  const sourceName = () =>
    providerName(quotes[symbol()]?.source) ?? symbolSource(symbol());
  const [olderLoading, setOlderLoading] = createSignal(false);
  const [olderError, setOlderError] = createSignal<string>();
  const [dataError, setDataError] = createSignal<string>();

  // The series older pages are fetched for; set when a series (re)loads.
  let series = { symbol: symbol(), timeframe: timeframe() };
  const pager = new HistoryPager({
    fetchOlder: (to, limit, signal) =>
      loadBars({ ...series, to, limit, signal }).then((r) => flattenBars(r.bars)),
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
    fetchBars: (q) => loadBars(q).then((r) => flattenBars(r.bars)),
    subscribe: (sym, tf, listener) => marketStream.subscribe(sym, tf, listener),
    chartSpan: () => chartSpan(own),
    onChange: () => {
      refreshViews();
      mounted()?.invalidate();
    },
  });

  // The compared symbols, over the same stretch of time as the chart's bars.
  const compareFeed = new CompareFeed({
    fetchBars: ({ signal, ...q }) =>
      loadBars({ ...q, signal }).then((r) => flattenBars(r.bars)),
    subscribe: (sym, tf, listener) => marketStream.subscribe(sym, tf, listener),
    onChange: () => mounted()?.invalidate(),
  });
  const coverCompared = () => {
    if (chartSeries.length)
      compareFeed.cover(chartSeries.bars()[0]!, chartSeries.loadedTo);
  };
  /** Copies the engine's bars to the series: during a replay they end at its time. */
  const copyBars = () => {
    const m = mounted();
    if (!m) return;
    const { symbol: sym, timeframe: tf, loadedTo } = chartSeries;
    chartSeries.set(sym, tf, m.chart.sourceBars());
    chartSeries.loadedTo = loadedTo;
    syncPractice();
  };
  /** Whether the chart has its own series' bars up to `time`, not those of a preview. */
  const complete = (time: number) => {
    const { symbol: sym, timeframe: tf, loadedTo } = chartSeries;
    return (
      shown?.symbol === sym &&
      shown.timeframe === tf &&
      (loadedTo === undefined || loadedTo >= time)
    );
  };
  /** The practice account goes through the bars of the chart that leads the replay. */
  const syncPractice = () => {
    if (untrack(replay.leader) !== own.id) return;
    const time = mounted()?.chart.replay()?.time;
    if (time === undefined || !complete(time)) return;
    const { symbol: sym, timeframe: tf } = chartSeries;
    // Which bars had closed depends on the trading hours.
    const quote = untrack(() => quotes[sym]);
    if (!quote?.timezone) return;
    practice.sync({
      symbol: sym,
      context: JSON.stringify(scriptContext(sym, tf, quote)),
      flat: chartSeries.bars(),
      time,
    });
  };
  const endOf = (flat: Float64Array) =>
    flat.length
      ? flat[flat.length - 6]! + (timeframeMs(series.timeframe) ?? 0)
      : undefined;

  // Newer pages of a window of the past (go to date); see window.ts.
  let feed: LiveFeed | undefined;
  /** Loads the active series again and puts the view at the goal. */
  let reload: ((goal: Goal, why?: LoadReason) => void) | undefined;
  /** The chart shows bars that end before the present. */
  let windowed = false;
  const newerPager = new NewerPager({
    fetchRange: (from, to, signal) =>
      loadBars({ ...series, from, to, signal }).then((r) => flattenBars(r.bars)),
    onReaching: () => feed?.loading(),
    onPage: (flat, reached) => {
      if (replay.time() === undefined) chartSeries.append(flat);
      else copyBars();
      chartSeries.loadedTo = reached ? undefined : (endOf(flat) ?? chartSeries.loadedTo);
      if (reached) {
        windowed = false;
        feed?.loaded();
      } else feed?.detach();
      coverCompared();
      requestFeed.extendHistory();
      seriesChanged();
      refreshViews();
      mounted()?.invalidate();
    },
  });
  const cache = new SeriesCache();

  /** What a status line stands for. `key` tells them apart. */
  type LineTarget = { key: string } & (
    { on: "indicator"; uid: string } | { on: "compare"; symbol: string }
  );
  const lineTarget = (row: StatusRow): LineTarget | undefined => {
    if (row.kind === "compare") {
      const sym = compareFeed.symbolOf(row.id);
      return sym ? { key: `compare ${sym}`, on: "compare", symbol: sym } : undefined;
    }
    const uid = row.kind === "volume" ? VOLUME_UID : sync()?.uidOf(row.id);
    return uid ? { key: uid, on: "indicator", uid } : undefined;
  };

  // Status line under the mouse, for its buttons.
  const [hovered, setHovered] = createSignal<{ row: StatusRow; target: LineTarget }>();
  /** The title's area while the mouse is over it. */
  const [titleHover, setTitleHover] = createSignal<StatusRow["rect"]>();
  const hover = (x: number, y: number) => {
    const chart = mounted()?.chart;
    const onTitle = props.onTitle && chart?.titleAt(x, y);
    setTitleHover((was) => (onTitle ? (was ?? chart?.titleRect()) : undefined));
    // The crosshair would cross the title out.
    if (onTitle) chart?.pointerLeave();
    const row = mounted()
      ?.chart.statusRows()
      .find(
        ({ rect: r }) =>
          y >= r.y && y < r.y + r.h && x < r.x + r.w + (hovered() ? 90 : 0),
      );
    const target = row && lineTarget(row);
    if (!row || !target) setHovered(undefined);
    else if (hovered()?.target.key !== target.key) setHovered({ row, target });
  };

  /** Whose status line is at (x, y) in CSS px. */
  const statusLineAt = (x: number, y: number): LineTarget | undefined => {
    const row = mounted()
      ?.chart.statusRows()
      .find(({ rect: r }) => x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
    return row && lineTarget(row);
  };

  /** What the buttons next to a status line do. */
  const lineActions = (t: LineTarget) => {
    if (t.on === "compare")
      return {
        visible: compared(own).find((i) => i.symbol === t.symbol)?.visible ?? true,
        onVisible: (visible: boolean) => patchCompared(t.symbol, { visible }, own),
        onSettings: props.onCompare,
        onRemove: () => removeCompared(t.symbol, own),
      };
    const { uid } = t;
    const settings = props.onIndicatorSettings;
    return {
      visible:
        uid === VOLUME_UID
          ? volumePref() === "shown"
          : (chartIndicators(own).find((i) => i.uid === uid)?.visible ?? true),
      onVisible: (visible: boolean) => setChartIndicatorVisible(uid, visible, own),
      onSettings: uid !== VOLUME_UID && settings ? () => settings(uid) : undefined,
      onRemove: () => removeChartIndicator(uid, own),
    };
  };

  /** What is at (x, y) in CSS px, for the context menu. */
  const targetAt = (x: number, y: number, e: MouseEvent): ChartTarget => {
    const at = { x: e.clientX, y: e.clientY };
    const chart = mounted()?.chart;
    if (!chart) return { ...at, on: "pane" };
    if (priceScale.onPriceAxis(x, y)) return { ...at, on: "priceAxis" };
    const line = statusLineAt(x, y);
    if (line) return { ...at, ...line };
    const id = chart.drawingAt(x, y);
    if (id) return { ...at, on: "drawing", id };
    const hit = chart.hitAt(x, y);
    const price = hit.area === "pane" && hit.pane === 0 ? chart.priceAt(y) : Number.NaN;
    return { ...at, on: "pane", price: Number.isFinite(price) ? price : undefined };
  };

  const pollTradingLines = useTradingLines(own);

  onMount(() => {
    let disposed = false;
    let unbindScale: (() => void) | undefined;
    let crosshair: ReturnType<typeof crosshairLink.bind> | undefined;
    Promise.all([
      mountChart(canvas, {
        afterRender: () => {
          pager.poll();
          newerPager.poll();
          if (mounted()?.chart.takeLatestRequest()) {
            // The others go there once the bars are here.
            mounted()?.chart.takeViewMove();
            reload?.({ at: "latest" }, "user");
          }
          requestFeed.poll();
          if (replay.leader() === own.id) replay.poll();
          crosshair?.poll();
          link?.poll();
          drawings()?.poll();
          pollTradingLines();
          priceScale.poll();
        },
        onHover: hover,
        onTitle: () => props.onTitle?.(),
        onTap: (x, y, e) => {
          if (replay.picking()) {
            const chart = mounted()?.chart;
            const onBars = chart?.hitAt(x, y).area === "pane";
            const time = onBars ? chart?.replayTimeAt(x) : undefined;
            if (time !== undefined) replay.jump(time, own.id);
            return;
          }
          const line = statusLineAt(x, y);
          if (line?.on === "indicator")
            props.onIndicatorTap?.(line.uid, e.clientX, e.clientY);
          else if (line) props.onCompare?.();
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
        practice.bind(pine.openPractice);
        setSync(s);
        setLogReader(() => (uid: string) => s.logs(uid));
        compareFeed.bind(m.chart);
        unbindScale = priceScale.bind(m.chart, m.invalidate);
        crosshair = crosshairLink.bind(m.chart, m.invalidate);
        link = viewLink.bind({
          id: own.id,
          chart: m.chart,
          timeframe: () => shown?.timeframe,
          follow,
        });
        setDrawings(bindDrawings(own, m.chart, m.invalidate));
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
      drawings()?.unbind();
      unbindScale?.();
      crosshair?.unbind();
      link?.unbind();
      clearTimeout(followTimer);
      pager.dispose();
      newerPager.stop();
      requestFeed.dispose();
      compareFeed.dispose();
      sync()?.clear();
      setIndicatorViews({});
      setLogReader(() => () => []);
      // chartSeries keeps the last bars: on phones the chart unmounts on other
      // tabs and the strategy tester (More → Strategy Tester) still reads them.
      mounted()?.dispose();
      setMounted(undefined);
    });
  });

  // Time sync: another chart was moved (viewLink.ts).
  let link: ReturnType<typeof viewLink.bind> | undefined;
  let followTimer: ReturnType<typeof setTimeout> | undefined;
  /** The bars of the active symbol and timeframe are on the chart, and no others come. */
  let settled = false;
  /** Asking for bars of `key` at `time` (`before`: or earlier) brought none. */
  let missing: { key: string; time: number; before: boolean } | undefined;
  const follow = (view: SharedView) => {
    clearTimeout(followTimer);
    const m = mounted();
    // `load` comes back here.
    if (!m || !settled || !chartSeries.length) return;
    const { symbol: sym, timeframe: tf } = series;
    const flat = chartSeries.bars();
    const now = replay.time();
    const reachable = within(view, {
      timeframe: tf,
      first: flat[0]!,
      last: flat[flat.length - 6]!,
      oldest: pager.done || pager.blocked,
      latest: now === undefined ? !windowed : complete(now),
    });
    if (reachable) {
      const { from, to, bars, space, live } = view;
      m.chart.followView(from, to, bars, space, live, view.timeframe === tf);
      return m.invalidate();
    }
    // The leader of a replay keeps the bars it steps through.
    if (now !== undefined && replay.leader() === own.id) return;
    const time = view.to - 1;
    if (
      !view.live &&
      missing?.key === `${sym} ${tf}` &&
      (missing.before ? time <= missing.time : time === missing.time)
    )
      return;
    followTimer = setTimeout(
      () => reload?.(view.live ? { at: "latest" } : { at: "end", time }, "follow"),
      FOLLOW_DELAY_MS,
    );
  };

  // Bar replay: the engine hides what came later, `load` gets the bars around its time.
  const covered = (time: number) =>
    !loading() &&
    shown?.symbol === symbol() &&
    shown.timeframe === timeframe() &&
    chartSeries.length >= REPLAY_LEAD &&
    (chartSeries.loadedTo === undefined || chartSeries.loadedTo > time);
  createEffect(
    on(mounted, (m) => {
      if (!m) return;
      const changed = () => {
        copyBars();
        seriesChanged();
        requestFeed.extendHistory();
        refreshViews();
        m.invalidate();
      };
      /** There were no bars before the replay time until now. */
      const showedFirst = () => {
        setDataError(undefined);
        coverCompared();
      };
      const unbind = replay.bind(own.id, {
        jump(time) {
          // At once, also when other bars have to be loaded: nothing later stays visible.
          m.chart.startReplay(time);
          changed();
          if (!covered(time)) reload?.({ at: "latest" });
        },
        follow(time) {
          m.chart.followReplay(time);
          // Larger bars than the leading chart's: most steps show nothing new.
          if (m.chart.sourceBars().length === chartSeries.bars().length)
            return m.invalidate();
          const first = !chartSeries.length;
          changed();
          if (first) showedFirst();
        },
        step() {
          // Positions on another symbol have to be closed first (ReplayDialogs).
          if (loading() || practice.conflict()) return "waiting";
          const first = !chartSeries.length;
          if (!m.chart.stepReplay()) return m.chart.replay()?.waiting ? "waiting" : "end";
          changed();
          if (first) showedFirst();
          return "stepped";
        },
        leave() {
          m.chart.stopReplay();
          m.chart.takeLatestRequest();
          changed();
          if (windowed || loading() || loadStatus().problem || dataError())
            reload?.({ at: "latest" });
        },
        state() {
          const s = m.chart.replay();
          return s && { time: s.time, end: !s.canStep && !s.waiting && !loading() };
        },
        covers: (time) => !loading() && practice.ready() && complete(time),
      });
      onCleanup(unbind);
    }),
  );
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    m.chart.setPickingReplay(replay.picking());
    m.invalidate();
  });

  // Drawings belong to the symbol (timeframe changes keep them).
  createEffect(
    on([mounted, symbol], ([m, sym]) => {
      if (m) drawings()?.load(sym);
    }),
  );

  // The strategy tester's trades.
  createEffect(() => {
    const m = mounted();
    if (!m) return;
    const markers = strategyMarkers(own);
    try {
      if (markers.length) m.chart.setTradeMarkers(JSON.stringify(markers));
      else m.chart.clearTradeMarkers();
    } catch (err) {
      console.error("setTradeMarkers failed", err);
    }
    m.invalidate();
  });

  // Compared symbols; their quotes give the session, the decimals and the time zone.
  const comparedSymbols = createMemo(() => compared(own).map((i) => i.symbol), [], {
    equals: (a, b) => a.length === b.length && a.every((s, i) => s === b[i]),
  });
  createEffect(() => {
    const stops = comparedSymbols().map(watchQuote);
    onCleanup(() => stops.forEach((stop) => stop()));
  });
  createEffect(() => {
    if (!mounted()) return;
    compareFeed.setLines(
      compared(own).map(({ symbol: sym, color, scale, visible }) => {
        const q = quotes[sym];
        // `decimals` is a guess until the symbol is resolved.
        const precision = q?.tickSize === undefined ? undefined : q.decimals;
        const { ticker } = splitSymbol(sym);
        return {
          symbol: sym,
          styleJson: JSON.stringify({ title: ticker, color, scale, visible, precision }),
          infoJson: q?.timezone ? JSON.stringify(scriptContext(sym, "", q)) : "",
        };
      }),
    );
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
    const delayed = q?.delayedMinutes ? ` · ${q.delayedMinutes} min delayed` : "";
    m.chart.setTitle(chartTitle(own) + delayed);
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
      syncPractice();
      requestFeed.poll();
      refreshViews();
      m.invalidate();
    }),
  );

  // Indicators: the store's list, re-applied on every change and every mount.
  createEffect(
    on(
      [mounted, sync, () => JSON.stringify(chartIndicators(own)), librariesRevision],
      ([m, s]) => {
        if (!m || !s) return;
        const list = chartIndicatorsSnapshot(own);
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
    const since = range.since(replay.time() ?? Date.now());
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
      // Ranges end now (or at the replay time): a window of the past has to go first.
      if (
        windowed &&
        replay.time() === undefined &&
        findRange(pendingRange()!)?.timeframe === series.timeframe
      )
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
      // Requested series belong to the chart's series: start over.
      requestFeed.reset(m.chart);
      m.chart.clearRequestData();
      compareFeed.setTimeframe(tf);

      // Shows something of the new timeframe at once: the series as it was last seen, or
      // its bars built from the smaller timeframe on screen. The server's bars replace it.
      const showInterim = (goal: Goal) => {
        const target = goal.at === "latest" ? replay.time() : goal.time;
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
        setBarsAt(m.chart, flat, replay.time());
        shown = { symbol: sym, timeframe: tf };
        applyGoal(m, goal);
        refreshViews();
        m.invalidate();
      };

      const showsOwn = () => shown?.symbol === sym && shown.timeframe === tf;
      /** Bars of another symbol or timeframe must not pass for this one's. */
      const clear = () => {
        // Already done for an earlier try.
        if (!shown && chartSeries.symbol === sym && chartSeries.timeframe === tf) return;
        m.chart.setBars(new Float64Array());
        shown = undefined;
        windowed = false;
        chartSeries.set(sym, tf, new Float64Array());
        setBare(true);
        seriesChanged();
        m.invalidate();
      };

      const load = (wanted?: Goal, why?: LoadReason) => {
        clearTimeout(followTimer);
        settled = false;
        live.loading();
        // Paging belongs to the series that is being replaced.
        pager.dispose();
        newerPager.stop();
        setDataError(undefined);
        takeReplayTime(m.chart, replay.time());
        const replayed = replay.time();
        const sameSymbol = shown?.symbol === sym;
        const shared = link?.view();
        const start: Goal =
          shared && !shared.live && !pendingRange()
            ? { at: "end", time: shared.to - 1 }
            : { at: "latest" };
        let goal: Goal = wanted ?? (sameSymbol && !pendingRange() ? keepView(m) : start);
        if (sameSymbol && shown?.timeframe !== tf && !pendingRange()) showInterim(goal);
        setBare(!showsOwn());
        const planFor = (goal: Goal) =>
          planLoad(goal.at === "latest" ? replayed : goal.time, tf, Date.now());
        let plan = planFor(goal);
        /** The time in the past that was asked for: without its bars, show the latest. */
        const past = () => (plan.window && goal.at !== "latest" ? goal.time : undefined);
        const giveUp = (time: number, message: string, before: boolean) => {
          const key = `${sym} ${tf}`;
          // What was missed on the way back does not replace what was asked for.
          if (why === "follow" || missing?.key !== key) missing = { key, time, before };
          showNotice(
            why === "follow" ? `${splitSymbol(sym).ticker}: ${message}` : message,
          );
          // A chart that only follows stays where it is.
          load(why === "follow" ? keepView(m) : { at: "latest" });
        };
        const show = (res: BarsResponse) => {
          const flat = flattenBars(res.bars);
          const time = past();
          if (time !== undefined && flat.length === 0)
            return giveUp(time, `No ${timeframeLabel(tf)} bars that far back.`, true);
          // The user may have scrolled the preview meanwhile.
          const moved =
            !wanted && shown?.symbol === sym && !pendingRange() ? keepView(m) : goal;
          const view = plan.window && moved.at === "latest" ? goal : moved;
          const first = shown?.symbol !== sym;
          series = { symbol: sym, timeframe: tf };
          windowed = plan.window;
          const known = setBarsAt(m.chart, flat, replay.time());
          m.chart.setNewerAvailable(windowed);
          shown = series;
          chartSeries.set(sym, tf, known);
          if (windowed) chartSeries.loadedTo = endOf(flat) ?? plan.to;
          if (replay.time() !== undefined) {
            syncPractice();
            if (!chartSeries.length)
              setDataError(
                `${splitSymbol(sym).ticker} has no ${timeframeLabel(tf)} bars before the replay time.`,
              );
          }
          // Older pages go to the chart and to the series copy (strategy tester).
          pager.reset({
            wantsHistoryBefore: () => m.chart.wantsHistoryBefore(),
            historyRequestFailed: () => m.chart.historyRequestFailed(),
            prependBars: (older) => {
              const n = m.chart.prependBars(older);
              if (replay.time() !== undefined) copyBars();
              else chartSeries.prepend(older);
              if (n) seriesChanged();
              requestFeed.extendHistory();
              coverCompared();
              return n;
            },
          });
          const ranged = applyRange(m);
          if (ranged) carried = undefined;
          else if (first && view.at === "latest") m.chart.resetView();
          else applyGoal(m, view);
          if (windowed) {
            newerPager.start(m.chart, tf);
            live.detach();
          } else live.loaded();
          settled = true;
          link?.loaded(ranged || goal.at === "center" || why === "user");
          coverCompared();
          seriesChanged();
          requestFeed.extendHistory();
          requestFeed.poll();
          refreshViews();
          m.invalidate();
        };
        seriesLoad.start({
          request: (signal, retry) => {
            // The user may have scrolled the chart's own bars since the last try.
            if (retry && !wanted && showsOwn() && !pendingRange()) goal = keepView(m);
            plan = planFor(goal);
            return Promise.all([
              loadBars({
                symbol: sym,
                timeframe: tf,
                to: plan.to,
                limit: HISTORY_BARS,
                signal,
              }),
              // Which bars had closed by the replay time depends on the trading hours.
              replayed === undefined ? undefined : sessionKnown(sym, signal),
            ]).then(([res]) => res);
          },
          done: show,
          slow: () => {
            if (!showsOwn()) clear();
          },
          describe: (err): LoadProblem =>
            err instanceof SessionUnknown
              ? { text: err.message, temporary: false, again: true }
              : describeProblem(err, untrack(sourceName)),
          failed: (problem) => {
            const time = past();
            if (time !== undefined) {
              giveUp(time, problem.text, false);
              return false;
            }
            // A preview is worth keeping only while the real bars may still come.
            const loaded = chartSeries.symbol === sym && chartSeries.timeframe === tf;
            if (!showsOwn() || !(problem.temporary || loaded)) clear();
          },
        });
      };

      // Ticks, closes and gaps: see liveFeed.ts.
      const copy: FeedSeries = {
        // In a replay the engine keeps live bars for later.
        update: (...bar) =>
          replay.time() === undefined ? chartSeries.update(...bar) : "ignored",
      };
      const live = new LiveFeed(m.chart, copy, tf, {
        reload: () => load(),
        barOpened: seriesChanged,
        invalidate: () => m.invalidate(),
      });
      feed = live;
      reload = load;
      const unsubscribe = marketStream.subscribe(sym, tf, (e) => live.onEvent(e));
      load();
      onCleanup(() => {
        seriesLoad.stop();
        pager.cancel();
        newerPager.stop();
        unsubscribe();
        reload = undefined;
        if (!windowed && replay.time() === undefined && chartSeries.length)
          cache.set(chartSeries.symbol, chartSeries.timeframe, chartSeries.bars());
      });
    }),
  );

  return (
    <div class="chart-view" style={own.chartBackgroundVar()}>
      <canvas
        ref={canvas}
        class="chart-canvas"
        aria-label="Price chart"
        onPointerLeave={(e) => {
          const to = e.relatedTarget;
          if (!(to instanceof Element && to.closest(".lg-buttons")))
            setHovered(undefined);
          setTitleHover(undefined);
        }}
      />
      <Show when={titleHover()}>
        {(r) => (
          <div
            class="chart-title-hover"
            style={{
              left: `${r().x}px`,
              top: `${r().y}px`,
              width: `${r().w}px`,
              height: `${r().h}px`,
            }}
          />
        )}
      </Show>
      <Show when={hovered()}>
        {(h) => {
          const target = () => h().target;
          return (
            <LegendButtons
              row={h().row}
              {...lineActions(target())}
              onClose={() => setHovered(undefined)}
            />
          );
        }}
      </Show>
      <Show when={failure()}>
        <div class="chart-overlay">{failure()}</div>
      </Show>
      <Show when={!failure() && dataError()}>
        <div class="chart-overlay">{dataError()}</div>
      </Show>
      <Show when={!failure() && !dataError()}>
        <LoadNote
          status={loadStatus()}
          source={sourceName()}
          corner={!bare()}
          onRetry={() => seriesLoad.retry()}
        />
      </Show>
      <Show when={!failure() && !dataError() && (loadStatus().busy || !mounted())}>
        <div class="chart-loading" role="progressbar" aria-label="Loading" />
      </Show>
      <Show when={isActive() && lineError()}>
        <div class="chart-older chart-line-error" role="alert">
          {lineError()}
        </div>
      </Show>
      <Show when={syncProblem()}>
        <div class="chart-older chart-sync-error" role="status">
          {syncProblem()}
        </div>
      </Show>
      <Show when={isActive() && notice()}>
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
