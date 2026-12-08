import { For, Show, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { auth } from "../api";
import { currentUser } from "../auth/session";
import { canInstall, promptInstall } from "../pwa";
import ChartView from "../chart/ChartView";
import {
  TIMEFRAMES,
  formatChange,
  formatPercent,
  formatPrice,
  formatVolume,
  parseTimeframe,
  splitSymbol,
  timeframeLabel,
} from "../market/format";
import { change, quotes } from "../market/quotes";
import {
  addToWatchlist,
  setSymbol,
  setThemePref,
  setTimeframe,
  symbol,
  theme,
  timeframe,
} from "../state/workspace";
import Icon, { type IconName } from "../ui/Icon";
import SymbolSearch from "../ui/SymbolSearch";
import { useClock } from "../ui/useClock";
import { WatchlistTable } from "./Watchlist";
import "./DesktopShell.css";

const SOON = "Not available yet";

function ToolButton(props: {
  icon: IconName;
  label: string;
  text?: string;
  active?: boolean;
  disabled?: boolean;
  onClick?: () => void;
}) {
  return (
    <button
      type="button"
      class="ds-btn"
      classList={{ active: props.active }}
      disabled={props.disabled}
      aria-label={props.label}
      title={props.disabled ? `${props.label} (${SOON.toLowerCase()})` : props.label}
      onClick={() => props.onClick?.()}
    >
      <Icon name={props.icon} />
      <Show when={props.text}>
        <span>{props.text}</span>
      </Show>
    </button>
  );
}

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
  "Pine Editor": "The Pine editor arrives with the Pine runtime in the browser.",
  "Strategy Tester": "The strategy tester needs Pine strategy support (M2).",
  "Paper Trading": "Paper trading arrives with the server's paper API (M2).",
  Journal: "The trading journal arrives with the paper API (M2).",
};

/** Desktop layout from docs/design.md: toolbars, chart, right panel with rail, bottom panel. */
export default function DesktopShell() {
  let center!: HTMLElement;
  const [search, setSearch] = createSignal<SearchMode>(null);
  const [intervalInput, setIntervalInput] = createSignal<string | null>(null);
  const [bottomTab, setBottomTab] = createSignal<BottomTab>("Paper Trading");
  const [bottomOpen, setBottomOpen] = createSignal(true);
  const [userMenu, setUserMenu] = createSignal(false);
  const clock = useClock();

  const ticker = () => splitSymbol(symbol()).ticker;

  // Typing on the chart: letters open symbol search, digits the interval box.
  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if (search() || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)))
        return;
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
      if (/^[0-9]$/.test(e.key)) {
        e.preventDefault();
        setIntervalInput(e.key);
      } else if (/^[a-zA-Z]$/.test(e.key) && !(e.shiftKey && e.key === "F")) {
        e.preventDefault();
        setSearch({ query: e.key.toUpperCase(), add: false });
      } else if (e.shiftKey && e.key === "F") {
        e.preventDefault();
        toggleFullscreen();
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
    if (search()?.add) addToWatchlist(sym);
    setSymbol(sym);
    setSearch(null);
  };

  return (
    <div class="ds" classList={{ "bottom-closed": !bottomOpen() }}>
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
              <Show when={canInstall()}>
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
              <button type="button" role="menuitem" onClick={() => void auth.logout()}>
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
          <span>{ticker()}</span>
        </button>
        <ToolButton icon="plus-circle" label="Compare or add symbol" disabled />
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
        <ToolButton icon="candles" label="Chart type" disabled />
        <Sep />
        <ToolButton icon="fx" label="Indicators" text="Indicators" disabled />
        <ToolButton icon="grid" label="Indicator templates" disabled />
        <Sep />
        <ToolButton icon="bell" label="Create alert" text="Alert" disabled />
        <ToolButton icon="replay" label="Bar replay" text="Replay" disabled />
        <Sep />
        <ToolButton icon="undo" label="Undo" disabled />
        <ToolButton icon="redo" label="Redo" disabled />
        <span class="ds-spacer" />
        <ToolButton
          icon={theme() === "dark" ? "sun" : "moon"}
          label={theme() === "dark" ? "Light theme" : "Dark theme"}
          onClick={() => setThemePref(theme() === "dark" ? "light" : "dark")}
        />
        <ToolButton icon="gear" label="Chart settings" disabled />
        <ToolButton icon="full" label="Fullscreen (Shift+F)" onClick={toggleFullscreen} />
        <ToolButton icon="camera" label="Screenshot" disabled />
      </header>

      <nav class="ds-left" aria-label="Drawing tools">
        <ToolButton icon="cross" label="Cross" active />
        <ToolButton icon="trend" label="Trend line" disabled />
        <ToolButton icon="fib" label="Fib retracement" disabled />
        <ToolButton icon="pattern" label="Patterns" disabled />
        <ToolButton icon="rect" label="Shapes" disabled />
        <ToolButton icon="text" label="Text" disabled />
        <ToolButton icon="position" label="Long / short position" disabled />
        <ToolButton icon="ruler" label="Measure" disabled />
        <ToolButton icon="zoom" label="Zoom in" disabled />
        <span class="ds-hsep" />
        <ToolButton icon="magnet" label="Magnet" disabled />
        <ToolButton icon="lock" label="Lock drawings" disabled />
        <ToolButton icon="eye" label="Hide drawings" disabled />
        <span class="ds-hsep" />
        <ToolButton icon="trash" label="Remove drawings" disabled />
      </nav>

      <main class="ds-center" ref={center} aria-label="Chart">
        <div class="ds-chart">
          <ChartView />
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
        </div>
        <div class="ds-range">
          <For each={["1D", "5D", "1M", "3M", "6M", "YTD", "1Y", "5Y", "All"]}>
            {(r) => (
              <button type="button" class="ds-btn small" disabled title={SOON}>
                {r}
              </button>
            )}
          </For>
          <span class="ds-spacer" />
          <span class="muted ds-clock">{clock()} (UTC)</span>
          <Sep />
          <button type="button" class="ds-btn small" disabled title={SOON}>
            %
          </button>
          <button type="button" class="ds-btn small" disabled title={SOON}>
            log
          </button>
          <button type="button" class="ds-btn small active" disabled title="Auto scale">
            auto
          </button>
        </div>
      </main>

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
        <div class="ds-panel-body">
          <WatchlistTable />
        </div>
        <Details />
      </aside>

      <nav class="ds-rail" aria-label="Right panel">
        <ToolButton icon="list" label="Watchlist" active />
        <ToolButton icon="bell" label="Alerts" disabled />
        <ToolButton icon="layers" label="Object tree" disabled />
        <ToolButton icon="book" label="Journal" disabled />
        <ToolButton icon="cal" label="Calendar" disabled />
        <span class="ds-spacer" />
        <ToolButton icon="inbox" label="Notifications" disabled />
        <ToolButton icon="help" label="Help" disabled />
      </nav>

      <section class="ds-bottom" aria-label="Bottom panel">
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
        <Show when={bottomOpen()}>
          <div class="ds-bottom-body" role="tabpanel">
            <p class="muted">{BOTTOM_EMPTY[bottomTab()]}</p>
          </div>
        </Show>
      </section>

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
  const q = () => quotes[symbol()];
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
        <span class="wl-badge">{splitSymbol(symbol()).ticker.slice(0, 1)}</span>
        <b>{splitSymbol(symbol()).ticker}</b>
        <span class="muted">
          {[q()?.exchange, q()?.kind].filter(Boolean).join(" · ")}
        </span>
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
        {q()?.delayedMinutes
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
