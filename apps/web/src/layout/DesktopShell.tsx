import {
  For,
  Show,
  Suspense,
  createEffect,
  createSignal,
  lazy,
  mergeProps,
  on,
  onCleanup,
  onMount,
  untrack,
  type JSX,
} from "solid-js";
import { useNavigate } from "@solidjs/router";
import { currentUser } from "../auth/session";
import { signOut } from "../auth/signOut";
import { canInstall, promptInstall } from "../pwa";
import { desktopShell } from "../shell";
import TabStrip from "./TabStrip";
import type { ChartTarget } from "../chart/ChartView";
import ChartSettings from "../chart/ChartSettings";
import ChartTypeMenu from "../chart/ChartTypeMenu";
import CompareDialog from "../chart/CompareDialog";
import { compared, patchCompared, removeCompared } from "../chart/compareStore";
import GoToDate from "../chart/GoToDate";
import { chartTypeInfo } from "../chart/look";
import LayoutMenu from "../chart/LayoutMenu";
import ObjectList from "../chart/ObjectList";
import ReplayBar from "../chart/ReplayBar";
import { hiddenByReplay, replay, toggleReplay, visibleQuote } from "../chart/replay";
import ScreenshotMenu from "../chart/ScreenshotMenu";
import { canCapture, downloadScreenshot } from "../chart/screenshot";
import DrawingToolbar from "../drawings/DrawingToolbar";
import FavoritesBar from "../drawings/FavoritesBar";
import StyleBar from "../drawings/StyleBar";
import TextEditor from "../drawings/TextEditor";
import { drawingKey, selectDrawing, textEditId } from "../drawings/store";
import HelpPanel from "../help/HelpPanel";
import { useHistoryKeys } from "../history/keys";
import { redo, redoLabel, undo, undoLabel } from "../history/store";
import { journalEdit } from "../journal/actions";
import NotificationsPanel from "../notifications/NotificationsPanel";
import { unread } from "../notifications/inboxStore";
import { editorRequest, openInEditor } from "../pine/actions";
import IndicatorMenu from "../pine/IndicatorMenu";
import IndicatorSettings from "../pine/IndicatorSettings";
import IndicatorsDialog, { STRATEGIES } from "../pine/IndicatorsDialog";
import TemplatesDialog from "../pine/TemplatesDialog";
import { removeAllIndicators } from "../pine/store";
import { isShortcut, withKeys, type ShortcutId } from "../shortcuts/keymap";
import { testerRequest } from "../strategy/store";
import {
  TIMEFRAMES,
  formatChange,
  formatPercent,
  formatPrice,
  formatVolume,
  parseTimeframe,
  splitSymbol,
  symbolSource,
  symbolVenue,
  timeframeLabel,
} from "../market/format";
import { change } from "../market/quotes";
import { RANGES } from "../market/ranges";
import {
  addToWatchlist,
  chartList,
  chartLook,
  priceScale,
  selectRange,
  setSymbol,
  setThemePref,
  setTimeframe,
  symbol,
  theme,
  timeframe,
} from "../state/workspace";
import { layoutInfo } from "../state/layout";
import Icon, { type IconName } from "../ui/Icon";
import ContextMenu from "../ui/ContextMenu";
import { Confirm } from "../ui/Modal";
import { LogoArea, LogoCredit } from "../ui/LogoArea";
import SymbolLogo from "../ui/SymbolLogo";
import SymbolSearch from "../ui/SymbolSearch";
import { useClock } from "../ui/useClock";
import VersionLabel from "../version/VersionLabel";
import ChartGrid from "./ChartGrid";
import { compareMenu } from "./menus";
import {
  clampWidth,
  loadRightPanel,
  saveRightPanel,
  type RightPanel,
} from "./rightPanel";
import { WatchlistTable } from "./Watchlist";
import type { PaperSide } from "../api/types";
import OrderTicket from "../paper/OrderTicket";
import AlertsPanel from "../alerts/AlertsPanel";
import ChartContextMenu from "../alerts/ChartContextMenu";
import PriceScaleMenu from "../chart/PriceScaleMenu";
import { alertDialog, claimAlertsPanelRequest, openCreateAlert } from "../alerts/store";
import { loadAccounts } from "../paper/store";
import "../ui/tooltip.css";
import "./DesktopShell.css";

// CodeMirror and the Pine language mode load only when the editor is shown.
const PineEditor = lazy(() => import("../pine/PineEditor"));
const TradingPanel = lazy(() => import("../paper/TradingPanel"));
const JournalView = lazy(() => import("../journal/JournalView"));
const CalendarPanel = lazy(() => import("../calendar/CalendarPanel"));
const JournalEditor = lazy(() => import("../journal/JournalEditor"));
const StrategyTester = lazy(() => import("../strategy/StrategyTester"));

