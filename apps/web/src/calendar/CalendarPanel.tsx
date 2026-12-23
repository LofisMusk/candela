// The event calendar: one week of economic events and company earnings, by day.
// Right panel on desktop, inside CalendarScreen on phones.
import { A } from "@solidjs/router";
import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  type JSX,
} from "solid-js";
import { errorText } from "../api";
import type { CalendarEvent, Earning } from "../api/types";
import { searchSymbols } from "../market/api";
import { watchlist } from "../state/workspace";
import Icon from "../ui/Icon";
import SymbolLogo from "../ui/SymbolLogo";
import {
  addDays,
  dayLabel,
  earningFacts,
  earningsNote,
  findTicker,
  groupWeek,
  isEmpty,
  localDay,
  localTime,
  monday,
  sessionLabel,
  showsEarnings,
  showsEconomy,
  sourceNotes,
  sourcesOf,
  watchedTickers,
  weekLabel,
  zoneLabel,
  type Day,
  type DayGroup,
  type RegionFilter,
  type Show as ShowFilter,
} from "./model";
import { load, part, prefs, setPrefs } from "./store";
import "../ui/modal.css"; // .seg
import "./calendar.css";

/** Companies listed for a day before "Show all". */
const COMPANIES = 25;

const SHOW: [ShowFilter, string][] = [
  ["all", "All"],
  ["economy", "Economy"],
  ["earnings", "Earnings"],
];
const REGIONS: [RegionFilter, string][] = [
  ["all", "All"],
  ["us", "US"],
  ["eu", "EU"],
];
const IMPORTANCE = { low: "Low", medium: "Medium", high: "High" } as const;

export interface CalendarPanelProps {
  /** 44 px targets (phones). */
  touch?: boolean;
  /** Show this symbol on the chart. */
  onOpen: (symbol: string) => void;
  /** Hides the title: the screen around the panel has one. */
  bare?: boolean;
  /** The user goes to the settings: a screen over the page has to close. */
  onLeave?: () => void;
}

