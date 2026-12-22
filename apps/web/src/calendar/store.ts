// What the calendar has loaded, by week, and the user's filters. Kept while the
// panel is closed, so opening it again is instant; dropped on sign-out.
import { createSignal, untrack } from "solid-js";
import { api, errorText } from "../api";
import type { Calendar } from "../api/types";
import { getEarnings, getEvents } from "./api";
import { parsePrefs, type Day, type Prefs } from "./model";

const PREFS_KEY = "candela.calendar.v1";
/** Shown without asking again for this long. */
const FRESH_MS = 5 * 60_000;
/** A source is being fetched by the server: ask again. */
const LOADING_RETRY_MS = 4_000;
const LOADING_RETRIES = 8;

function savedPrefs(): Prefs {
  try {
    return parsePrefs(localStorage.getItem(PREFS_KEY));
  } catch {
    return parsePrefs(null);
  }
}

const [prefs, setPrefsSignal] = createSignal<Prefs>(savedPrefs());
export { prefs };

export function setPrefs(change: Partial<Prefs>) {
  const next = { ...prefs(), ...change };
  setPrefsSignal(next);
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(next));
  } catch {
    // Storage refused: remembered until the page closes.
  }
}

/** One request's answer; the last good one stays while it is loaded again. */
export interface Part {
  data?: Calendar;
  error?: string;
  loading: boolean;
}

interface Entry {
  part: Part;
  at: number;
  retries: number;
}

type Kind = "events" | "speeches" | "earnings";

const [parts, setParts] = createSignal<ReadonlyMap<string, Entry>>(new Map());
const key = (kind: Kind, start: Day) => `${kind} ${start}`;
/** Counts up when everything is dropped, so late answers are ignored. */
let generation = 0;

const NOTHING: Part = { loading: true };
export const part = (kind: Kind, start: Day): Part =>
  parts().get(key(kind, start))?.part ?? NOTHING;

function put(id: string, entry: Entry) {
  setParts((old) => new Map(old).set(id, entry));
}

/** Loads a part of a week unless it is fresh or on its way. */
export async function load(kind: Kind, start: Day, force = false): Promise<void> {
  const id = key(kind, start);
  // Untracked: an effect that loads must not run again on the answer, or a
  // failing server is asked in a loop.
  const before = untrack(parts).get(id);
  const now = Date.now();
  if (before?.part.loading) return;
  if (before && !before.part.error && !force && now - before.at < FRESH_MS) return;
  const mine = generation;
  const retries = before?.retries ?? 0;
  put(id, { part: { data: before?.part.data, loading: true }, at: now, retries });
  try {
    const data = await (kind === "earnings"
      ? getEarnings(start)
      : getEvents(start, kind === "speeches"));
    if (mine !== generation) return;
    const waiting = data.sources.some((s) => s.state === "loading");
    const again = waiting && retries < LOADING_RETRIES;
    put(id, {
      part: { data, loading: false },
      at: Date.now(),
      retries: again ? retries + 1 : 0,
    });
    if (again)
      setTimeout(() => {
        if (mine === generation) void load(kind, start, true);
      }, LOADING_RETRY_MS);
  } catch (err) {
    if (mine !== generation) return;
    put(id, {
      part: { data: before?.part.data, error: errorText(err), loading: false },
      at: Date.now(),
      retries: 0,
    });
  }
}

/** Forgets loaded earnings: the user's Finnhub key changed. */
export function dropEarnings() {
  generation++;
  // Answers on their way are ignored now, so those parts start over too.
  const keep = ([id, e]: [string, Entry]) =>
    !id.startsWith("earnings") && !e.part.loading;
  setParts((old) => new Map([...old].filter(keep)));
}

api.onSession((user) => {
  if (user) return;
  generation++;
  setParts(new Map());
});