interface ToolButtonProps {
  ref?: HTMLButtonElement | ((button: HTMLButtonElement) => void);
  icon: IconName;
  label: string;
  text?: string;
  active?: boolean;
  disabled?: boolean;
  /** On the icon rail: larger, with a styled tooltip on its left. */
  rail?: boolean;
  /** Something new is waiting: a dot on the icon. */
  dot?: boolean;
  /** Set for a button that opens a menu: whether it is open. */
  menuOpen?: boolean;
  /** Set for a button that opens and closes a panel: whether it is open. */
  expanded?: boolean;
  onClick?: (button: HTMLButtonElement) => void;
}

function ToolButton(props: ToolButtonProps) {
  return (
    <button
      ref={props.ref as (button: HTMLButtonElement) => void}
      type="button"
      class="ds-btn"
      classList={{ active: props.active, "tip left": props.rail }}
      disabled={props.disabled}
      aria-label={props.label}
      title={props.rail ? undefined : props.label}
      data-tip={props.rail ? props.label : undefined}
      aria-haspopup={props.menuOpen === undefined ? undefined : "menu"}
      aria-expanded={props.menuOpen ?? props.expanded}
      onClick={(e) => props.onClick?.(e.currentTarget)}
    >
      <span class="nt-badge">
        <Icon name={props.icon} size={props.rail ? 24 : 18} />
        <Show when={props.dot}>
          <i class="nt-dot" />
        </Show>
      </span>
      <Show when={props.text}>
        <span class="ds-btn-text">{props.text}</span>
      </Show>
    </button>
  );
}

/** Opens a panel; the button of the open panel closes it. */
const RailButton = (props: ToolButtonProps & { active: boolean }) => (
  <ToolButton
    {...mergeProps(props, {
      rail: true,
      get expanded() {
        return props.active;
      },
    })}
  />
);

const Sep = () => <span class="ds-sep" aria-hidden="true" />;

type SearchMode = { query: string; add: boolean } | null;
const BOTTOM_TABS = [
  "Pine Editor",
  "Strategy Tester",
  "Paper Trading",
  "Journal",
] as const;
type BottomTab = (typeof BOTTOM_TABS)[number];
const BOTTOM_EMPTY: Record<BottomTab, string> = {
  "Pine Editor": "",
  "Strategy Tester": "",
  "Paper Trading": "",
  Journal: "",
};

const PANEL_KEY = "candela.desktop-panel.v1";
const clampPanel = (h: number) =>
  Math.round(Math.min(Math.max(h, 120), Math.max(160, innerHeight - 220)));

interface PanelPrefs {
  tab: BottomTab;
  open: boolean;
  height: number;
}

function loadPanel(): PanelPrefs {
  const d: PanelPrefs = { tab: "Pine Editor", open: true, height: 260 };
  try {
    const v = JSON.parse(
      localStorage.getItem(PANEL_KEY) ?? "null",
    ) as Partial<PanelPrefs>;
    if (!v) return d;
    return {
      tab: (BOTTOM_TABS as readonly string[]).includes(v.tab ?? "") ? v.tab! : d.tab,
      open: typeof v.open === "boolean" ? v.open : d.open,
      height: typeof v.height === "number" ? clampPanel(v.height) : d.height,
    };
  } catch {
    return d;
  }
}

function savePanel(p: PanelPrefs) {
  try {
    localStorage.setItem(PANEL_KEY, JSON.stringify(p));
  } catch {
    // ignore
  }
}

