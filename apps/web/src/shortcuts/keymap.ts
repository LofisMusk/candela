// Every keyboard shortcut of the web app, once. The shells match key presses against
// `isShortcut`, button titles come from `withKeys` and the Help panel lists `helpGroups`,
// so none of them can disagree. The chart's own keys live in `candela-chart`
// (keymap.rs); a test compares this list with that file. Documented in
// docs/keybindings.md, in whose notation the keys are written.
import { TOOL_GROUPS, shortcutLabel, toolsOf } from "../drawings/tools";
import { matchesKeys } from "../ui/menu";

const nav = globalThis.navigator as Navigator | undefined;
/** `Mod` is Cmd on Apple platforms and Ctrl elsewhere. */
export const isApple =
  /Mac|iPhone|iPad/.test(nav?.platform ?? "") || /Mac OS X/.test(nav?.userAgent ?? "");

export interface Shortcut {
  label: string;
  /** The first one is shown on buttons. */
  keys: readonly string[];
  /** Where Apple platforms differ. */
  apple?: readonly string[];
}

/** Handled by the shells. */
const SHELL = {
  indicators: { label: "Indicators", keys: ["/"] },
  goToDate: { label: "Go to date", keys: ["Alt+G"] },
  alert: { label: "Create alert", keys: ["Alt+A"] },
  screenshot: { label: "Screenshot", keys: ["Alt+S"] },
  fullscreen: { label: "Fullscreen chart", keys: ["Shift+F"] },
  undo: { label: "Undo", keys: ["Mod+Z"] },
  // Cmd+Y opens the history in browsers on macOS.
  redo: { label: "Redo", keys: ["Mod+Y", "Mod+Shift+Z"], apple: ["Mod+Shift+Z"] },
  pineEditor: { label: "Show or hide the Pine editor", keys: ["Mod+E"] },
  buy: { label: "Order ticket: buy", keys: ["Shift+B"] },
  sell: { label: "Order ticket: sell", keys: ["Shift+S"] },
  replayNext: { label: "Bar replay: next bar", keys: ["Shift+→"] },
  replayPlay: { label: "Bar replay: play or pause", keys: ["Shift+↓"] },
} satisfies Record<string, Shortcut>;

export type ShortcutId = keyof typeof SHELL;

/** Handled by the chart; `action` is the name in keymap.rs. */
export const CHART_KEYS: readonly (Shortcut & { action: string })[] = [
  { action: "ScrollLeft", label: "Scroll to older bars", keys: ["←"] },
  { action: "ScrollRight", label: "Scroll to newer bars", keys: ["→"] },
  { action: "ScrollToLatest", label: "Scroll to the latest bar", keys: ["Alt+Shift+→"] },
  { action: "ZoomIn", label: "Zoom in", keys: ["Mod+↑"] },
  { action: "ZoomOut", label: "Zoom out", keys: ["Mod+↓"] },
  { action: "ResetView", label: "Reset chart view", keys: ["Alt+R"] },
  { action: "ToggleLog", label: "Logarithmic scale", keys: ["Alt+L"] },
  { action: "TogglePercent", label: "Percent scale", keys: ["Alt+P"] },
  { action: "ToggleInvert", label: "Invert scale", keys: ["Alt+I"] },
  { action: "DeleteDrawing", label: "Remove the selected drawing", keys: ["Del"] },
  { action: "ToggleDrawingsHidden", label: "Hide all drawings", keys: ["Mod+Alt+H"] },
  { action: "Cancel", label: "Cancel the tool or selection", keys: ["Esc"] },
];

const keysOf = (s: Shortcut, apple: boolean) => (apple && s.apple) || s.keys;

/** Whether the key press is the shortcut `id`. */
export const isShortcut = (
  id: ShortcutId,
  e: Parameters<typeof matchesKeys>[1],
  apple = isApple,
): boolean => keysOf(SHELL[id], apple).some((keys) => matchesKeys(keys, e, apple));

/** "Go to date (Alt+G)", as the platform writes it. */
export const withKeys = (label: string, ...ids: ShortcutId[]): string =>
  `${label} (${ids
    .map((id) => shortcutLabel(keysOf(SHELL[id], isApple)[0]!, isApple))
    .join(" / ")})`;

export interface HelpRow {
  label: string;
  /** Alternatives, ready to show. */
  keys: string[];
}
export interface HelpGroup {
  title: string;
  note?: string;
  rows: HelpRow[];
}

/** The list on the Help panel. */
export function helpGroups(apple = isApple): HelpGroup[] {
  const row = (s: Shortcut): HelpRow => ({
    label: s.label,
    keys: keysOf(s, apple).map((k) => shortcutLabel(k, apple)),
  });
  const shell = (...ids: ShortcutId[]) => ids.map((id) => row(SHELL[id]));
  const chart = (...actions: string[]) =>
    CHART_KEYS.filter((s) => actions.includes(s.action)).map(row);
  const tools = TOOL_GROUPS.flatMap(toolsOf).flatMap((t) =>
    t.shortcut ? [row({ label: t.label, keys: [t.shortcut] })] : [],
  );
  const drawing = ["DeleteDrawing", "ToggleDrawingsHidden", "Cancel"];
  return [
    {
      title: "Chart",
      rows: [
        { label: "Symbol search", keys: ["any letter"] },
        { label: "Change interval", keys: ["a number, then Enter"] },
        { label: "Next chart of the layout", keys: ["Tab"] },
        ...shell("indicators", "goToDate", "undo", "redo", "screenshot", "fullscreen"),
        ...chart("ResetView", "ToggleLog", "TogglePercent", "ToggleInvert"),
      ],
    },
    {
      title: "Moving around",
      note: "After a click on the chart.",
      rows: chart("ScrollLeft", "ScrollRight", "ScrollToLatest", "ZoomIn", "ZoomOut"),
    },
    { title: "Drawing", rows: [...tools, ...chart(...drawing)] },
    {
      title: "Trading and alerts",
      rows: shell("alert", "buy", "sell", "replayNext", "replayPlay"),
    },
    {
      title: "Pine editor",
      rows: [
        ...shell("pineEditor"),
        // CodeMirror's names for these are in PineEditor.tsx.
        row({ label: "Add to chart or update", keys: ["Mod+Enter"] }),
        row({ label: "Save script", keys: ["Mod+S"] }),
        row({ label: "Toggle comment", keys: ["Mod+/"] }),
        row({ label: "Find and replace", keys: ["Mod+F"] }),
      ],
    },
  ];
}

interface Target {
  tagName?: string;
  type?: string;
  isContentEditable?: boolean;
  closest?: (selector: string) => unknown;
}

const NOT_TEXT = /^(button|checkbox|color|file|radio|range|reset|submit)$/;

/** Whether undo in `target` is the field's or the Pine editor's own, not the chart's. */
export function hasOwnUndo(target: Target | null): boolean {
  if (!target) return false;
  if (target.isContentEditable || target.closest?.(".pe")) return true;
  if (target.tagName === "TEXTAREA") return true;
  return target.tagName === "INPUT" && !NOT_TEXT.test(target.type ?? "text");
}
