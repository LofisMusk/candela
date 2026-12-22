import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type {
  CalendarEvent,
  CalendarSource,
  Earning,
  EarningsCalendar,
} from "../api/types";
import {
  DEFAULT_PREFS,
  addDays,
  dayLabel,
  earningFacts,
  earningsNote,
  findTicker,
  groupWeek,
  localDay,
  localTime,
  monday,
  parsePrefs,
  sessionLabel,
  sourceNotes,
  sourcesOf,
  usTicker,
  watchedTickers,
  weekLabel,
  zoneLabel,
  type Prefs,
} from "./model";

const zone = process.env.TZ;
beforeEach(() => {
  process.env.TZ = "Europe/Warsaw";
});
afterEach(() => {
  if (zone === undefined) delete process.env.TZ;
  else process.env.TZ = zone;
});

const event = (
  id: string,
  at: string,
  extra: Partial<CalendarEvent> = {},
): CalendarEvent => ({
  id,
  kind: "release",
  title: id,
  detail: null,
  region: "us",
  importance: "high",
  time: at.includes("T") ? Date.parse(`${at}Z`) : null,
  date: at.slice(0, 10),
  source: "bls",
  ...extra,
});

const earning = (
  symbol: string,
  date: string,
  extra: Partial<Earning> = {},
): Earning => ({
  symbol,
  date,
  session: null,
  year: null,
  quarter: null,
  eps_estimate: null,
  eps_actual: null,
  revenue_estimate: null,
  revenue_actual: null,
  ...extra,
});

const source = (
  id: CalendarSource["id"],
  extra: Partial<CalendarSource> = {},
): CalendarSource => ({
  id,
  name: id,
  url: "https://example.org",
  state: "ok",
  updated_at: null,
  failing_since: null,
  covers_until: null,
  ends_soon: false,
  ...extra,
});

describe("days", () => {
  it("finds the Monday of a week", () => {
    expect(monday("2027-01-25")).toBe("2027-01-25");
    expect(monday("2027-01-31")).toBe("2027-01-25");
    expect(monday("2027-01-01")).toBe("2026-12-28");
  });

  it("adds days across a change of the clocks", () => {
    expect(addDays("2027-03-27", 2)).toBe("2027-03-29");
    expect(addDays("2027-10-30", 2)).toBe("2027-11-01");
    expect(addDays("2027-03-01", -1)).toBe("2027-02-28");
  });

  it("labels days and weeks", () => {
    expect(dayLabel("2027-01-28")).toBe("Thu 28 Jan");
    expect(weekLabel("2027-01-25")).toBe("25 – 31 Jan 2027");
    expect(weekLabel("2026-12-28")).toBe("28 Dec – 3 Jan 2027");
  });

  it("uses the user's timezone for moments", () => {
    const ms = Date.parse("2027-01-28T23:30:00Z");
    expect(localDay(ms)).toBe("2027-01-29");
    expect(localTime(ms)).toBe("00:30");
    expect(zoneLabel(ms)).toBe("Europe/Warsaw (UTC+1)");
    expect(zoneLabel(Date.parse("2027-07-01T00:00:00Z"))).toBe("Europe/Warsaw (UTC+2)");
  });
});

describe("parsePrefs", () => {
  it("falls back to the defaults", () => {
    for (const raw of [null, "", "nope", "null", "[]", '{"show":"x","region":7}'])
      expect(parsePrefs(raw)).toEqual(DEFAULT_PREFS);
  });

  it("reads what was saved", () => {
    const saved: Prefs = {
      show: "earnings",
      region: "eu",
      allCompanies: true,
      speeches: true,
    };
    expect(parsePrefs(JSON.stringify(saved))).toEqual(saved);
  });
});

