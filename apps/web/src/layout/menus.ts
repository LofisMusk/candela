// What the desktop right-click menus offer. Pure: the state goes in, the actions are
// callbacks, so the lists are tested without a chart (menus.test.ts).
import { HAS_TEXT } from "../drawings/tools";
import type { DrawingJson } from "../drawings/types";
import {
  canMoveItem,
  canMoveSection,
  isSection,
  sectionOf,
  sections,
  type WatchItem,
} from "../state/watchlist";
import { menuEntries, type MenuEntry, type MenuItem } from "../ui/menu";

export interface ChartMenuState {
  ticker: string;
  /** The price under the pointer as shown on the scale; undefined off the price pane. */
  price?: string;
  /** The price a new alert starts at: under the pointer, else the last one. */
  alertPrice?: string;
  inWatchlist: boolean;
  /** Indicators on the chart, volume included. */
  indicators: number;
  drawings: number;
}

export interface ChartMenuActions {
  addAlert: () => void;
  trade: (side: "buy" | "sell") => void;
  copyPrice: () => void;
  addToWatchlist: () => void;
  goToDate: () => void;
  resetView: () => void;
  openIndicators: () => void;
  openObjects: () => void;
  removeIndicators: () => void;
  removeDrawings: () => void;
}

/** Right click on an empty part of a chart pane or on the time axis. */
export function chartMenu(s: ChartMenuState, a: ChartMenuActions): MenuEntry[] {
  const at = s.alertPrice === undefined ? "" : ` at ${s.alertPrice}`;
  return menuEntries([
    {
      label: `Add alert on ${s.ticker}${at}…`,
      icon: "bell-plus",
      keys: "Alt+A",
      run: a.addAlert,
    },
    {
      label: `Buy ${s.ticker}…`,
      icon: "buy",
      keys: "Shift+B",
      run: () => a.trade("buy"),
    },
    {
      label: `Sell ${s.ticker}…`,
      icon: "sell",
      keys: "Shift+S",
      run: () => a.trade("sell"),
    },
    "separator",
    s.price !== undefined && {
      label: `Copy price ${s.price}`,
      icon: "copy",
      run: a.copyPrice,
    },
    !s.inWatchlist && {
      label: `Add ${s.ticker} to watchlist`,
      icon: "plus",
      run: a.addToWatchlist,
    },
    "separator",
    { label: "Go to date…", icon: "cal-search", keys: "Alt+G", run: a.goToDate },
    { label: "Reset chart view", icon: "reset", keys: "Alt+R", run: a.resetView },
    { label: "Indicators…", icon: "fx", keys: "/", run: a.openIndicators },
    { label: "Objects on the chart", icon: "layers", run: a.openObjects },
    "separator",
    s.indicators > 0 && {
      label: `Remove all indicators (${s.indicators})…`,
      icon: "trash",
      danger: true,
      run: a.removeIndicators,
    },
    s.drawings > 0 && {
      label: `Remove all drawings (${s.drawings})…`,
      icon: "trash",
      danger: true,
      run: a.removeDrawings,
    },
  ]);
}

export interface DrawingMenuActions {
  editText: () => void;
  patch: (patch: { locked: boolean } | { visible: boolean }) => void;
  openObjects: () => void;
  remove: () => void;
}

/**
 * Right click on a drawing. A locked one is not edited or removed, as with the Delete
 * key; `allLocked` is the toolbar's "Lock all drawings".
 */
export function drawingMenu(
  d: Pick<DrawingJson, "kind" | "locked">,
  allLocked: boolean,
  a: DrawingMenuActions,
): MenuEntry[] {
  const disabled = d.locked || allLocked;
  return menuEntries([
    HAS_TEXT.has(d.kind) && {
      label: "Edit text…",
      icon: "edit",
      disabled,
      run: a.editText,
    },
    {
      label: d.locked ? "Unlock" : "Lock",
      icon: d.locked ? "unlock" : "lock",
      run: () => a.patch({ locked: !d.locked }),
    },
    { label: "Hide", icon: "eye-off", run: () => a.patch({ visible: false }) },
    "separator",
    { label: "Objects on the chart", icon: "layers", run: a.openObjects },
    "separator",
    {
      label: "Remove",
      icon: "trash",
      keys: "Del",
      danger: true,
      disabled,
      run: a.remove,
    },
  ]);
}

