// Pure helpers for the Settings screen (tested in model.test.ts).
import type { ProviderEntry } from "../api/types";

export type SectionId = "account" | "security" | "notifications" | "providers" | "import";

export const SECTIONS: { id: SectionId; label: string; hint: string }[] = [
  { id: "account", label: "Account", hint: "Username, email, sign out" },
  { id: "security", label: "Security", hint: "Password and passkeys" },
  { id: "notifications", label: "Notifications", hint: "ntfy, push, email" },
  { id: "providers", label: "Data providers", hint: "Your Alpaca and Finnhub keys" },
  { id: "import", label: "Import", hint: "Watchlists, paper trades, scripts" },
];

export function sectionId(raw: string | undefined): SectionId | undefined {
  return SECTIONS.find((s) => s.id === raw)?.id;
}

export const PASSKEY_NAME_MAX = 64;

/** Client-side check for a passkey name (the server trims and allows 1–64). */
export function checkPasskeyName(name: string): string | undefined {
  const n = name.trim();
  if (!n) return "Enter a name";
  if ([...n].length > PASSKEY_NAME_MAX) return `At most ${PASSKEY_NAME_MAX} characters`;
  return undefined;
}

/** Replaces the item with the same id, or appends it (lists are oldest first). */
export function upsertById<T extends { id: string }>(list: readonly T[], item: T): T[] {
  const i = list.findIndex((x) => x.id === item.id);
  if (i < 0) return [...list, item];
  const out = list.slice();
  out[i] = item;
  return out;
}

export function withoutId<T extends { id: string }>(list: readonly T[], id: string): T[] {
  return list.filter((x) => x.id !== id);
}

const MONTHS = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split(" ");

/** "13 Dec 2026" in local time. */
export function formatDate(ms: number): string {
  const d = new Date(ms);
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
}

/** "just now", "5 min ago", "3 h ago", "yesterday", "4 days ago", else a date. */
export function formatAgo(ms: number, now: number): string {
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return "just now";
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h} h ago`;
  const days = Math.floor(h / 24);
  if (days === 1) return "yesterday";
  if (days < 7) return `${days} days ago`;
  return formatDate(ms);
}

/** Month-to-date Databento spend (`GET /api/v1/admin/databento`), e.g. "$2.41 of $10.00 · 12 requests". */
export function databentoSpend(u: {
  enabled: boolean;
  budget_usd: number;
  spent_usd: number;
  requests: number;
}): string {
  if (!u.enabled) return "Not configured";
  const usd = (v: number) => `$${v.toFixed(2)}`;
  const n = u.requests === 1 ? "1 request" : `${u.requests} requests`;
  return `${usd(u.spent_usd)} of ${usd(u.budget_usd)} · ${n}`;
}

/**
 * Providers the user gives keys to, and those that work without. Keys that do
 * nothing yet (Binance, Coinbase) are offered only to remove or replace.
 */
export function splitProviders(list: readonly ProviderEntry[]): {
  keyed: ProviderEntry[];
  keyless: ProviderEntry[];
} {
  const keyed = (p: ProviderEntry) =>
    p.accepts_keys && (p.requires_keys || !!p.credentials);
  return {
    keyed: list.filter(keyed),
    keyless: list.filter((p) => !keyed(p) && p.available),
  };
}

/** What a provider is for, in a few words. */
export function providerHint(p: ProviderEntry): string {
  if (p.purpose === "earnings") return "Company earnings in the calendar";
  if (p.id === "ALPACA") return "US stocks and ETFs, live; without a key Yahoo is used";
  return p.requires_keys ? "Market data" : "Works without a key";
}
