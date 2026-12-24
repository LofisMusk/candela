import {
  For,
  Match,
  Show,
  Suspense,
  Switch,
  createEffect,
  createSignal,
  lazy,
  onCleanup,
  untrack,
} from "solid-js";
import { A } from "@solidjs/router";
import { currentUser } from "../auth/session";
import { signOut } from "../auth/signOut";
import { canInstall, iosCanAddToHomeScreen, promptInstall } from "../pwa";
import ChartView from "../chart/ChartView";
import ChartSettings from "../chart/ChartSettings";
import { ChartTypeSheet } from "../chart/ChartTypeMenu";
import CompareDialog from "../chart/CompareDialog";
import { compared } from "../chart/compareStore";
import ReplayBar from "../chart/ReplayBar";
import { replay, replayChart, toggleReplay } from "../chart/replay";
import ChartToolsSheet from "../chart/ChartToolsSheet";
import GoToDate from "../chart/GoToDate";
import DrawingSheet from "../drawings/DrawingSheet";
import { PriceScaleSheet } from "../chart/PriceScaleMenu";
import { chartTypeInfo } from "../chart/look";
import StyleBar from "../drawings/StyleBar";
import TextEditor from "../drawings/TextEditor";
import { activeTool, pickTool, textEditId } from "../drawings/store";
import { toolInfo } from "../drawings/tools";
import HelpPanel from "../help/HelpPanel";
import HistoryButtons from "../history/HistoryButtons";
import { useHistoryKeys } from "../history/keys";
import NotificationsPanel from "../notifications/NotificationsPanel";
import { unread } from "../notifications/inboxStore";
import IndicatorMenu from "../pine/IndicatorMenu";
import IndicatorSettings from "../pine/IndicatorSettings";
import { chartStrategies } from "../strategy/store";
import IndicatorsDialog from "../pine/IndicatorsDialog";
import TemplatesDialog from "../pine/TemplatesDialog";
import ScriptsScreen from "../pine/ScriptsScreen";
import TradeScreen from "../paper/TradeScreen";
import { journalEdit } from "../journal/actions";
import { userScripts } from "../pine/store";
import { TIMEFRAMES, splitSymbol, timeframeLabel } from "../market/format";
import {
  activeChart,
  addToWatchlist,
  chartBackgroundVar,
  chartList,
  chartLook,
  priceScale,
  setSymbol,
  setThemePref,
  setTimeframe,
  symbol,
  themePref,
  timeframe,
  type ThemePref,
} from "../state/workspace";
import { LogoArea, LogoCredit } from "../ui/LogoArea";
import Icon, { type IconName } from "../ui/Icon";
import Screen from "../ui/Screen";
import SymbolSearch from "../ui/SymbolSearch";
import { Portal } from "solid-js/web";
import AlertsPanel from "../alerts/AlertsPanel";
import { claimAlertsPanelRequest, openCreateAlert } from "../alerts/store";
import { WatchlistList } from "./Watchlist";
import "./MobileShell.css";

const JournalScreen = lazy(() => import("../journal/JournalScreen"));
const CalendarScreen = lazy(() => import("../calendar/CalendarScreen"));
const JournalEditor = lazy(() => import("../journal/JournalEditor"));
const StrategyTester = lazy(() => import("../strategy/StrategyTester"));

const TABS: { id: Tab; label: string; icon: IconName }[] = [
  { id: "watchlist", label: "Watchlist", icon: "list" },
  { id: "chart", label: "Chart", icon: "chart" },
  { id: "trade", label: "Trade", icon: "wallet" },
  { id: "alerts", label: "Alerts", icon: "bell" },
  { id: "more", label: "More", icon: "more" },
];
type Tab = "watchlist" | "chart" | "trade" | "alerts" | "more";

/** Phone landscape: the chart takes the whole screen. */
function useLandscape() {
  const mql = window.matchMedia("(orientation: landscape) and (max-height: 500px)");
  const [landscape, setLandscape] = createSignal(mql.matches);
  const on = (e: MediaQueryListEvent) => setLandscape(e.matches);
  mql.addEventListener("change", on);
  onCleanup(() => mql.removeEventListener("change", on));
  return landscape;
}

