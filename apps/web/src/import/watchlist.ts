// Putting the entries of a watchlist file into the user's watchlist, a flat list
// of symbols and `###` headers (state/watchlist.ts). Pure, tested in
// watchlist.test.ts.
import { isSection, sectionTitle, type WatchItem } from "../state/watchlist";

/** What counts of an entry of the file (`WatchlistImport`). */
type Entry = { type: "section"; title: string } | { type: "symbol"; symbol: string };

/** The file as watchlist items. */
export const toItems = (entries: readonly Entry[]): WatchItem[] =>
  entries.map((e) => (e.type === "section" ? `###${e.title}` : e.symbol));

/** The file's symbols that `current` does not have. */
export const newSymbols = (
  current: readonly WatchItem[],
  entries: readonly Entry[],
): string[] => {
  const have = new Set(current);
  return toItems(entries).filter((i) => !isSection(i) && !have.has(i));
};

/**
 * Adds the file's symbols that the list does not have yet. Symbols without a
 * section join the ones on top, a section with a known name grows, new sections
 * go to the end; sections with nothing new are left out. Adding the same file
 * again therefore changes nothing.
 */
export function addEntries(
  current: readonly WatchItem[],
  entries: readonly Entry[],
): WatchItem[] {
  const out = [...current];
  const have = new Set(current);
  let title: string | undefined;
  for (const e of entries) {
    if (e.type === "section") {
      title = e.title;
      continue;
    }
    if (have.has(e.symbol)) continue;
    have.add(e.symbol);
    let header = -1;
    if (title !== undefined) {
      header = out.findIndex((i) => isSection(i) && sectionTitle(i).trim() === title);
      if (header < 0) header = out.push(`###${title}`) - 1;
    }
    const next = out.findIndex((i, j) => j > header && isSection(i));
    out.splice(next < 0 ? out.length : next, 0, e.symbol);
  }
  return out;
}
