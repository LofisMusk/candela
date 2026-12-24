// What the symbol search shows without asking the server: recent and popular symbols, how
// a query finds them, and which row is highlighted when the server's answer joins them.
// Pure; `store.ts` holds the lists, `ui/SymbolSearch.tsx` shows the rows.
import { splitSymbol, symbolSource } from "../market/format";

/** A row of the symbol search. */
export interface Row {
  symbol: string;
  name: string;
  kind: string;
  exchange: string;
  /** Popular symbols only: what people type for it in full (`NQ`, `BTC`). */
  code?: string;
  /** Popular symbols only: words that find it and are not in its name, in capitals. */
  keywords?: readonly string[];
}

/** A popular symbol (`GET /symbols/popular`). */
export type Popular = Required<Row>;

/** Suggestions while typing: the server's first row stays in view on a phone. */
export const MAX_SUGGESTED = 6;
/** Rows an empty field shows, unless there are more recent symbols. */
const EMPTY_ROWS = 12;
/** With more recent symbols than this, popular ones are not needed. */
const FEW_RECENTS = 6;

/** Words of names that say nothing about the symbol: "C" is not every Corporation. */
const NOISE = new Set(
  (
    "FUTURES MINI E ETF TRUST FUND SHARES INC CORP CORPORATION COMPANY CO LTD LIMITED PLC " +
    "HOLDING HOLDINGS GROUP INCORPORATED THE AND CLASS"
  ).split(" "),
);

export const normalizeQuery = (query: string): string => query.trim().toUpperCase();

/** `"McDonald's (US)"` → `"MCDONALDS US"`. */
const words = (text: string): string =>
  text
    .toUpperCase()
    .replace(/['’]/g, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();

/** What a symbol is called when it is typed in full, like the server decides it. */
const codeOf = (symbol: string): string => {
  const { ticker } = splitSymbol(symbol);
  return ticker.endsWith("1!") ? ticker.slice(0, -2) : ticker;
};

/** `query` is this symbol's ticker or code in full. */
export function isExact(row: Row, query: string): boolean {
  const q = normalizeQuery(query);
  return (
    q !== "" &&
    (q === row.symbol ||
      q === splitSymbol(row.symbol).ticker.toUpperCase() ||
      q === (row.code ?? codeOf(row.symbol)).toUpperCase())
  );
}

/** 0 exact, 1 start of the ticker or code, 2 start of a word of the name; else undefined. */
function matchOf(row: Row, q: string): 0 | 1 | 2 | undefined {
  if (isExact(row, q)) return 0;
  const ticker = splitSymbol(row.symbol).ticker.toUpperCase();
  if (
    ticker.startsWith(q) ||
    row.code?.startsWith(q) ||
    (q.includes(":") && row.symbol.startsWith(q))
  )
    return 1;
  const phrase = words(q);
  if (phrase === "") return undefined;
  let name = words(row.name);
  if (!phrase.includes(" "))
    name = name
      .split(" ")
      .filter((w) => !NOISE.has(w))
      .join(" ");
  const texts = [name, ...(row.keywords ?? []).map(words)];
  return texts.some((t) => ` ${t}`.includes(` ${phrase}`)) ? 2 : undefined;
}

/** Recent symbols with the codes and words of the popular ones among them. */
export function withCodes(recents: readonly Row[], popular: readonly Popular[]): Row[] {
  const known = new Map(popular.map((p) => [p.symbol, p]));
  return recents.map((r) => {
    const p = known.get(r.symbol);
    return p ? { ...r, code: p.code, keywords: p.keywords } : r;
  });
}

const without = (rows: readonly Row[], shown: readonly Row[]): Row[] => {
  const symbols = new Set(shown.map((r) => r.symbol));
  return rows.filter((r) => !symbols.has(r.symbol));
};

/**
 * The known symbols that match, best first: typed in full, then recent ones (newest
 * first), then popular ones by ticker, then by name.
 */
export function suggest(
  query: string,
  recents: readonly Row[],
  popular: readonly Row[],
): Row[] {
  const q = normalizeQuery(query);
  if (q === "") return [];
  const rank = (row: Row, recent: boolean) => {
    const match = matchOf(row, q);
    if (match === undefined) return [];
    return [{ row, order: match === 0 ? 0 : recent ? 1 : 1 + match }];
  };
  return (
    [
      ...recents.flatMap((r) => rank(r, true)),
      ...without(popular, recents).flatMap((r) => rank(r, false)),
    ]
      // Stable: keeps the order of the lists.
      .sort((a, b) => a.order - b.order)
      .slice(0, MAX_SUGGESTED)
      .map((f) => f.row)
  );
}

/** What an empty field shows. */
export function emptyLists(
  recents: readonly Row[],
  popular: readonly Row[],
): { recents: readonly Row[]; popular: readonly Row[] } {
  return {
    recents,
    popular:
      recents.length > FEW_RECENTS
        ? []
        : without(popular, recents).slice(0, EMPTY_ROWS - recents.length),
  };
}

/** The server's results under the suggestions, without those already shown. */
export function restOf<T extends Row>(
  suggested: readonly Row[],
  results: readonly T[],
): { merged: T[]; bySource: T[] } {
  const shown = new Set(suggested.map((r) => r.symbol));
  const rest = results.filter((r) => !shown.has(r.symbol) && shown.add(r.symbol));
  // Symbols of one market first, then the providers' own (the server's order).
  const i = rest.findIndex((r) => symbolSource(r.symbol) !== undefined);
  return i < 0
    ? { merged: rest, bySource: [] }
    : { merged: rest.slice(0, i), bySource: rest.slice(i) };
}

/**
 * The highlighted symbol, which Enter picks. A highlight never moves by itself. A symbol
 * typed in full gets it at once; anything else only when `settled`: the server has
 * answered (or does not), since it may know a ticker spelled exactly like the query
 * ("MET" is MetLife, not the start of META).
 */
export function highlight(
  current: string | undefined,
  query: string,
  rows: readonly Row[],
  settled: boolean,
): string | undefined {
  if (current !== undefined && rows.some((r) => r.symbol === current)) return current;
  const exact = rows.find((r) => isExact(r, query));
  return (exact ?? (settled ? rows[0] : undefined))?.symbol;
}