/** Mobile layout from docs/design.md: bottom tabs, full-bleed chart, sheets. */
export default function MobileShell() {
  // A narrowed desktop window: the replay goes on only with the chart that leads it.
  untrack(() => replay.leader() !== undefined && chartList.activate(replayChart()));
  const [tab, setTab] = createSignal<Tab>("chart");
  const [search, setSearch] = createSignal<{ add: boolean } | null>(null);
  const [tfSheet, setTfSheet] = createSignal(false);
  const [editing, setEditing] = createSignal(false);
  const [indicators, setIndicators] = createSignal(false);
  const [indicatorMenu, setIndicatorMenu] = createSignal<string>();
  const [settingsFor, setSettingsFor] = createSignal<string>();
  const [scripts, setScripts] = createSignal(false);
  const [journal, setJournal] = createSignal(false);
  const [calendar, setCalendar] = createSignal(false);
  const [tester, setTester] = createSignal(false);
  const [notifications, setNotifications] = createSignal(false);
  const [help, setHelp] = createSignal(false);
  const [drawSheet, setDrawSheet] = createSignal(false);
  const [templates, setTemplates] = createSignal(false);
  const [compareSheet, setCompareSheet] = createSignal(false);
  const [toolSheet, setToolSheet] = createSignal(false);
  const [dateSheet, setDateSheet] = createSignal(false);
  const [scaleSheet, setScaleSheet] = createSignal(false);
  const [typeSheet, setTypeSheet] = createSignal(false);
  const [chartSettings, setChartSettings] = createSignal(false);
  const landscape = useLandscape();
  useHistoryKeys();
  const fullChart = () => landscape() && tab() === "chart";

  const openChart = (sym: string) => {
    setSymbol(sym);
    setTab("chart");
  };
  const [alertHighlight, setAlertHighlight] = createSignal<string>();
  createEffect(() => {
    const req = claimAlertsPanelRequest();
    if (!req) return;
    untrack(() => {
      setTab("alerts");
      setAlertHighlight(req.alertId);
    });
  });

  return (
    <div
      class="ms"
      classList={{ "full-chart": fullChart() }}
      style={fullChart() ? chartBackgroundVar() : undefined}
    >
      <Switch>
        <Match when={tab() === "chart"}>
          <Show when={!fullChart()}>
            <header class="ms-top">
              <button
                type="button"
                class="ms-btn ms-symbol"
                onClick={() => setSearch({ add: false })}
              >
                <span>{splitSymbol(symbol()).ticker}</span>
                <Icon name="chev" size={14} />
              </button>
              <button type="button" class="ms-btn ms-tf" onClick={() => setTfSheet(true)}>
                {timeframeLabel(timeframe())}
              </button>
              <span class="ms-spacer" />
              <button
                type="button"
                class="ms-btn"
                aria-label={`Chart type: ${chartTypeInfo(chartLook().type).label}`}
                onClick={() => setTypeSheet(true)}
              >
                <Icon name={chartTypeInfo(chartLook().type).icon} />
              </button>
              <button
                type="button"
                class="ms-btn"
                classList={{ "ms-on": activeTool() !== null }}
                aria-label="Drawing tools"
                onClick={() => setDrawSheet(true)}
              >
                <Icon name="draw" />
              </button>
              <button
                type="button"
                class="ms-btn"
                aria-label="Indicators"
                onClick={() => setIndicators(true)}
              >
                <Icon name="fx" />
              </button>
              <button
                type="button"
                class="ms-btn"
                aria-label="Chart tools"
                onClick={() => setToolSheet(true)}
              >
                <Icon name="dots" />
              </button>
            </header>
          </Show>
          <main class="ms-chart" style={chartBackgroundVar()}>
            {/* One chart, also when a layout with several was saved on a desktop. */}
            <Show when={activeChart()} keyed>
              {(chart) => (
                <ChartView
                  chart={chart}
                  onTitle={() => setSearch({ add: false })}
                  onIndicatorTap={(uid) => setIndicatorMenu(uid)}
                  onCompare={() => setCompareSheet(true)}
                />
              )}
            </Show>
            <Show when={priceScale().ready()}>
              <button
                type="button"
                class="ps-corner"
                aria-label="Price scale settings"
                onClick={() => setScaleSheet(true)}
              >
                <Show when={priceScale().state().mode !== "normal"}>
                  <span class="on">
                    {priceScale().state().mode === "log" ? "log" : "%"}
                  </span>
                </Show>
                <span classList={{ on: priceScale().state().autoScale }}>auto</span>
              </button>
            </Show>
            <Show when={activeTool()}>
              {(t) => (
                <div class="ms-tool-chip" role="status">
                  <Icon name={toolInfo(t())?.icon ?? "draw"} size={16} />
                  <span>{toolInfo(t())?.label}</span>
                  <button
                    type="button"
                    aria-label="Stop drawing"
                    onClick={() => pickTool(null)}
                  >
                    <Icon name="close" size={16} />
                  </button>
                </div>
              )}
            </Show>
            <StyleBar touch />
          </main>
          <ReplayBar touch />
        </Match>

        <Match when={tab() === "watchlist"}>
          <header class="ms-top">
            <h1>Watchlist</h1>
            <span class="ms-spacer" />
            <button
              type="button"
              class="ms-btn"
              aria-label="Add symbol"
              onClick={() => setSearch({ add: true })}
            >
              <Icon name="plus" />
            </button>
            <button
              type="button"
              class="ms-btn ms-text-btn"
              aria-pressed={editing()}
              onClick={() => {
                // Saves a section name being typed; Safari keeps the focus on a tap.
                (document.activeElement as HTMLElement | null)?.blur();
                setEditing(!editing());
              }}
            >
              {editing() ? "Done" : "Edit"}
            </button>
          </header>
          <LogoArea>
            <main class="ms-scroll">
              <WatchlistList editing={editing()} onOpen={openChart} />
            </main>
            <LogoCredit />
          </LogoArea>
        </Match>

        <Match when={tab() === "trade"}>
          <TradeScreen onChart={openChart} />
        </Match>

        <Match when={tab() === "alerts"}>
          <main class="ms-alerts">
            <AlertsPanel
              touch
              highlight={alertHighlight()}
              headerExtra={
                <button
                  type="button"
                  class="al-icon"
                  aria-label={
                    unread() ? `Notifications (${unread()} new)` : "Notifications"
                  }
                  onClick={() => setNotifications(true)}
                >
                  <span class="nt-badge">
                    <Icon name="inbox" />
                    <Show when={unread()}>
                      <i class="nt-dot" />
                    </Show>
                  </span>
                </button>
              }
              onOpen={(a) => {
                setTimeframe(a.timeframe);
                openChart(a.symbol);
              }}
            />
          </main>
        </Match>

        <Match when={tab() === "more"}>
          <header class="ms-top">
            <h1>More</h1>
          </header>
          <main class="ms-scroll">
            <More
              onScripts={() => setScripts(true)}
              onJournal={() => setJournal(true)}
              onCalendar={() => setCalendar(true)}
              onTester={() => setTester(true)}
              onHelp={() => setHelp(true)}
              onChartSettings={() => {
                // The changes show on the chart.
                setTab("chart");
                setChartSettings(true);
              }}
            />
          </main>
        </Match>
      </Switch>

      <Show when={!fullChart()}>
        <nav class="ms-tabs" aria-label="Main">
          <For each={TABS}>
            {(t) => (
              <button
                type="button"
                classList={{ active: tab() === t.id }}
                aria-current={tab() === t.id ? "page" : undefined}
                onClick={() => setTab(t.id)}
              >
                <span class="nt-badge">
                  <Icon name={t.icon} size={24} />
                  <Show when={t.id === "alerts" && unread()}>
                    <i class="nt-dot" role="img" aria-label={`${unread()} new`} />
                  </Show>
                </span>
                <span>{t.label}</span>
              </button>
            )}
          </For>
        </nav>
      </Show>

      <Show when={tfSheet()}>
        <div class="ms-scrim" onClick={() => setTfSheet(false)}>
          <div
            class="ms-sheet"
            role="dialog"
            aria-label="Interval"
            onClick={(e) => e.stopPropagation()}
          >
            <span class="ms-grab" />
            <h2>Interval</h2>
            <div class="ms-tf-grid">
              <For each={TIMEFRAMES}>
                {(tf) => (
                  <button
                    type="button"
                    classList={{ active: timeframe() === tf }}
                    onClick={() => {
                      setTimeframe(tf);
                      setTfSheet(false);
                    }}
                  >
                    {timeframeLabel(tf)}
                  </button>
                )}
              </For>
            </div>
            <button
              type="button"
              class="ps-row"
              onClick={() => {
                setTfSheet(false);
                setDateSheet(true);
              }}
            >
              Go to date…
              <Icon name="cal-search" />
            </button>
          </div>
        </div>
      </Show>

      <Show when={indicators()}>
        <IndicatorsDialog
          sheet
          onClose={() => setIndicators(false)}
          onChartItem={(uid) => {
            setIndicators(false);
            setIndicatorMenu(uid);
          }}
        />
      </Show>
      <Show when={indicatorMenu()}>
        {(uid) => (
          <IndicatorMenu
            sheet
            uid={uid()}
            x={0}
            y={0}
            onClose={() => setIndicatorMenu(undefined)}
            onSettings={setSettingsFor}
            onAlert={(uid) => openCreateAlert({ indicatorUid: uid })}
          />
        )}
      </Show>
      <Show when={settingsFor()}>
        {(uid) => (
          <IndicatorSettings
            sheet
            uid={uid()}
            onClose={() => setSettingsFor(undefined)}
          />
        )}
      </Show>
      <Show when={dateSheet()}>
        <GoToDate sheet onClose={() => setDateSheet(false)} />
      </Show>
      <Show when={compareSheet()}>
        <CompareDialog sheet onClose={() => setCompareSheet(false)} />
      </Show>
      <Show when={templates()}>
        <TemplatesDialog sheet onClose={() => setTemplates(false)} />
      </Show>
      <Show when={toolSheet()}>
        <ChartToolsSheet
          head={<HistoryButtons />}
          tools={[
            { label: "Create alert…", icon: "bell-plus", run: () => openCreateAlert() },
            { label: "Go to date…", icon: "cal-search", run: () => setDateSheet(true) },
            {
              label: "Compare symbols…",
              icon: "plus-circle",
              note: compared().length || undefined,
              run: () => setCompareSheet(true),
            },
            {
              label: replay.active() ? "Exit bar replay" : "Bar replay…",
              icon: "replay",
              run: toggleReplay,
            },
            {
              label: "Indicator templates…",
              icon: "templates",
              run: () => setTemplates(true),
            },
          ]}
          onClose={() => setToolSheet(false)}
        />
      </Show>
      <Show when={scaleSheet()}>
        <PriceScaleSheet onClose={() => setScaleSheet(false)} />
      </Show>
      <Show when={typeSheet()}>
        <ChartTypeSheet
          onClose={() => setTypeSheet(false)}
          onSettings={() => setChartSettings(true)}
        />
      </Show>
      <Show when={chartSettings()}>
        <ChartSettings sheet onClose={() => setChartSettings(false)} />
      </Show>
      <Show when={drawSheet()}>
        <DrawingSheet onClose={() => setDrawSheet(false)} />
      </Show>
      <Show when={textEditId()}>{(id) => <TextEditor sheet id={id()} />}</Show>
      <Show when={tester()}>
        <Portal>
          <div class="pd-scrim full">
            <div
              class="pd-dialog full st-screen"
              role="dialog"
              aria-modal="true"
              aria-label="Strategy Tester"
            >
              <div class="pd-head">
                <button
                  type="button"
                  class="pd-icon md-back"
                  aria-label="Back"
                  onClick={() => setTester(false)}
                >
                  <Icon name="back" size={22} />
                </button>
                <h2>Strategy Tester</h2>
              </div>
              <Suspense>
                <StrategyTester
                  touch
                  onSettings={setSettingsFor}
                  onAddStrategy={() => {
                    setTester(false);
                    setTab("chart");
                    setIndicators(true);
                  }}
                />
              </Suspense>
            </div>
          </div>
        </Portal>
      </Show>
      <Show when={journal()}>
        <Suspense>
          <JournalScreen onClose={() => setJournal(false)} />
        </Suspense>
      </Show>
      <Show when={calendar()}>
        <Suspense>
          <CalendarScreen
            onClose={() => setCalendar(false)}
            onOpen={(sym) => {
              setCalendar(false);
              openChart(sym);
            }}
          />
        </Suspense>
      </Show>
      <Show when={notifications()}>
        <Screen title="Notifications" onClose={() => setNotifications(false)}>
          <NotificationsPanel
            touch
            onOpen={() => {
              setNotifications(false);
              setTab("chart");
            }}
          />
        </Screen>
      </Show>
      <Show when={help()}>
        <Screen title="Help" onClose={() => setHelp(false)}>
          <HelpPanel touch />
        </Screen>
      </Show>
      <Show when={journalEdit()} keyed>
        {(req) => (
          <Suspense>
            <JournalEditor request={req} sheet />
          </Suspense>
        )}
      </Show>
      <Show when={scripts()}>
        <ScriptsScreen
          onClose={() => setScripts(false)}
          onAdded={() => {
            setScripts(false);
            setTab("chart");
          }}
        />
      </Show>

      <Show when={search()}>
        {(s) => (
          <SymbolSearch
            fullscreen
            onClose={() => setSearch(null)}
            onPick={(sym) => {
              // Read before closing: `s` belongs to the open search.
              const { add } = s();
              setSearch(null);
              if (add) addToWatchlist(sym);
              else openChart(sym);
            }}
          />
        )}
      </Show>
    </div>
  );
}