/** Desktop layout from docs/design.md: toolbars, chart, right panel with rail, bottom panel. */
export default function DesktopShell() {
  let center!: HTMLElement;
  const [search, setSearch] = createSignal<SearchMode>(null);
  const [intervalInput, setIntervalInput] = createSignal<string | null>(null);
  const panel = loadPanel();
  const [bottomTab, setBottomTab] = createSignal<BottomTab>(panel.tab);
  const [bottomOpen, setBottomOpen] = createSignal(panel.open);
  const [bottomHeight, setBottomHeight] = createSignal(panel.height);
  const navigate = useNavigate();
  const [userMenu, setUserMenu] = createSignal(false);
  /** The indicators dialog, optionally opened at a category ("Strategies"). */
  const [indicators, setIndicators] = createSignal<false | true | string>(false);
  const [indicatorMenu, setIndicatorMenu] = createSignal<{
    uid: string;
    x: number;
    y: number;
  }>();
  const [settingsFor, setSettingsFor] = createSignal<string>();
  const [dateDialog, setDateDialog] = createSignal(false);
  /** The chart type menu, by the button it belongs to. */
  const [typeMenu, setTypeMenu] = createSignal<HTMLButtonElement>();
  const [chartSettings, setChartSettings] = createSignal(false);
  const [templates, setTemplates] = createSignal(false);
  const [compareDialog, setCompareDialog] = createSignal(false);
  const [shotMenu, setShotMenu] = createSignal<HTMLButtonElement>();
  const [layoutMenu, setLayoutMenu] = createSignal<HTMLButtonElement>();
  let rail!: HTMLElement;
  let ticketButton!: HTMLButtonElement;
  const right = loadRightPanel();
  /** The open right panel, or the one that was open last. */
  const [rightPanel, setRightPanel] = createSignal<RightPanel>(right.panel);
  const [rightOpen, setRightOpen] = createSignal(right.open);
  const [rightWidth, setRightWidth] = createSignal(right.width);
  const showsRight = (panel: RightPanel) => rightOpen() && rightPanel() === panel;
  const openRight = (panel: RightPanel) => {
    setRightPanel(panel);
    setRightOpen(true);
  };
  const toggleRight = (panel: RightPanel) =>
    showsRight(panel) ? setRightOpen(false) : openRight(panel);
  createEffect(() =>
    saveRightPanel({ panel: rightPanel(), open: rightOpen(), width: rightWidth() }),
  );
  const [chartTarget, setChartTarget] = createSignal<ChartTarget>();
  const [confirmIndicators, setConfirmIndicators] = createSignal(false);
  const openChartMenu = (target: ChartTarget) => {
    setChartTarget(undefined);
    setIndicatorMenu(undefined);
    if (target.on === "indicator") return void setIndicatorMenu(target);
    if (target.on === "drawing") selectDrawing(target.id);
    setChartTarget(target);
  };
  /** Alert to highlight in the panel (opened from a toast or a notification). */
  const [alertHighlight, setAlertHighlight] = createSignal<string>();
  createEffect(() => {
    const req = claimAlertsPanelRequest();
    if (!req) return;
    untrack(() => {
      openRight("alerts");
      setAlertHighlight(req.alertId);
    });
  });
  const [ticketSide, setTicketSide] = createSignal<{ side: PaperSide; n: number }>();
  const openTicket = (side: PaperSide) => {
    void loadAccounts();
    openRight("order");
    setTicketSide({ side, n: (ticketSide()?.n ?? 0) + 1 });
  };
  // The ticket was open before the reload.
  onMount(() => showsRight("order") && void loadAccounts());
  // The editor stays mounted once shown, so switching tabs keeps its undo history.
  const [editorShown, setEditorShown] = createSignal(false);
  createEffect(() => {
    if (bottomOpen() && bottomTab() === "Pine Editor") setEditorShown(true);
  });
  createEffect(() =>
    savePanel({ tab: bottomTab(), open: bottomOpen(), height: bottomHeight() }),
  );
  const showEditor = () => {
    setBottomTab("Pine Editor");
    setBottomOpen(true);
  };
  // "Edit source" and similar requests bring the editor up.
  createEffect(on(editorRequest, (req) => req && showEditor(), { defer: true }));
  // Adding a strategy brings the tester up.
  createEffect(
    on(
      testerRequest,
      () => {
        setBottomTab("Strategy Tester");
        setBottomOpen(true);
      },
      { defer: true },
    ),
  );

  const startResize = (e: PointerEvent) => {
    if (!bottomOpen()) return;
    e.preventDefault();
    const startY = e.clientY;
    const startH = bottomHeight();
    const move = (ev: PointerEvent) =>
      setBottomHeight(clampPanel(startH + startY - ev.clientY));
    const up = () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
  };
  const startRightResize = (e: PointerEvent & { currentTarget: HTMLElement }) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const strip = e.currentTarget;
    const drag = new AbortController();
    const { signal } = drag;
    const move = (ev: PointerEvent) =>
      setRightWidth(clampWidth(rail.getBoundingClientRect().left - 1 - ev.clientX));
    strip.addEventListener("pointermove", move, { signal });
    strip.addEventListener("lostpointercapture", () => drag.abort(), { signal });
    strip.setPointerCapture(e.pointerId);
  };
  const clock = useClock();

  const ticker = () => splitSymbol(symbol()).ticker;

  useHistoryKeys();

  // Typing on the chart: letters open symbol search, digits the interval box.
  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      const inField = !!t && /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName);
      if (isShortcut("pineEditor", e) && !inField) {
        e.preventDefault();
        if (bottomOpen() && bottomTab() === "Pine Editor") setBottomOpen(false);
        else showEditor();
        return;
      }
      if (
        search() ||
        indicators() ||
        settingsFor() ||
        dateDialog() ||
        chartSettings() ||
        templates() ||
        compareDialog() ||
        textEditId() ||
        journalEdit() ||
        alertDialog()
      )
        return;
      const typing = inField || !!t?.isContentEditable;
      const always: [ShortcutId, () => void][] = [
        ["alert", () => openCreateAlert()],
        ["goToDate", () => setDateDialog(true)],
        ["screenshot", () => void downloadScreenshot()],
      ];
      const shortcut = always.find(([id]) => isShortcut(id, e));
      if (shortcut && !typing) {
        e.preventDefault();
        return shortcut[1]();
      }
      // Bar replay; Esc stops picking its start.
      if (replay.active() && !typing) {
        const running = replay.time() !== undefined;
        const action =
          e.key === "Escape" && replay.picking()
            ? () => replay.pick(false)
            : running && isShortcut("replayNext", e)
              ? () => replay.step()
              : running && isShortcut("replayPlay", e)
                ? () => replay.toggle()
                : undefined;
        if (action) {
          e.preventDefault();
          return action();
        }
      }
      // Drawing shortcuts (Alt+T, Alt+H, ..., Delete, Esc, Mod+Alt+H) when the
      // chart canvas does not have focus; on the canvas the engine got them already.
      if (
        !e.defaultPrevented &&
        !inField &&
        !t?.isContentEditable &&
        !(t instanceof HTMLButtonElement && e.key === "Escape") &&
        (e.altKey || e.key === "Delete" || e.key === "Backspace" || e.key === "Escape") &&
        drawingKey(e)
      ) {
        e.preventDefault();
        return;
      }
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
      if (t && (t.isContentEditable || inField)) return;
      if (intervalInput() !== null) {
        if (e.key === "Enter") {
          const tf = parseTimeframe(intervalInput()!);
          if (tf) setTimeframe(tf);
          setIntervalInput(null);
        } else if (e.key === "Escape") setIntervalInput(null);
        else if (e.key === "Backspace")
          setIntervalInput(intervalInput()!.slice(0, -1) || null);
        else if (/^[0-9a-zA-Z]$/.test(e.key)) setIntervalInput(intervalInput() + e.key);
        else return;
        e.preventDefault();
        return;
      }
      const [buy, sell] = [isShortcut("buy", e), isShortcut("sell", e)];
      if (buy || sell) {
        e.preventDefault();
        openTicket(buy ? "buy" : "sell");
      } else if (isShortcut("fullscreen", e)) {
        e.preventDefault();
        toggleFullscreen();
      } else if (isShortcut("indicators", e)) {
        e.preventDefault();
        setIndicators(true);
      } else if (/^[0-9]$/.test(e.key)) {
        e.preventDefault();
        setIntervalInput(e.key);
      } else if (/^[a-zA-Z]$/.test(e.key)) {
        e.preventDefault();
        setSearch({ query: e.key.toUpperCase(), add: false });
      }
    };
    document.addEventListener("keydown", onKey);
    onCleanup(() => document.removeEventListener("keydown", onKey));
  });

  const toggleFullscreen = () => {
    if (document.fullscreenElement) void document.exitFullscreen();
    else void center.requestFullscreen?.();
  };

  const onPick = (sym: string) => {
    if (search()?.add) {
      addToWatchlist(sym);
      openRight("watchlist");
    }
    setSymbol(sym);
    setSearch(null);
  };

  return (
    <div
      class="ds"
      classList={{ "bottom-closed": !bottomOpen(), "right-closed": !rightOpen() }}
      style={{
        "--bottom-h": bottomOpen() ? `${bottomHeight()}px` : undefined,
        "--right-w": `${rightWidth()}px`,
      }}
    >
      <TabStrip />
      <header class="ds-top" aria-label="Top toolbar">
        <div class="ds-user">
          <button
            type="button"
            class="ds-avatar"
            aria-label="Account menu"
            aria-expanded={userMenu()}
            onClick={() => setUserMenu(!userMenu())}
          >
            {(currentUser()?.username ?? "?").slice(0, 2).toUpperCase()}
          </button>
          <Show when={userMenu()}>
            <div class="ds-menu" role="menu" onPointerLeave={() => setUserMenu(false)}>
              <div class="ds-menu-head">
                <b>{currentUser()?.username}</b>
                <span class="muted">{currentUser()?.email}</span>
              </div>
              <button
                type="button"
                role="menuitem"
                onClick={() => setThemePref(theme() === "dark" ? "light" : "dark")}
              >
                <Icon name={theme() === "dark" ? "sun" : "moon"} />
                {theme() === "dark" ? "Light theme" : "Dark theme"}
              </button>
              <Show when={canInstall() && !desktopShell()}>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setUserMenu(false);
                    void promptInstall();
                  }}
                >
                  <Icon name="install" />
                  Install app
                </button>
              </Show>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setUserMenu(false);
                  navigate("/settings/account");
                }}
              >
                <Icon name="gear" />
                Settings
              </button>
              <button type="button" role="menuitem" onClick={() => void signOut()}>
                <Icon name="logout" />
                Sign out
              </button>
            </div>
          </Show>
        </div>
        <button
          type="button"
          class="ds-btn ds-symbol"
          title="Symbol search (start typing on the chart)"
          onClick={() => setSearch({ query: "", add: false })}
        >
          <Icon name="search" />
          <SymbolLogo symbol={symbol()} class="wl-badge" />
          <span>{ticker()}</span>
          <Show when={symbolSource(symbol())}>
            {(source) => <small class="ds-symbol-source">{source()}</small>}
          </Show>
        </button>
        <ToolButton
          icon="plus-circle"
          label="Compare or add symbol"
          active={compareDialog() || compared().length > 0}
          onClick={() => setCompareDialog(true)}
        />
        <Sep />
        <For each={TIMEFRAMES}>
          {(tf) => (
            <button
              type="button"
              class="ds-btn ds-tf"
              classList={{ active: timeframe() === tf }}
              aria-pressed={timeframe() === tf}
              onClick={() => setTimeframe(tf)}
            >
              {timeframeLabel(tf)}
            </button>
          )}
        </For>
        <Show when={!(TIMEFRAMES as readonly string[]).includes(timeframe())}>
          <button type="button" class="ds-btn ds-tf active" aria-pressed="true">
            {timeframeLabel(timeframe())}
          </button>
        </Show>
        <Sep />
        <ToolButton
          icon={chartTypeInfo(chartLook().type).icon}
          label={`Chart type: ${chartTypeInfo(chartLook().type).label}`}
          active={!!typeMenu()}
          menuOpen={!!typeMenu()}
          onClick={(button) => setTypeMenu(typeMenu() ? undefined : button)}
        />
        <Sep />
        <ToolButton
          icon="fx"
          label={withKeys("Indicators", "indicators")}
          text="Indicators"
          active={!!indicators()}
          onClick={() => setIndicators(true)}
        />
        <ToolButton
          icon="templates"
          label="Indicator templates"
          active={templates()}
          onClick={() => setTemplates(true)}
        />
        <Sep />
        <ToolButton
          icon="bell-plus"
          label={withKeys("Create alert", "alert")}
          text="Alert"
          onClick={() => openCreateAlert()}
        />
        <ToolButton
          icon="replay"
          label={replay.active() ? "Exit bar replay" : "Bar replay"}
          text="Replay"
          active={replay.active()}
          disabled={!canCapture()}
          onClick={toggleReplay}
        />
        <Sep />
        <ToolButton
          icon="undo"
          label={withKeys(undoLabel() ? `Undo: ${undoLabel()}` : "Undo", "undo")}
          disabled={!undoLabel()}
          onClick={undo}
        />
        <ToolButton
          icon="redo"
          label={withKeys(redoLabel() ? `Redo: ${redoLabel()}` : "Redo", "redo")}
          disabled={!redoLabel()}
          onClick={redo}
        />
        <span class="ds-spacer" />
        <ToolButton
          icon={layoutInfo(chartList.kind()).icon}
          label={`Layout: ${layoutInfo(chartList.kind()).label}`}
          active={!!layoutMenu()}
          menuOpen={!!layoutMenu()}
          onClick={(button) => setLayoutMenu(layoutMenu() ? undefined : button)}
        />
        <ToolButton
          icon={theme() === "dark" ? "sun" : "moon"}
          label={theme() === "dark" ? "Light theme" : "Dark theme"}
          onClick={() => setThemePref(theme() === "dark" ? "light" : "dark")}
        />
        <ToolButton
          icon="gear"
          label="Chart settings"
          active={chartSettings()}
          onClick={() => setChartSettings(true)}
        />
        <ToolButton
          icon="full"
          label={withKeys("Fullscreen", "fullscreen")}
          onClick={toggleFullscreen}
        />
        <ToolButton
          icon="camera"
          label={withKeys("Screenshot", "screenshot")}
          disabled={!canCapture()}
          active={!!shotMenu()}
          menuOpen={!!shotMenu()}
          onClick={(button) => setShotMenu(shotMenu() ? undefined : button)}
        />
      </header>

      <DrawingToolbar />

      <main class="ds-center" ref={center} aria-label="Chart">
        <div class="ds-chart">
          <ChartGrid
            onTitle={() => setSearch({ query: "", add: false })}
            onIndicatorTap={(uid, x, y) => {
              setIndicatorMenu(undefined);
              setIndicatorMenu({ uid, x, y });
            }}
            onIndicatorSettings={setSettingsFor}
            onCompare={() => setCompareDialog(true)}
            onContextMenu={openChartMenu}
            overlay={() => (
              <>
                <StyleBar />
                <Show when={intervalInput() !== null}>
                  <div class="ds-interval" role="status">
                    <span class="muted">Interval</span>
                    <b>{intervalInput()}</b>
                    <span class="muted">
                      {parseTimeframe(intervalInput()!)
                        ? `→ ${timeframeLabel(parseTimeframe(intervalInput()!)!)}`
                        : ""}
                    </span>
                  </div>
                </Show>
              </>
            )}
          />
          <FavoritesBar />
        </div>
        <ReplayBar />
        <div class="ds-range">
          <For each={RANGES}>
            {(r) => (
              <button
                type="button"
                class="ds-btn small"
                title={`Show ${r.label === "All" ? "all history" : r.label} on ${timeframeLabel(r.timeframe)}`}
                onClick={() => selectRange(r.label)}
              >
                {r.label}
              </button>
            )}
          </For>
          <Sep />
          <button
            type="button"
            class="ds-btn small"
            aria-label="Go to date"
            title={withKeys("Go to date", "goToDate")}
            onClick={() => setDateDialog(true)}
          >
            <Icon name="cal-search" size={16} />
          </button>
          <span class="ds-spacer" />
          <span class="muted ds-clock">{clock()} (UTC)</span>
          <Sep />
          <button
            type="button"
            class="ds-btn small"
            classList={{ active: priceScale().state().mode === "percent" }}
            aria-pressed={priceScale().state().mode === "percent"}
            disabled={!priceScale().ready()}
            title="Percent scale (Alt+P)"
            onClick={() => priceScale().toggleMode("percent")}
          >
            %
          </button>
          <button
            type="button"
            class="ds-btn small"
            classList={{ active: priceScale().state().mode === "log" }}
            aria-pressed={priceScale().state().mode === "log"}
            disabled={!priceScale().ready()}
            title="Logarithmic scale (Alt+L)"
            onClick={() => priceScale().toggleMode("log")}
          >
            log
          </button>
          <button
            type="button"
            class="ds-btn small"
            classList={{ active: priceScale().state().autoScale }}
            aria-pressed={priceScale().state().autoScale}
            disabled={!priceScale().ready()}
            title="Auto scale: fit the visible bars (double-click the price scale to turn it back on)"
            onClick={() => priceScale().toggleAuto()}
          >
            auto
          </button>
        </div>
      </main>

      <Show when={showsRight("alerts")}>
        <aside class="ds-panel" aria-label="Alerts">
          <AlertsPanel
            highlight={alertHighlight()}
            onOpen={(a) => {
              setSymbol(a.symbol);
              setTimeframe(a.timeframe);
              setAlertHighlight(a.id);
            }}
          />
        </aside>
      </Show>
      <Show when={showsRight("calendar")}>
        <aside class="ds-panel" aria-label="Calendar">
          <Suspense>
            <CalendarPanel onOpen={setSymbol} />
          </Suspense>
        </aside>
      </Show>
      <Show when={showsRight("notifications")}>
        <aside class="ds-panel" aria-label="Notifications">
          <div class="ds-panel-head">
            <span>Notifications</span>
          </div>
          <NotificationsPanel />
        </aside>
      </Show>
      <Show when={showsRight("help")}>
        <aside class="ds-panel" aria-label="Help">
          <div class="ds-panel-head">
            <span>Help</span>
          </div>
          <div class="ds-panel-body">
            <HelpPanel />
          </div>
        </aside>
      </Show>
      <Show when={showsRight("objects")}>
        <aside class="ds-panel" aria-label="Objects on the chart">
          <div class="ds-panel-head">
            <span>Objects on the chart</span>
          </div>
          <div class="ds-panel-body">
            <ObjectList
              onSettings={setSettingsFor}
              onCompare={() => setCompareDialog(true)}
            />
          </div>
        </aside>
      </Show>
      <Show
        when={showsRight("order")}
        fallback={
          <Show when={showsRight("watchlist")}>
            <aside class="ds-panel" aria-label="Watchlist">
              <div class="ds-panel-head">
                <span>Watchlist</span>
                <span class="ds-spacer" />
                <ToolButton
                  icon="plus"
                  label="Add symbol"
                  onClick={() => setSearch({ query: "", add: true })}
                />
              </div>
              <LogoArea>
                <div class="ds-panel-body">
                  <WatchlistTable onTrade={openTicket} />
                </div>
                <LogoCredit />
                <Details />
              </LogoArea>
            </aside>
          </Show>
        }
      >
        <aside class="ds-panel" aria-label="Order ticket">
          <div class="ds-panel-head">
            <span>{ticker()}</span>
            <span class="muted ds-panel-sub">Paper order</span>
            <span class="ds-spacer" />
            <ToolButton
              icon="close"
              label="Close the order ticket"
              onClick={() => {
                setRightOpen(false);
                ticketButton.focus();
              }}
            />
          </div>
          <div class="ds-panel-body">
            <OrderTicket
              symbol={symbol()}
              side={ticketSide()?.side}
              sideRequest={ticketSide()}
              onNoAccount={() => {
                setBottomTab("Paper Trading");
                setBottomOpen(true);
              }}
            />
          </div>
        </aside>
      </Show>

      <Show when={rightOpen()}>
        <div
          class="ds-resize-right"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize right panel"
          onPointerDown={startRightResize}
        />
      </Show>
      <nav class="ds-rail" aria-label="Right panel" ref={rail}>
        <RailButton
          icon="list"
          label="Watchlist"
          active={showsRight("watchlist")}
          onClick={() => toggleRight("watchlist")}
        />
        <RailButton
          ref={ticketButton}
          icon="ticket"
          label={withKeys("Order ticket", "buy", "sell")}
          active={showsRight("order")}
          onClick={() => (showsRight("order") ? setRightOpen(false) : openTicket("buy"))}
        />
        <RailButton
          icon="bell"
          label="Alerts"
          active={showsRight("alerts")}
          onClick={() => toggleRight("alerts")}
        />
        <RailButton
          icon="layers"
          label="Objects on the chart"
          active={showsRight("objects")}
          onClick={() => toggleRight("objects")}
        />
        <RailButton
          icon="book"
          label="Journal"
          active={bottomOpen() && bottomTab() === "Journal"}
          onClick={() => {
            if (bottomOpen() && bottomTab() === "Journal") setBottomOpen(false);
            else {
              setBottomTab("Journal");
              setBottomOpen(true);
            }
          }}
        />
        <RailButton
          icon="cal"
          label="Calendar"
          active={showsRight("calendar")}
          onClick={() => toggleRight("calendar")}
        />
        <span class="ds-spacer" />
        <RailButton
          icon="inbox"
          label={unread() ? `Notifications (${unread()} new)` : "Notifications"}
          dot={unread() > 0}
          active={showsRight("notifications")}
          onClick={() => toggleRight("notifications")}
        />
        <RailButton
          icon="help"
          label="Help"
          active={showsRight("help")}
          onClick={() => toggleRight("help")}
        />
      </nav>

      <section class="ds-bottom" aria-label="Bottom panel">
        <div
          class="ds-resize"
          classList={{ off: !bottomOpen() }}
          role="separator"
          aria-orientation="horizontal"
          aria-label="Resize bottom panel"
          onPointerDown={startResize}
        />
        <div class="ds-tabs" role="tablist">
          <For each={BOTTOM_TABS}>
            {(t) => (
              <button
                type="button"
                role="tab"
                class="ds-btn ds-tab"
                classList={{ current: bottomOpen() && bottomTab() === t }}
                aria-selected={bottomTab() === t}
                onClick={() => {
                  if (bottomOpen() && bottomTab() === t) setBottomOpen(false);
                  else {
                    setBottomTab(t);
                    setBottomOpen(true);
                  }
                }}
              >
                {t}
              </button>
            )}
          </For>
          <span class="ds-spacer" />
          <VersionLabel />
          <button
            type="button"
            class="ds-btn"
            aria-label={bottomOpen() ? "Collapse panel" : "Expand panel"}
            title={bottomOpen() ? "Collapse panel" : "Expand panel"}
            onClick={() => setBottomOpen(!bottomOpen())}
          >
            <Icon name="chev" class={bottomOpen() ? "" : "flip"} />
          </button>
        </div>
        <Show when={editorShown()}>
          <div
            class="ds-bottom-body flush"
            role="tabpanel"
            aria-label="Pine Editor"
            hidden={!bottomOpen() || bottomTab() !== "Pine Editor"}
          >
            <Suspense fallback={<p class="muted pad">Loading the editor…</p>}>
              <PineEditor />
            </Suspense>
          </div>
        </Show>
        <Show when={bottomOpen() && bottomTab() === "Strategy Tester"}>
          <div class="ds-bottom-body flush" role="tabpanel" aria-label="Strategy Tester">
            <Suspense fallback={<p class="muted pad">Loading…</p>}>
              <StrategyTester
                onSettings={setSettingsFor}
                onAddStrategy={() => setIndicators(STRATEGIES)}
              />
            </Suspense>
          </div>
        </Show>
        <Show when={bottomOpen() && bottomTab() === "Paper Trading"}>
          <div class="ds-bottom-body flush" role="tabpanel" aria-label="Paper Trading">
            <Suspense fallback={<p class="muted pad">Loading…</p>}>
              <TradingPanel onTicket={openTicket} onSymbol={setSymbol} />
            </Suspense>
          </div>
        </Show>
        <Show when={bottomOpen() && bottomTab() === "Journal"}>
          <div class="ds-bottom-body flush" role="tabpanel" aria-label="Journal">
            <Suspense fallback={<p class="muted pad">Loading…</p>}>
              <JournalView />
            </Suspense>
          </div>
        </Show>
        <Show when={bottomOpen() && BOTTOM_EMPTY[bottomTab()]}>
          <div class="ds-bottom-body" role="tabpanel">
            <p class="muted">{BOTTOM_EMPTY[bottomTab()]}</p>
          </div>
        </Show>
      </section>

      <Show when={indicators()}>
        <IndicatorsDialog
          category={
            typeof indicators() === "string" ? (indicators() as string) : undefined
          }
          onClose={() => setIndicators(false)}
          onNewScript={() => {
            setIndicators(false);
            openInEditor({ kind: "new" });
          }}
        />
      </Show>
      <Show when={templates()}>
        <TemplatesDialog onClose={() => setTemplates(false)} />
      </Show>
      <Show when={compareDialog()}>
        <CompareDialog onClose={() => setCompareDialog(false)} />
      </Show>
      <Show when={dateDialog()}>
        <GoToDate onClose={() => setDateDialog(false)} />
      </Show>
      <Show when={typeMenu()} keyed>
        {(button) => (
          <ChartTypeMenu
            anchor={button}
            onClose={() => setTypeMenu(undefined)}
            onSettings={() => setChartSettings(true)}
          />
        )}
      </Show>
      <Show when={layoutMenu()} keyed>
        {(button) => (
          <LayoutMenu anchor={button} onClose={() => setLayoutMenu(undefined)} />
        )}
      </Show>
      <Show when={shotMenu()} keyed>
        {(button) => (
          <ScreenshotMenu anchor={button} onClose={() => setShotMenu(undefined)} />
        )}
      </Show>
      <Show when={chartSettings()}>
        <ChartSettings onClose={() => setChartSettings(false)} />
      </Show>
      <Show when={indicatorMenu()}>
        {(m) => (
          <IndicatorMenu
            uid={m().uid}
            x={m().x}
            y={m().y}
            onClose={() => setIndicatorMenu(undefined)}
            onSettings={setSettingsFor}
            onEditor={showEditor}
            onAlert={(uid) => openCreateAlert({ indicatorUid: uid })}
          />
        )}
      </Show>
      <Show when={settingsFor()}>
        {(uid) => (
          <IndicatorSettings uid={uid()} onClose={() => setSettingsFor(undefined)} />
        )}
      </Show>

      <Show when={chartTarget()} keyed>
        {(t) =>
          t.on === "pane" || t.on === "drawing" ? (
            <ChartContextMenu
              target={t}
              onTrade={openTicket}
              onGoToDate={() => setDateDialog(true)}
              onIndicators={() => setIndicators(true)}
              onObjects={() => openRight("objects")}
              onRemoveIndicators={() => setConfirmIndicators(true)}
              onClose={() => setChartTarget(undefined)}
            />
          ) : t.on === "compare" ? (
            <ContextMenu
              x={t.x}
              y={t.y}
              label="Compared symbol"
              title={splitSymbol(t.symbol).ticker}
              entries={compareMenu(
                compared().find((i) => i.symbol === t.symbol)?.visible ?? true,
                {
                  show: (visible) => patchCompared(t.symbol, { visible }),
                  settings: () => setCompareDialog(true),
                  openChart: () => setSymbol(t.symbol),
                  remove: () => removeCompared(t.symbol),
                },
              )}
              onClose={() => setChartTarget(undefined)}
            />
          ) : (
            <PriceScaleMenu x={t.x} y={t.y} onClose={() => setChartTarget(undefined)} />
          )
        }
      </Show>
      <Show when={confirmIndicators()}>
        <Confirm
          title="Remove indicators"
          message={<p>Remove all indicators, volume included, from the chart?</p>}
          confirm="Remove"
          danger
          onConfirm={() => {
            removeAllIndicators();
            setConfirmIndicators(false);
          }}
          onClose={() => setConfirmIndicators(false)}
        />
      </Show>
      <Show when={textEditId()}>{(id) => <TextEditor id={id()} />}</Show>
      <Show when={journalEdit()} keyed>
        {(req) => (
          <Suspense>
            <JournalEditor request={req} />
          </Suspense>
        )}
      </Show>

      <Show when={search()}>
        {(s) => (
          <SymbolSearch
            initialQuery={s().query}
            onPick={onPick}
            onClose={() => setSearch(null)}
          />
        )}
      </Show>
    </div>
  );
}