describe("groupWeek", () => {
  const events = [
    event("cpi", "2027-01-27T13:30"),
    event("late", "2027-01-27T23:30"), // the 28th in Warsaw
    event("before", "2027-01-24T23:30"), // Monday the 25th in Warsaw
    event("after", "2027-01-31T23:30"), // next Monday in Warsaw
    event("hicp", "2027-01-27", { region: "eu" }),
    event("speech", "2027-01-27T15:00", { kind: "speech" }),
  ];
  const earnings = [
    earning("MSFT", "2027-01-27", { revenue_estimate: 5 }),
    earning("ZZZ", "2027-01-27"),
    earning("BIG", "2027-01-27", { revenue_estimate: 9 }),
    earning("AAPL", "2027-01-30"),
  ];
  const group = (prefs: Partial<Prefs> = {}, today = "2027-01-26") =>
    groupWeek(
      "2027-01-25",
      events,
      earnings,
      new Set(["MSFT", "AAPL"]),
      { ...DEFAULT_PREFS, ...prefs },
      today,
    ).map((g) => [
      g.day.slice(8),
      g.events.map((e) => e.id).join(" "),
      g.mine.map((e) => e.symbol).join(" "),
      g.others.map((e) => e.symbol).join(" "),
    ]);

  it("puts events on the user's day, all-day ones first", () => {
    expect(group()).toEqual([
      ["25", "before", "", ""],
      ["26", "", "", ""],
      ["27", "hicp cpi", "MSFT", ""],
      ["28", "late", "", ""],
      ["29", "", "", ""],
      ["30", "", "AAPL", ""],
    ]);
  });

  it("lists other companies by size after the watchlist", () => {
    expect(group({ allCompanies: true })[2]).toEqual([
      "27",
      "hicp cpi",
      "MSFT",
      "BIG ZZZ",
    ]);
  });

  it("applies the filters", () => {
    expect(group({ show: "earnings" })[2]).toEqual(["27", "", "MSFT", ""]);
    expect(group({ show: "economy" })[2]).toEqual(["27", "hicp cpi", "", ""]);
    expect(group({ region: "eu" })[2]).toEqual(["27", "hicp", "", ""]);
    expect(group({ region: "us", speeches: true })[2]).toEqual([
      "27",
      "cpi speech",
      "MSFT",
      "",
    ]);
  });

  it("keeps an empty weekend day only when it is today", () => {
    expect(group({}, "2027-01-31").at(-1)).toEqual(["31", "", "", ""]);
  });
});

describe("companies", () => {
  it("knows the US ticker of a symbol", () => {
    const cases: [string, string | undefined][] = [
      ["NASDAQ:AAPL", "AAPL"],
      ["ALPACA:BRK.B", "BRK.B"],
      ["YAHOO:BRK-B", "BRK.B"],
      ["YAHOO:MSFT", "MSFT"],
      ["YAHOO:BTC-USD", undefined],
      ["YAHOO:SAP.DE", undefined],
      ["YAHOO:NQ=F", undefined],
      ["YAHOO:^GSPC", undefined],
      ["CME:NQ1!", undefined],
      ["BINANCE:BTCUSDT", undefined],
      ["AAPL", undefined],
    ];
    for (const [symbol, ticker] of cases) expect(usTicker(symbol), symbol).toBe(ticker);
  });

  it("reads the watchlist and search results", () => {
    const list = ["###US", "NYSE:GM", "ALPACA:GM", "BINANCE:BTCUSDT", "YAHOO:BRK-B"];
    expect([...watchedTickers(list)]).toEqual([
      ["GM", "NYSE:GM"],
      ["BRK.B", "YAHOO:BRK-B"],
    ]);
    const hits = ["CME:GM1!", "YAHOO:GM.DE", "NYSE:GME", "NYSE:GM", "YAHOO:GM"];
    expect(findTicker(hits, "GM")).toBe("NYSE:GM");
    expect(findTicker(hits, "F")).toBeUndefined();
  });

  it("shows only what is known", () => {
    expect(earningFacts(earning("A", "2027-01-27"))).toEqual([]);
    const planned = earning("AAPL", "2027-01-28", {
      session: "after_close",
      quarter: 1,
      year: 2027,
      eps_estimate: 2.71,
      revenue_estimate: 138.5e9,
    });
    expect(earningFacts(planned)).toEqual([
      "Q1 2027",
      "EPS est. $2.71",
      "Rev. est. $138.5B",
    ]);
    expect(sessionLabel(planned)).toBe("After close");
    const reported = earning("GM", "2027-01-26", {
      year: 2026,
      eps_estimate: 0.1,
      eps_actual: -0.254,
      revenue_actual: 47.1e9,
    });
    expect(earningFacts(reported)).toEqual([
      "2026",
      "EPS −$0.25, est. $0.10",
      "Rev. $47.1B",
    ]);
    expect(sessionLabel(reported)).toBe("");
  });
});