const THEMES: { id: ThemePref; label: string }[] = [
  { id: "system", label: "System" },
  { id: "dark", label: "Dark" },
  { id: "light", label: "Light" },
];

function More(props: {
  onScripts: () => void;
  onJournal: () => void;
  onCalendar: () => void;
  onTester: () => void;
  onChartSettings: () => void;
  onHelp: () => void;
}) {
  return (
    <div class="ms-more">
      <section>
        <h2>Account</h2>
        <A href="/settings" state={{ inApp: true }} class="ms-row ms-link">
          <span class="ms-account">
            <span>{currentUser()?.username}</span>
            <span class="muted">{currentUser()?.email}</span>
          </span>
          <Icon name="next" />
        </A>
        <A href="/settings/security" state={{ inApp: true }} class="ms-row ms-link">
          <span>Security</span>
          <Icon name="next" />
        </A>
        <A href="/settings/notifications" state={{ inApp: true }} class="ms-row ms-link">
          <span>Notifications</span>
          <Icon name="next" />
        </A>
      </section>
      <section>
        <h2>Pine</h2>
        <button type="button" class="ms-row" onClick={() => props.onScripts()}>
          <span>Pine scripts</span>
          <span class="muted">{userScripts().length || ""}</span>
        </button>
      </section>
      <section>
        <h2>Trading</h2>
        <button type="button" class="ms-row" onClick={() => props.onJournal()}>
          <span>Journal</span>
          <Icon name="next" />
        </button>
        <button type="button" class="ms-row" onClick={() => props.onCalendar()}>
          <span>Calendar</span>
          <Icon name="next" />
        </button>
        <button type="button" class="ms-row" onClick={() => props.onTester()}>
          <span>Strategy Tester</span>
          <span class="muted">{chartStrategies().length || ""}</span>
        </button>
      </section>
      <section>
        <h2>Appearance</h2>
        <div class="ms-seg" role="radiogroup" aria-label="Theme">
          <For each={THEMES}>
            {(t) => (
              <button
                type="button"
                role="radio"
                aria-checked={themePref() === t.id}
                classList={{ active: themePref() === t.id }}
                onClick={() => setThemePref(t.id)}
              >
                {t.label}
              </button>
            )}
          </For>
        </div>
        <button
          type="button"
          class="ms-row ms-after-seg"
          onClick={() => props.onChartSettings()}
        >
          <span>Chart settings</span>
          <Icon name="next" />
        </button>
      </section>
      <section>
        <h2>App</h2>
        <button type="button" class="ms-row" onClick={() => props.onHelp()}>
          <span>Help</span>
          <Icon name="next" />
        </button>
        <Show when={canInstall()}>
          <button
            type="button"
            class="ms-row ms-start"
            onClick={() => void promptInstall()}
          >
            <Icon name="install" />
            Install app
          </button>
        </Show>
        <Show when={!canInstall() && iosCanAddToHomeScreen()}>
          <div class="ms-row ms-note">
            <Icon name="share" />
            <span>
              To install, tap Share in Safari, then <b>Add to Home Screen</b>.
            </span>
          </div>
        </Show>
      </section>
      <section>
        <button type="button" class="ms-row ms-danger" onClick={() => void signOut()}>
          <Icon name="logout" />
          Sign out
        </button>
      </section>
    </div>
  );
}
