// The symbols picked last in the symbol search, as they are stored: on this device, per
// user (provisional, docs/roadmap.md). Pure; `store.ts` reads and writes them.
//
//   candela.recent-symbols.v1.<userId>[@<server>]
//   { version: 1, symbols: Row[] }, newest first
//
// Names are stored too, so the list shows before any answer of the server. A value written
// by a newer version is neither used nor overwritten.
import { scopedKey } from "../api/serverUrl";
import type { Popular, Row } from "./suggest";

const VERSION = 1;
export const MAX_RECENTS = 12;

export const recentsKey = (userId: string, server: string): string =>
  scopedKey(`candela.recent-symbols.v1.${userId}`, server);

/** The popular symbols as last read: the same for every user of a server. */
export const popularKey = (server: string): string =>
  scopedKey("candela.popular-symbols.v1", server);

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

/** The stored entries, unchecked; undefined when a newer version wrote them. */
function parse(text: string | null): unknown[] | undefined {
  let v: unknown;
  try {
    v = JSON.parse(text ?? "null");
  } catch {
    // Broken: starts again.
  }
  if (!isObj(v)) return [];
  if (typeof v.version === "number" && v.version > VERSION) return undefined;
  return Array.isArray(v.symbols) ? v.symbols : [];
}

function readRow(v: unknown): Row | undefined {
  if (!isObj(v)) return undefined;
  const { symbol, name, kind, exchange } = v;
  if (typeof symbol !== "string" || !/^[^:\s]+:\S+$/.test(symbol)) return undefined;
  const text = (x: unknown) => (typeof x === "string" ? x : "");
  return { symbol, name: text(name), kind: text(kind), exchange: text(exchange) };
}

const unique = <T extends Row>(rows: T[]): T[] => {
  const seen = new Set<string>();
  return rows.filter((r) => !seen.has(r.symbol) && seen.add(r.symbol));
};

/** What is stored, checked. */
export const readRecents = (text: string | null): Row[] =>
  unique((parse(text) ?? []).flatMap((v) => readRow(v) ?? [])).slice(0, MAX_RECENTS);

// Pass what is stored now, not an older copy: another tab may have changed it.

const write = (text: string | null, change: (rows: Row[]) => Row[]): string | null =>
  parse(text) === undefined
    ? text
    : JSON.stringify({
        version: VERSION,
        symbols: change(readRecents(text)).slice(0, MAX_RECENTS),
      });

/** The stored text with `row` as the newest. */
export const withRecent = (text: string | null, row: Row): string | null =>
  write(text, (rows) => [
    { symbol: row.symbol, name: row.name, kind: row.kind, exchange: row.exchange },
    ...rows.filter((r) => r.symbol !== row.symbol),
  ]);

export const withoutRecent = (text: string | null, symbol: string): string | null =>
  write(text, (rows) => rows.filter((r) => r.symbol !== symbol));

export const withoutRecents = (text: string | null): string | null =>
  write(text, () => []);

/** The stored popular symbols, checked. */
export const readPopular = (text: string | null): Popular[] =>
  unique(
    (parse(text) ?? []).flatMap((v) => {
      const row = readRow(v);
      if (!row || !isObj(v) || typeof v.code !== "string") return [];
      const keywords = Array.isArray(v.keywords) ? v.keywords : [];
      return [
        {
          ...row,
          code: v.code,
          keywords: keywords.filter((k): k is string => typeof k === "string"),
        },
      ];
    }),
  );

export const popularText = (symbols: readonly Popular[]): string =>
  JSON.stringify({ version: VERSION, symbols });