export default function CalendarPanel(props: CalendarPanelProps) {
  const [now, setNow] = createSignal(Date.now());
  const today = createMemo(() => localDay(now()));
  const [week, setWeek] = createSignal<Day>(monday(today()));
  const kind = () => (prefs().speeches ? "speeches" : "events");

  const refresh = (force = false) => {
    if (showsEconomy(prefs())) void load(kind(), week(), force);
    if (showsEarnings(prefs())) void load("earnings", week(), force);
  };
  createEffect(() => {
    now(); // once a minute; loads only what is no longer fresh
    refresh();
  });
  const timer = setInterval(() => setNow(Date.now()), 60_000);
  onCleanup(() => clearInterval(timer));

  const economy = () => part(kind(), week());
  const events = () => economy().data ?? part("events", week()).data;
  const reports = () => part("earnings", week());
  const earnings = () => reports().data?.earnings ?? undefined;

  const watched = createMemo(() => watchedTickers(watchlist()));
  const groups = createMemo(() =>
    groupWeek(
      week(),
      events()?.events ?? [],
      earnings()?.items ?? [],
      new Set(watched().keys()),
      prefs(),
      today(),
    ),
  );
  const loading = () =>
    (showsEconomy(prefs()) && economy().loading) ||
    (showsEarnings(prefs()) && reports().loading);
  /** Something to show, or an answer that there is nothing. */
  const settled = () =>
    (showsEconomy(prefs()) && events() !== undefined) ||
    (showsEarnings(prefs()) && earnings() !== undefined);
  const sources = () => sourcesOf(events()?.sources ?? [], prefs().region);
  const notes = createMemo(() =>
    showsEconomy(prefs()) ? sourceNotes(sources(), week(), today()) : [],
  );
  const keyNote = createMemo(() =>
    showsEarnings(prefs()) ? earningsNote(earnings(), week(), today()) : undefined,
  );
  const failures = () =>
    [
      showsEconomy(prefs()) && economy().error
        ? `Could not load economic events: ${economy().error}`
        : undefined,
      showsEarnings(prefs()) && reports().error
        ? `Could not load earnings: ${reports().error}`
        : undefined,
    ].filter((f) => f !== undefined);

  // ---- opening a company ----
  const [opening, setOpening] = createSignal<string>();
  const [openError, setOpenError] = createSignal<string>();
  let request: AbortController | undefined;
  onCleanup(() => request?.abort());
  const open = async (ticker: string) => {
    request?.abort();
    setOpenError(undefined);
    const known = watched().get(ticker);
    if (known) {
      setOpening(undefined);
      return props.onOpen(known);
    }
    const mine = (request = new AbortController());
    setOpening(ticker);
    try {
      const hits = await searchSymbols(ticker, mine.signal);
      if (mine.signal.aborted) return;
      const symbol = findTicker(
        hits.map((h) => h.symbol),
        ticker,
      );
      if (symbol) props.onOpen(symbol);
      else setOpenError(`Your data sources have no chart for ${ticker}.`);
    } catch (err) {
      if (!mine.signal.aborted) setOpenError(errorText(err));
    } finally {
      if (request === mine) setOpening(undefined);
    }
  };

  const settings = (text: string) => (
    <A
      href="/settings/providers"
      class="cal-link"
      state={{ inApp: true }}
      onClick={() => props.onLeave?.()}
    >
      {text}
    </A>
  );

  return (
    <div class="cal" classList={{ touch: props.touch }}>
      <div class="cal-head">
        <Show when={!props.bare}>
          <b class="cal-title">Calendar</b>
        </Show>
        <button
          type="button"
          class="cal-btn"
          disabled={week() === monday(today())}
          onClick={() => setWeek(monday(today()))}
        >
          This week
        </button>
        <span class="cal-spacer" />
        <button
          type="button"
          class="cal-icon"
          aria-label="Refresh"
          title="Refresh"
          disabled={loading()}
          onClick={() => refresh(true)}
        >
          <Icon name="refresh" />
        </button>
      </div>
      <div class="cal-week">
        <button
          type="button"
          class="cal-icon"
          aria-label="Previous week"
          title="Previous week"
          onClick={() => setWeek(addDays(week(), -7))}
        >
          <Icon name="back" />
        </button>
        <span aria-live="polite">{weekLabel(week())}</span>
        <button
          type="button"
          class="cal-icon cal-next"
          aria-label="Next week"
          title="Next week"
          onClick={() => setWeek(addDays(week(), 7))}
        >
          <Icon name="back" />
        </button>
      </div>
      <div class="cal-filters">
        <Choice
          label="Show"
          options={SHOW}
          value={prefs().show}
          onChange={(show) => setPrefs({ show })}
        />
        <Choice
          label="Region"
          options={REGIONS}
          value={prefs().region}
          onChange={(region) => setPrefs({ region })}
        />
        <Show when={showsEarnings(prefs())}>
          <label class="cal-check">
            <input
              type="checkbox"
              checked={prefs().allCompanies}
              onChange={(e) => setPrefs({ allCompanies: e.currentTarget.checked })}
            />
            All companies
          </label>
        </Show>
        <Show when={showsEconomy(prefs()) && prefs().region !== "eu"}>
          <label class="cal-check">
            <input
              type="checkbox"
              checked={prefs().speeches}
              onChange={(e) => setPrefs({ speeches: e.currentTarget.checked })}
            />
            Fed speeches
          </label>
        </Show>
      </div>

      <div class="cal-body" aria-busy={loading()}>
        <For each={failures()}>
          {(text) => (
            <p class="cal-note down" role="alert">
              {text}{" "}
              <button type="button" class="cal-link" onClick={() => refresh()}>
                Retry
              </button>
            </p>
          )}
        </For>
        <Show when={openError()}>
          <p class="cal-note down" role="alert">
            {openError()}
          </p>
        </Show>
        <Show when={keyNote()}>
          {(note) => (
            <p class="cal-note">
              {note().text} <Show when={note().link}>{(text) => settings(text())}</Show>
            </p>
          )}
        </Show>
        <For each={notes()}>{(text) => <p class="cal-note">{text}</p>}</For>

        <Show
          when={settled()}
          fallback={
            <Show when={loading()}>
              <p class="cal-note" role="status">
                Loading…
              </p>
            </Show>
          }
        >
          <For each={groups()}>
            {(group) => (
              <DaySection
                group={group}
                today={group.day === today()}
                past={group.day < today()}
                symbolOf={(ticker) => watched().get(ticker)}
                opening={opening()}
                onOpen={(ticker) => void open(ticker)}
              />
            )}
          </For>
          <Show when={showsEarnings(prefs()) && earnings()?.state === "ok"}>
            <Show
              when={
                !prefs().allCompanies &&
                (earnings()?.items.length ?? 0) > 0 &&
                groups().every((g) => !g.mine.length)
              }
            >
              <p class="cal-note">
                No company of your watchlist reports this week.{" "}
                <button
                  type="button"
                  class="cal-link"
                  onClick={() => setPrefs({ allCompanies: true })}
                >
                  Show all companies
                </button>
              </p>
            </Show>
          </Show>
          <footer class="cal-foot">
            <Show when={sources().length && showsEconomy(prefs())}>
              <p>
                Sources:{" "}
                <For each={sources()}>
                  {(s, i) => (
                    <>
                      {i() ? ", " : ""}
                      <SourceLink href={s.url}>{s.name}</SourceLink>
                    </>
                  )}
                </For>
                . Selection, titles and importance by Candela.
              </p>
            </Show>
            <Show when={showsEarnings(prefs()) && earnings()?.items.length}>
              <p>
                Earnings from{" "}
                <SourceLink href={earnings()!.source_url}>
                  {earnings()!.source_name}
                </SourceLink>
                , by date in New York.
              </p>
            </Show>
            <p>Times in {zoneLabel(now())}. Dates can change.</p>
          </footer>
        </Show>
      </div>
    </div>
  );
}

