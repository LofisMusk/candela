// The watchlist as a flat list of symbols and `###` section headers, and the edits
// the menus make to it. Positions are indexes in that list, since two sections may
// share a name. Pure, so it is easy to test; workspace.ts holds the live list.
import { splitSymbol } from "../market/format";

/** Watchlist entries: symbols, or section headers starting with `###`. */
export type WatchItem = string;
export const isSection = (item: WatchItem) => item.startsWith("###");
export const sectionTitle = (item: WatchItem) => item.slice(3);

type List = readonly WatchItem[];

/** End (exclusive) of the section whose header is at `i`. */
function sectionEnd(list: List, i: number): number {
  const next = list.findIndex((item, j) => j > i && isSection(item));
  return next < 0 ? list.length : next;
}

/** Whether `moveItem` would change anything. */
export const canMoveItem = (list: List, i: number, by: -1 | 1) =>
  i + by >= 0 && i + by < list.length;

/** Swaps a symbol with its neighbour; passing a header moves it to the other section. */
export function moveItem(list: List, i: number, by: -1 | 1): WatchItem[] {
  const out = [...list];
  if (canMoveItem(list, i, by)) [out[i], out[i + by]] = [out[i + by]!, out[i]!];
  return out;
}

/** Index of the header a section would swap with; -1 when it cannot move that way. */
function neighbourSection(list: List, i: number, by: -1 | 1): number {
  if (by === 1) {
    const end = sectionEnd(list, i);
    return end < list.length ? end : -1;
  }
  // Symbols before the first header belong to no section and stay on top.
  for (let j = i - 1; j >= 0; j--) if (isSection(list[j]!)) return j;
  return -1;
}

export const canMoveSection = (list: List, i: number, by: -1 | 1) =>
  neighbourSection(list, i, by) >= 0;

/** Moves a section with its symbols past the section above or below it. */
export function moveSection(list: List, i: number, by: -1 | 1): WatchItem[] {
  const other = neighbourSection(list, i, by);
  if (other < 0) return [...list];
  const [first, second] = by === 1 ? [i, other] : [other, i];
  const end = sectionEnd(list, second);
  return [
    ...list.slice(0, first),
    ...list.slice(second, end),
    ...list.slice(first, second),
    ...list.slice(end),
  ];
}

/** Moves the symbol or section at `i` one step and says where it is now. */
export function moveEntry(
  list: List,
  i: number,
  by: -1 | 1,
): { list: WatchItem[]; index: number } {
  if (!isSection(list[i]!))
    return { list: moveItem(list, i, by), index: canMoveItem(list, i, by) ? i + by : i };
  const other = neighbourSection(list, i, by);
  const index = other < 0 ? i : by === -1 ? other : i + sectionEnd(list, other) - other;
  return { list: moveSection(list, i, by), index };
}

/** The sections by the index of their header. */
export const sections = (list: List): { index: number; title: string }[] =>
  list.flatMap((item, index) =>
    isSection(item) ? [{ index, title: sectionTitle(item) }] : [],
  );

/** Index of the header the symbol at `i` is under; -1 above the first section. */
export function sectionOf(list: List, i: number): number {
  for (let j = i; j >= 0; j--) if (isSection(list[j]!)) return j;
  return -1;
}

/** Moves the symbol at `i` to the end of a section (its header's index; -1 = the top). */
export function moveToSection(list: List, i: number, header: number): WatchItem[] {
  const item = list[i]!;
  if (isSection(item) || sectionOf(list, i) === header) return [...list];
  const end = sectionEnd(list, header);
  const out = [...list.slice(0, end), item, ...list.slice(end)];
  out.splice(i < end ? i : i + 1, 1);
  return out;
}

/** How many entries move with the one at `i`: a section takes its symbols along. */
export const blockSize = (list: List, i: number): number =>
  isSection(list[i]!) ? sectionEnd(list, i) - i : 1;

/**
 * Where the entry at `i` can be dropped. A gap is the index of the entry below it, and
 * `list.length` is the one at the end. A symbol fits everywhere; a section only between
 * sections, or it would take over the symbols that follow.
 */
export function dropGaps(list: List, i: number): number[] {
  const all = Array.from({ length: list.length + 1 }, (_, gap) => gap);
  if (!isSection(list[i]!)) return all;
  return all.filter((gap) => gap === list.length || isSection(list[gap]!));
}

/** Whether dropping the entry at `i` into `gap` leaves it where it is. */
export const staysPut = (list: List, i: number, gap: number): boolean =>
  gap >= i && gap <= i + blockSize(list, i);

/** Moves the entry at `i`, a section with its symbols, into `gap` (see `dropGaps`). */
export function moveToGap(list: List, i: number, gap: number): WatchItem[] {
  if (staysPut(list, i, gap)) return [...list];
  const end = i + blockSize(list, i);
  const block = list.slice(i, end);
  return gap < i
    ? [...list.slice(0, gap), ...block, ...list.slice(gap, i), ...list.slice(end)]
    : [...list.slice(0, i), ...list.slice(end, gap), ...block, ...list.slice(gap)];
}

/**
 * Where the entry at `i` of `before` is in `after`; -1 when it is gone. Of several equal
 * entries (sections may share a name) it is the one with as many of them above it.
 */
export function findAgain(before: List, i: number, after: List): number {
  const item = before[i];
  let above = before.slice(0, i).filter((other) => other === item).length;
  return after.findIndex((other) => other === item && above-- === 0);
}

/** Puts a header above the entry at `i`; what follows, up to the next header, joins it. */
export const addSection = (list: List, i: number, title: string): WatchItem[] => [
  ...list.slice(0, i),
  `###${title}`,
  ...list.slice(i),
];

/** Renames the section at `i`; an empty name keeps the old one. */
export function renameSection(list: List, i: number, title: string): WatchItem[] {
  const name = title.trim();
  return list.map((item, j) =>
    j === i && name && isSection(item) ? `###${name}` : item,
  );
}

/** Removes one entry. Without its header, a section's symbols join the section above. */
export const removeAt = (list: List, i: number): WatchItem[] =>
  list.filter((_, j) => j !== i);

/** Tickers listed more than once ("AAPL" from two sources): their rows name the source. */
export function sharedTickers(list: List): Set<string> {
  const seen = new Set<string>();
  const shared = new Set<string>();
  for (const item of list) {
    if (isSection(item)) continue;
    const { ticker } = splitSymbol(item);
    if (seen.has(ticker)) shared.add(ticker);
    seen.add(ticker);
  }
  return shared;
}