describe("notes", () => {
  const today = "2027-01-26";
  const at = (iso: string) => Date.parse(iso);

  it("says nothing when all is well", () => {
    const sources = [source("bls", { covers_until: "2027-12-16" }), source("bea")];
    expect(sourceNotes(sources, "2027-01-25", today)).toEqual([]);
  });

  it("names what is missing and since when", () => {
    const sources = [
      source("bea", { state: "loading" }),
      source("fed", {
        state: "unavailable",
        failing_since: at("2027-01-26T08:05:00Z"),
      }),
      source("eurostat", {
        state: "stale",
        updated_at: at("2027-01-24T08:00:00Z"),
        failing_since: at("2027-01-25T08:00:00Z"),
      }),
    ];
    expect(sourceNotes(sources, "2027-01-25", today)).toEqual([
      "Still loading BEA…",
      "Federal Reserve is missing: not reachable since today 09:05.",
      "Eurostat is from 24 Jan 2027: not reachable since 25 Jan 2027.",
    ]);
    const off = (["bea", "fed", "eurostat"] as const).map((id) =>
      source(id, { state: "off" }),
    );
    expect(sourceNotes(off, "2027-01-25", today)).toEqual([
      "BEA, Federal Reserve and Eurostat: switched off on this server.",
    ]);
  });

  it("warns before and after a list ends", () => {
    const bls = [source("bls", { covers_until: "2027-12-16", ends_soon: true })];
    expect(sourceNotes(bls, "2027-11-01", "2027-11-02")).toEqual([
      "BLS dates end on 16 Dec 2027; the server needs an update.",
    ]);
    expect(sourceNotes(bls, "2027-12-13", "2027-11-02")).toEqual([
      "BLS dates are known until 16 Dec 2027.",
    ]);
    const fed = [source("fed", { covers_until: "2028-01-26" })];
    expect(sourceNotes(fed, "2028-01-24", today)).toEqual([
      "FOMC meeting dates are known until 26 Jan 2028.",
    ]);
  });

  it("looks only at sources of the region", () => {
    const all = (["bls", "bea", "fed", "eurostat", "ecb"] as const).map((id) =>
      source(id),
    );
    const ids = (region: "all" | "us" | "eu") => sourcesOf(all, region).map((s) => s.id);
    expect(ids("all")).toHaveLength(5);
    expect(ids("us")).toEqual(["bls", "bea", "fed"]);
    expect(ids("eu")).toEqual(["eurostat", "ecb"]);
  });

  it("explains missing earnings", () => {
    const earnings = (state: EarningsCalendar["state"], items: Earning[] = []) => ({
      state,
      items,
      source_name: "Finnhub",
      source_url: "https://finnhub.io",
      updated_at: null,
    });
    const note = (e?: EarningsCalendar, start = "2027-01-25") =>
      earningsNote(e, start, today);
    expect(note()).toBeUndefined();
    expect(note(earnings("ok"))).toBeUndefined();
    expect(note(earnings("no_key"))?.link).toBe("Add a key");
    expect(note(earnings("key_rejected"))?.link).toBe("Check the key");
    expect(note(earnings("rate_limited"))?.text).toContain("limit");
    expect(note(earnings("unavailable"))?.text).toContain("does not answer");
    expect(note(earnings("ok"), "2026-12-07")?.text).toContain("older than a month");
    const some = [earning("A", "2026-12-08")];
    expect(note(earnings("ok", some), "2026-12-07")).toBeUndefined();
  });
});
