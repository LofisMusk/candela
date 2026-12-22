// Pure helpers of the event calendar (tested in model.test.ts): weeks, grouping
// by day in the user's timezone, what is shown and how, notes about sources.
import type {
  CalendarEvent,
  CalendarSource,
  CalendarSourceId,
  Earning,
  EarningsCalendar,
} from "../api/types";
import { formatVolume, splitSymbol } from "../market/format";
import { isSection, type WatchItem } from "../state/watchlist";

/** A calendar date, `2027-01-28`. */
export type Day = string;

const DAY_MS = 86_400_000;
const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split(" ");

// ---------- days ----------

const pad = (n: number) => String(n).padStart(2, "0");
const utc = (day: Day) => Date.parse(`${day}T00:00:00Z`);

/** The date of a moment in the user's timezone. */
export function localDay(ms: number): Day {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** `14:30` in the user's timezone. */
export function localTime(ms: number): string {
  const d = new Date(ms);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export const addDays = (day: Day, n: number): Day =>
  new Date(utc(day) + n * DAY_MS).toISOString().slice(0, 10);

/** Days since Monday. */
const weekday = (day: Day) => (new Date(utc(day)).getUTCDay() + 6) % 7;

/** The Monday of a day's week. */
export const monday = (day: Day): Day => addDays(day, -weekday(day));

/** `Thu 28 Jan`. */
export function dayLabel(day: Day): string {
  const d = new Date(utc(day));
  return `${WEEKDAYS[weekday(day)]} ${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]}`;
}

/** `28 Jan 2027`. */
export function dateLabel(day: Day): string {
  const d = new Date(utc(day));
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

/** `25 – 31 Jan 2027`, `28 Dec – 3 Jan 2027`. */
export function weekLabel(start: Day): string {
  const from = new Date(utc(start));
  const to = addDays(start, 6);
  const month = MONTHS[from.getUTCMonth()]!;
  const same = start.slice(0, 7) === to.slice(0, 7);
  return `${from.getUTCDate()}${same ? "" : ` ${month}`} – ${dateLabel(to)}`;
}

/** The zone times are shown in: `Europe/Warsaw (UTC+1)`. */
export function zoneLabel(ms: number): string {
  const minutes = -new Date(ms).getTimezoneOffset();
  const [h, m] = [Math.floor(Math.abs(minutes) / 60), Math.abs(minutes) % 60];
  const offset = `UTC${minutes < 0 ? "−" : "+"}${h}${m ? `:${pad(m)}` : ""}`;
  const name = Intl.DateTimeFormat().resolvedOptions().timeZone;
  return name ? `${name} (${offset})` : offset;
}

// ---------- what is shown ----------

export type Show = "all" | "economy" | "earnings";
export type RegionFilter = "all" | "us" | "eu";

export interface Prefs {
  show: Show;
  region: RegionFilter;
  /** Earnings of every company, not only of the watchlist. */
  allCompanies: boolean;
  /** Speeches and testimony of the Federal Reserve Board. */
  speeches: boolean;
}

export const DEFAULT_PREFS: Prefs = {
  show: "all",
  region: "all",
  allCompanies: false,
  speeches: false,
};

/** Saved filters; anything unknown falls back to the default. */
export function parsePrefs(raw: string | null): Prefs {
  let v: Partial<Record<keyof Prefs, unknown>> = {};
  try {
    const parsed: unknown = JSON.parse(raw ?? "{}");
    if (parsed && typeof parsed === "object") v = parsed;
  } catch {
    // Damaged: defaults.
  }
  return {
    show: v.show === "economy" || v.show === "earnings" ? v.show : "all",
    region: v.region === "us" || v.region === "eu" ? v.region : "all",
    allCompanies: v.allCompanies === true,
    speeches: v.speeches === true,
  };
}

/** Finnhub's free plan has US companies only. */
export const showsEarnings = (p: Prefs) => p.show !== "economy" && p.region !== "eu";
export const showsEconomy = (p: Prefs) => p.show !== "earnings";

export interface DayGroup {
  day: Day;
  events: CalendarEvent[];
  /** Companies of the watchlist. */
  mine: Earning[];
  /** The others, largest expected revenue first. */
  others: Earning[];
}

/**
 * The days of a week with what happens on them. Events with a time go to the
 * day it is in the user's timezone; all-day events and earnings keep the date
 * of their source. Weekends are left out when empty.
 */
export function groupWeek(
  start: Day,
  events: readonly CalendarEvent[],
  earnings: readonly Earning[],
  watched: ReadonlySet<string>,
  prefs: Prefs,
  today: Day,
): DayGroup[] {
  const days = new Map<Day, DayGroup>();
  for (let i = 0; i < 7; i++) {
    const day = addDays(start, i);
    days.set(day, { day, events: [], mine: [], others: [] });
  }
  if (showsEconomy(prefs)) {
    for (const e of events) {
      if (prefs.region !== "all" && e.region !== prefs.region) continue;
      if (e.kind === "speech" && !prefs.speeches) continue;
      const day = e.time == null ? e.date : localDay(e.time);
      days.get(day)?.events.push(e);
    }
  }
  if (showsEarnings(prefs)) {
    for (const e of earnings) {
      const group = days.get(e.date);
      if (!group) continue;
      if (watched.has(e.symbol)) group.mine.push(e);
      else if (prefs.allCompanies) group.others.push(e);
    }
  }
  const size = (e: Earning) => e.revenue_estimate ?? e.revenue_actual ?? -1;
  for (const g of days.values()) {
    // Stable, so events at the same time keep the server's order.
    g.events.sort((a, b) => (a.time ?? 0) - (b.time ?? 0));
    g.mine.sort((a, b) => a.symbol.localeCompare(b.symbol));
    g.others.sort((a, b) => size(b) - size(a) || a.symbol.localeCompare(b.symbol));
  }
  return [...days.values()].filter(
    (g) => weekday(g.day) < 5 || !isEmpty(g) || g.day === today,
  );
}

export const isEmpty = (g: DayGroup) =>
  !g.events.length && !g.mine.length && !g.others.length;

// ---------- companies ----------

const US_EXCHANGES = new Set([
  "NASDAQ",
  "NYSE",
  "AMEX",
  "ARCA",
  "BATS",
  "ALPACA",
  "DATABENTO",
]);

/**
 * The US ticker of a symbol as Finnhub writes it: `NASDAQ:AAPL` → `AAPL`,
 * `YAHOO:BRK-B` → `BRK.B`. Undefined for coins, futures, indexes and foreign
 * shares.
 */
export function usTicker(symbol: string): string | undefined {
  const { provider, ticker } = splitSymbol(symbol);
  const yahoo = provider === "YAHOO";
  if (!yahoo && !US_EXCHANGES.has(provider)) return undefined;
  const m = (yahoo ? /^([A-Z]+)(?:-([A-Z]))?$/ : /^([A-Z]+)(?:[.-]([A-Z]))?$/).exec(
    ticker.toUpperCase(),
  );
  return m ? (m[2] ? `${m[1]}.${m[2]}` : m[1]) : undefined;
}

/** US tickers on the watchlist, each with its (first) symbol there. */
export function watchedTickers(list: readonly WatchItem[]): Map<string, string> {
  const out = new Map<string, string>();
  for (const item of list) {
    const ticker = isSection(item) ? undefined : usTicker(item);
    if (ticker && !out.has(ticker)) out.set(ticker, item);
  }
  return out;
}

/** The search result that is exactly this US ticker. */
export const findTicker = (symbols: readonly string[], ticker: string) =>
  symbols.find((s) => usTicker(s) === ticker);

const SESSIONS = {
  before_open: "Before open",
  during_market: "During market",
  after_close: "After close",
} as const;

export const sessionLabel = (e: Earning) => (e.session ? SESSIONS[e.session] : "");

const eps = (v: number) => (v < 0 ? `−$${(-v).toFixed(2)}` : `$${v.toFixed(2)}`);

/** `$138.5B`, `$67.1B`: rounded, an estimate is not known to the last digit. */
function revenue(v: number): string {
  const size = Math.abs(v);
  const text = formatVolume(Number(size.toPrecision(size >= 1e11 ? 4 : 3)));
  return v < 0 ? `−$${text}` : `$${text}`;
}

/** `EPS $3.10, est. $2.95`; undefined when neither is known. */
function figure(
  name: string,
  actual: number | null | undefined,
  estimate: number | null | undefined,
  format: (v: number) => string,
): string | undefined {
  if (actual != null) {
    const est = estimate != null ? `, est. ${format(estimate)}` : "";
    return `${name} ${format(actual)}${est}`;
  }
  return estimate != null ? `${name} est. ${format(estimate)}` : undefined;
}

/** The facts known about a report: `Q1 2027`, `EPS est. $2.71`, `Rev. est. $138.5B`. */
export function earningFacts(e: Earning): string[] {
  const period = e.quarter
    ? `Q${e.quarter}${e.year ? ` ${e.year}` : ""}`
    : e.year
      ? String(e.year)
      : undefined;
  return [
    period,
    figure("EPS", e.eps_actual, e.eps_estimate, eps),
    figure("Rev.", e.revenue_actual, e.revenue_estimate, revenue),
  ].filter((s) => s !== undefined);
}

// ---------- notes ----------

const SHORT: Record<CalendarSourceId, string> = {
  bls: "BLS",
  bea: "BEA",
  fed: "Federal Reserve",
  eurostat: "Eurostat",
  ecb: "ECB",
};

const and = (names: string[]) =>
  names.length < 2
    ? names.join("")
    : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;

/** `today 14:05` or `28 Jan 2027`. */
function since(ms: number, today: Day): string {
  const day = localDay(ms);
  return day === today ? `today ${localTime(ms)}` : dateLabel(day);
}

/** Sources whose events the region filter shows. */
export const sourcesOf = (sources: readonly CalendarSource[], region: RegionFilter) =>
  sources.filter(
    (s) =>
      region === "all" || (s.id === "eurostat" || s.id === "ecb") === (region === "eu"),
  );

/** What the user has to know about the sources of the week shown. */
export function sourceNotes(
  sources: readonly CalendarSource[],
  start: Day,
  today: Day,
): string[] {
  const notes: string[] = [];
  const names = (state: CalendarSource["state"]) =>
    sources.filter((s) => s.state === state).map((s) => SHORT[s.id]);
  const loading = names("loading");
  if (loading.length) notes.push(`Still loading ${and(loading)}…`);
  for (const s of sources) {
    const failing = s.failing_since ? since(s.failing_since, today) : undefined;
    if (s.state === "unavailable")
      notes.push(`${SHORT[s.id]} is missing: not reachable since ${failing}.`);
    if (s.state === "stale" && s.updated_at)
      notes.push(
        `${SHORT[s.id]} is from ${since(s.updated_at, today)}: not reachable since ${failing}.`,
      );
  }
  const off = names("off");
  if (off.length) notes.push(`${and(off)}: switched off on this server.`);
  for (const s of sources) {
    if (!s.covers_until) continue;
    const what = s.id === "fed" ? "FOMC meeting" : SHORT[s.id];
    const until = dateLabel(s.covers_until);
    if (addDays(start, 6) > s.covers_until)
      notes.push(`${what} dates are known until ${until}.`);
    else if (s.ends_soon)
      notes.push(`${what} dates end on ${until}; the server needs an update.`);
  }
  return notes;
}

export interface EarningsNote {
  text: string;
  /** Text of a link to the key settings. */
  link?: string;
}

/** What the user has to know about the earnings of the week shown. */
export function earningsNote(
  earnings: EarningsCalendar | undefined,
  start: Day,
  today: Day,
): EarningsNote | undefined {
  switch (earnings?.state) {
    case "no_key":
      return {
        text: "Company earnings need your own free Finnhub key.",
        link: "Add a key",
      };
    case "key_rejected":
      return { text: "Finnhub does not accept your key.", link: "Check the key" };
    case "rate_limited":
      return {
        text: "Finnhub's request limit is reached: earnings may be incomplete. Try again in a minute.",
      };
    case "unavailable":
      return { text: "Finnhub does not answer: earnings may be missing or old." };
    case "ok":
      // One month of history on the free plan.
      if (!earnings.items.length && addDays(start, 6) < addDays(today, -30))
        return { text: "Finnhub's free plan has no earnings older than a month." };
  }
  return undefined;
}
