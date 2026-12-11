// Journal REST calls (docs/api-paper.md "Journal") and the filter → query mapping.
import { api } from "../api";
import type { JournalEntry, JournalEntryInput, JournalPage } from "../api/types";

export interface JournalFilters {
  accountId?: string;
  symbol?: string;
  tag?: string;
  /** `YYYY-MM-DD`, local dates; `to` is inclusive in the UI. */
  from?: string;
  to?: string;
}

export const PAGE_SIZE = 50;

/** Local midnight of a `YYYY-MM-DD` date in ms, or undefined. */
export function dayStart(date: string | undefined): number | undefined {
  const m = date ? /^(\d{4})-(\d{2})-(\d{2})$/.exec(date) : null;
  if (!m) return undefined;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime();
}

/** The query string for `GET /journal/entries` (`to` becomes the next midnight). */
export function journalQuery(f: JournalFilters, offset = 0, limit = PAGE_SIZE): string {
  const p = new URLSearchParams();
  if (f.accountId) p.set("account_id", f.accountId);
  if (f.symbol?.trim()) p.set("symbol", f.symbol.trim().toUpperCase());
  if (f.tag?.trim()) p.set("tag", f.tag.trim().toLowerCase());
  const from = dayStart(f.from);
  if (from !== undefined) p.set("from", String(from));
  const to = dayStart(f.to);
  if (to !== undefined) {
    const next = new Date(to);
    next.setDate(next.getDate() + 1);
    p.set("to", String(next.getTime()));
  }
  p.set("limit", String(limit));
  if (offset) p.set("offset", String(offset));
  return p.toString();
}

export const listEntries = (f: JournalFilters, offset = 0) =>
  api.request<JournalPage>("get", `/api/v1/journal/entries?${journalQuery(f, offset)}`);

export const createEntry = (body: JournalEntryInput) =>
  api.request<JournalEntry>("post", "/api/v1/journal/entries", body);

export const updateEntry = (id: string, body: JournalEntryInput) =>
  api.request<JournalEntry>(
    "put",
    `/api/v1/journal/entries/${encodeURIComponent(id)}`,
    body,
  );

export const deleteEntry = (id: string) =>
  api.request<void>("delete", `/api/v1/journal/entries/${encodeURIComponent(id)}`);

/** Splits "a, b,  c" into labels; tags are lower-cased like the server stores them. */
export function splitLabels(text: string, lower = false): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of text.split(",")) {
    const v = (lower ? raw.toLowerCase() : raw).trim();
    const key = v.toLowerCase();
    if (v && !seen.has(key)) {
      seen.add(key);
      out.push(v);
    }
  }
  return out;
}

/** Limits from docs/api-paper.md (checked again by the server). */
export const LIMITS = { title: 200, notes: 50_000, labels: 20, label: 40, setup: 100 };

/** Client-side checks; keys are field names, values the message. */
export function validateEntry(input: JournalEntryInput): Record<string, string> {
  const errs: Record<string, string> = {};
  const title = input.title.trim();
  if (!title || title.length > LIMITS.title) errs.title = `1–${LIMITS.title} characters`;
  if ((input.notes ?? "").length > LIMITS.notes)
    errs.notes = `At most ${LIMITS.notes.toLocaleString("en-US")} characters`;
  for (const key of ["tags", "mistakes"] as const) {
    const list = input[key] ?? [];
    if (list.length > LIMITS.labels) errs[key] = `At most ${LIMITS.labels}`;
    else if (list.some((l) => l.length > LIMITS.label))
      errs[key] = `Each at most ${LIMITS.label} characters`;
  }
  if ((input.setup ?? "").length > LIMITS.setup)
    errs.setup = `At most ${LIMITS.setup} characters`;
  return errs;
}