function SourceLink(props: { href: string; children: JSX.Element }) {
  return (
    <a href={props.href} target="_blank" rel="noopener noreferrer">
      {props.children}
    </a>
  );
}

function Choice<T extends string>(props: {
  label: string;
  options: [T, string][];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div class="seg" role="radiogroup" aria-label={props.label}>
      <For each={props.options}>
        {([value, text]) => (
          <button
            type="button"
            role="radio"
            aria-checked={props.value === value}
            classList={{ on: props.value === value }}
            onClick={() => props.onChange(value)}
          >
            {text}
          </button>
        )}
      </For>
    </div>
  );
}

function DaySection(props: {
  group: DayGroup;
  today: boolean;
  past: boolean;
  symbolOf: (ticker: string) => string | undefined;
  opening: string | undefined;
  onOpen: (ticker: string) => void;
}) {
  const [all, setAll] = createSignal(false);
  const others = () =>
    all() ? props.group.others : props.group.others.slice(0, COMPANIES);
  const company = (e: Earning) => (
    <EarningRow
      earning={e}
      symbol={props.symbolOf(e.symbol)}
      busy={props.opening === e.symbol}
      onOpen={() => props.onOpen(e.symbol)}
    />
  );
  return (
    <section class="cal-day" classList={{ today: props.today, past: props.past }}>
      <h3>
        <span>{dayLabel(props.group.day)}</span>
        <Show when={props.today}>
          <span class="cal-today">Today</span>
        </Show>
        <Show when={isEmpty(props.group)}>
          <span class="cal-none">Nothing scheduled</span>
        </Show>
      </h3>
      <Show when={!isEmpty(props.group)}>
        <ul>
          <For each={props.group.events}>{(e) => <EventRow event={e} />}</For>
          <For each={props.group.mine}>{company}</For>
          <For each={others()}>{company}</For>
        </ul>
        <Show when={props.group.others.length > others().length}>
          <button type="button" class="cal-more" onClick={() => setAll(true)}>
            Show all {props.group.others.length} companies
          </button>
        </Show>
      </Show>
    </section>
  );
}

function EventRow(props: { event: CalendarEvent }) {
  const e = () => props.event;
  const importance = () => `${IMPORTANCE[e().importance]} importance`;
  return (
    <li class="cal-row" data-importance={e().importance}>
      <span class="cal-time">{e().time == null ? "All day" : localTime(e().time!)}</span>
      <span class="cal-mark" role="img" aria-label={importance()} title={importance()}>
        <i />
        <i />
        <i />
      </span>
      <span class="cal-text">
        <span class="cal-name">{e().title}</span>
        <Show when={e().detail}>
          <span class="cal-sub">{e().detail}</span>
        </Show>
      </span>
      <span class="cal-region">{e().region.toUpperCase()}</span>
    </li>
  );
}

function EarningRow(props: {
  earning: Earning;
  /** Its symbol on the watchlist. */
  symbol: string | undefined;
  busy: boolean;
  onOpen: () => void;
}) {
  const e = () => props.earning;
  return (
    <li>
      <button
        type="button"
        class="cal-row cal-company"
        title={`Show ${e().symbol} on the chart`}
        aria-busy={props.busy}
        onClick={() => props.onOpen()}
      >
        <SymbolLogo
          symbol={props.symbol ?? `NASDAQ:${e().symbol}`}
          freeOnly={!props.symbol}
          class="wl-badge"
        />
        <span class="cal-text">
          <span class="cal-line">
            <span class="cal-name">{e().symbol}</span>
            <span class="cal-session">{props.busy ? "Opening…" : sessionLabel(e())}</span>
          </span>
          <span class="cal-sub">{earningFacts(e()).join(" · ")}</span>
        </span>
      </button>
    </li>
  );
}