export interface WatchMenuActions {
  open: () => void;
  addAlert: () => void;
  trade: (side: "buy" | "sell") => void;
  copySymbol: () => void;
  move: (by: -1 | 1) => void;
  addSection: () => void;
  rename: () => void;
  remove: () => void;
}

/** Right click on the watchlist entry at `i`: a symbol row or a section header. */
export function watchMenu(
  list: readonly WatchItem[],
  i: number,
  a: WatchMenuActions,
): MenuEntry[] {
  const section = isSection(list[i] ?? "");
  const canMove = section ? canMoveSection : canMoveItem;
  const move = (by: -1 | 1): MenuEntry => ({
    label: `Move ${section ? "section " : ""}${by < 0 ? "up" : "down"}`,
    icon: by < 0 ? "up" : "down",
    disabled: !canMove(list, i, by),
    run: () => a.move(by),
  });
  if (section)
    return menuEntries([
      { label: "Rename section…", icon: "edit", run: a.rename },
      move(-1),
      move(1),
      "separator",
      {
        label: "Remove section, keep symbols",
        icon: "trash",
        danger: true,
        run: a.remove,
      },
    ]);
  return menuEntries([
    { label: "Open chart", icon: "chart", run: a.open },
    { label: "Add alert…", icon: "bell-plus", run: a.addAlert },
    { label: "Buy…", icon: "buy", run: () => a.trade("buy") },
    { label: "Sell…", icon: "sell", run: () => a.trade("sell") },
    { label: "Copy symbol", icon: "copy", run: a.copySymbol },
    "separator",
    move(-1),
    move(1),
    { label: "Add section above", icon: "section-add", run: a.addSection },
    "separator",
    { label: "Remove from watchlist", icon: "trash", danger: true, run: a.remove },
  ]);
}

export interface WatchSheetActions {
  move: (by: -1 | 1) => void;
  /** Index of the section's header; -1 = above all sections. */
  moveTo: (header: number) => void;
  addSection: () => void;
  rename: () => void;
  remove: () => void;
}

/**
 * The phone watchlist's edit sheet for the entry at `i`. The sheet stays open for
 * `steps`, so one can tap "Move up" several times.
 */
export function watchSheet(
  list: readonly WatchItem[],
  i: number,
  a: WatchSheetActions,
): { steps: MenuItem[]; to: MenuItem[]; rest: MenuItem[] } {
  const section = isSection(list[i] ?? "");
  const canMove = section ? canMoveSection : canMoveItem;
  const step = (by: -1 | 1): MenuItem => ({
    label: by < 0 ? "Move up" : "Move down",
    icon: by < 0 ? "up" : "down",
    disabled: !canMove(list, i, by),
    run: () => a.move(by),
  });
  const steps = [step(-1), step(1)];
  if (section)
    return {
      steps,
      to: [],
      rest: [
        { label: "Rename section", icon: "edit", run: a.rename },
        {
          label: "Remove section, keep symbols",
          icon: "trash",
          danger: true,
          run: a.remove,
        },
      ],
    };
  const own = sectionOf(list, i);
  const targets = sections(list);
  if (targets.length) targets.unshift({ index: -1, title: "No section" });
  return {
    steps,
    to: targets
      .filter((t) => t.index !== own)
      .map((t) => ({ label: t.title, icon: "move-into", run: () => a.moveTo(t.index) })),
    rest: [
      { label: "Add section above", icon: "section-add", run: a.addSection },
      { label: "Remove from watchlist", icon: "trash", danger: true, run: a.remove },
    ],
  };
}

export interface CompareMenuActions {
  show: (visible: boolean) => void;
  settings: () => void;
  openChart: () => void;
  remove: () => void;
}

/** Right click on a compared symbol's status line. */
export function compareMenu(visible: boolean, a: CompareMenuActions): MenuEntry[] {
  return [
    {
      label: visible ? "Hide" : "Show",
      icon: visible ? "eye-off" : "eye",
      run: () => a.show(!visible),
    },
    { label: "Colour and scale…", icon: "gear", run: a.settings },
    { label: "Open its chart", icon: "chart", run: a.openChart },
    "separator",
    { label: "Remove", icon: "trash", danger: true, run: a.remove },
  ];
}
