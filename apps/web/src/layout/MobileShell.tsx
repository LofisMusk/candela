import { For, Match, Show, Switch, createSignal, onCleanup } from "solid-js";
import { auth } from "../api";
import { currentUser } from "../auth/session";
import { canInstall, iosCanAddToHomeScreen, promptInstall } from "../pwa";
import ChartView from "../chart/ChartView";
import { TIMEFRAMES, splitSymbol, timeframeLabel } from "../market/format";
import {
  addToWatchlist,
  setSymbol,
  setThemePref,
  setTimeframe,
  symbol,
  themePref,
  timeframe,
  type ThemePref,
} from "../state/workspace";
import Icon, { type IconName } from "../ui/Icon";
import SymbolSearch from "../ui/SymbolSearch";
import { WatchlistList } from "./Watchlist";
import "./MobileShell.css";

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
  const [tab, setTab] = createSignal<Tab>("chart");
  const [search, setSearch] = createSignal<{ add: boolean } | null>(null);
  const [tfSheet, setTfSheet] = createSignal(false);
  const [editing, setEditing] = createSignal(false);
  const landscape = useLandscape();
  const fullChart = () => landscape() && tab() === "chart";

  const openChart = (sym: string) => {
    setSymbol(sym);
    setTab("chart");
  };

  return (
    <div class="ms" classList={{ "full-chart": fullChart() }}>
      <Switch>
        <Match when={tab() === "chart"}>
          <Show when={!fullChart()}>
            <header class="ms-top">
              <button
                type="button"
                class="ms-btn ms-symbol"
                onClick={() => setSearch({ add: false })}
              >
                {splitSymbol(symbol()).ticker}
                <Icon name="chev" size={14} />
              </button>
              <button type="button" class="ms-btn ms-tf" onClick={() => setTfSheet(true)}>
                {timeframeLabel(timeframe())}
              </button>
              <span class="ms-spacer" />
              <button type="button" class="ms-btn" aria-label="Chart type" disabled>
                <Icon name="candles" />
              </button>
              <button type="button" class="ms-btn" aria-label="Indicators" disabled>
                <Icon name="fx" />
              </button>
              <button type="button" class="ms-btn" aria-label="Create alert" disabled>
                <Icon name="bell" />
              </button>
            </header>
          </Show>
          <main class="ms-chart">
            <ChartView />
          </main>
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
              onClick={() => setEditing(!editing())}
            >
              {editing() ? "Done" : "Edit"}
            </button>
          </header>
          <main class="ms-scroll">
            <WatchlistList editing={editing()} onOpen={openChart} />
          </main>
        </Match>

        <Match when={tab() === "trade"}>
          <header class="ms-top">
            <h1>Trade</h1>
          </header>
          <main class="ms-scroll ms-empty">
            <p>Paper trading arrives with the server's paper API (M2).</p>
          </main>
        </Match>

        <Match when={tab() === "alerts"}>
          <header class="ms-top">
            <h1>Alerts</h1>
          </header>
          <main class="ms-scroll ms-empty">
            <p>Price and Pine alerts arrive with M3.</p>
          </main>
        </Match>

        <Match when={tab() === "more"}>
          <header class="ms-top">
            <h1>More</h1>
          </header>
          <main class="ms-scroll">
            <More />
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
                <Icon name={t.icon} size={24} />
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
          </div>
        </div>
      </Show>

      <Show when={search()}>
        {(s) => (
          <SymbolSearch
            fullscreen
            onClose={() => setSearch(null)}
            onPick={(sym) => {
              if (s().add) addToWatchlist(sym);
              setSearch(null);
              if (!s().add) openChart(sym);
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

function More() {
  return (
    <div class="ms-more">
      <section>
        <h2>Account</h2>
        <div class="ms-row">
          <span>{currentUser()?.username}</span>
          <span class="muted">{currentUser()?.email}</span>
        </div>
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
      </section>
      <Show when={canInstall() || iosCanAddToHomeScreen()}>
        <section>
          <h2>App</h2>
          <Show
            when={canInstall()}
            fallback={
              <div class="ms-row ms-note">
                <Icon name="share" />
                <span>
                  To install, tap Share in Safari, then <b>Add to Home Screen</b>.
                </span>
              </div>
            }
          >
            <button
              type="button"
              class="ms-row ms-start"
              onClick={() => void promptInstall()}
            >
              <Icon name="install" />
              Install app
            </button>
          </Show>
        </section>
      </Show>
      <section>
        <button type="button" class="ms-row ms-danger" onClick={() => void auth.logout()}>
          <Icon name="logout" />
          Sign out
        </button>
      </section>
    </div>
  );
}