/** Selected symbol under the watchlist: price, change, day range, volume. */
function Details(): JSX.Element {
  const q = () => visibleQuote(symbol());
  // "NASDAQ · stock · Yahoo": exchange, kind, then the provider of provider symbols.
  const subtitle = () => {
    const [exchange, source] = symbolVenue(symbol(), q()?.exchange);
    return [exchange, q()?.kind, source].filter(Boolean).join(" · ");
  };
  const ch = () => change(q());
  const tone = () => (ch() ? (ch()!.abs >= 0 ? "up" : "down") : "");
  const rangePos = () => {
    const x = q();
    if (!x || x.last === undefined || x.dayLow === undefined || x.dayHigh === undefined)
      return undefined;
    const span = x.dayHigh - x.dayLow;
    return span > 0 ? ((x.last - x.dayLow) / span) * 100 : 50;
  };
  return (
    <div class="ds-details">
      <div class="ds-details-title">
        <SymbolLogo symbol={symbol()} class="wl-badge" />
        <b>{splitSymbol(symbol()).ticker}</b>
        <span class="muted">{subtitle()}</span>
      </div>
      <Show when={q()?.name}>
        <div class="muted">{q()?.name}</div>
      </Show>
      <div class="ds-details-price">
        <span>
          {q()?.last !== undefined ? formatPrice(q()!.last!, q()!.decimals) : "—"}
        </span>
        <span class="muted">{q()?.currency}</span>
      </div>
      <div class={tone()}>
        {ch()
          ? `${formatChange(ch()!.abs, q()!.decimals)}  ${formatPercent(ch()!.pct)}`
          : ""}
      </div>
      <div class="muted small">
        {hiddenByReplay(symbol())
          ? "Live price hidden during bar replay"
          : q()?.delayedMinutes
            ? `Delayed ${q()!.delayedMinutes} min · ${q()?.source}`
            : q()?.source
              ? `Real-time · ${q()?.source}`
              : ""}
      </div>
      <Show when={q()?.error}>
        <div class="down small">{q()?.error}</div>
      </Show>
      <dl class="ds-kv">
        <dt>Volume</dt>
        <dd>{q()?.dayVolume !== undefined ? formatVolume(q()!.dayVolume!) : "—"}</dd>
        <dt>Day's range</dt>
        <dd>
          {q()?.dayLow !== undefined
            ? `${formatPrice(q()!.dayLow!, q()!.decimals)} — ${formatPrice(q()!.dayHigh!, q()!.decimals)}`
            : "—"}
        </dd>
      </dl>
      <Show when={rangePos() !== undefined}>
        <div class="ds-range-bar">
          <i style={{ left: `${rangePos()}%` }} />
        </div>
      </Show>
    </div>
  );
}
