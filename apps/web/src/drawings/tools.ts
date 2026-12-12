// Toolbar groups and labels for the drawing tools (docs/design.md: groups open
// flyouts with the last-used tool remembered; shortcuts from docs/keybindings.md).
import type { IconName } from "../ui/Icon";
import type { DrawingKind, DrawingTool, LineStyle } from "./types";

export interface ToolInfo {
  tool: DrawingTool;
  label: string;
  icon: IconName;
  /** Shown in the flyout; `Mod`/`Alt` are spelled per platform by `shortcutLabel`. */
  shortcut?: string;
}

export interface ToolGroup {
  id: string;
  label: string;
  tools: ToolInfo[];
}

export const TOOL_GROUPS: ToolGroup[] = [
  {
    id: "lines",
    label: "Lines",
    tools: [
      { tool: "trend_line", label: "Trend line", icon: "trend", shortcut: "Alt+T" },
      { tool: "ray", label: "Ray", icon: "ray" },
      { tool: "extended_line", label: "Extended line", icon: "extline" },
      {
        tool: "horizontal_line",
        label: "Horizontal line",
        icon: "hline",
        shortcut: "Alt+H",
      },
      {
        tool: "horizontal_ray",
        label: "Horizontal ray",
        icon: "hray",
        shortcut: "Alt+J",
      },
      { tool: "vertical_line", label: "Vertical line", icon: "vline", shortcut: "Alt+V" },
    ],
  },
  {
    id: "fib",
    label: "Fibonacci",
    tools: [
      {
        tool: "fib_retracement",
        label: "Fib retracement",
        icon: "fib",
        shortcut: "Alt+F",
      },
    ],
  },
  {
    id: "shapes",
    label: "Shapes",
    tools: [
      { tool: "rectangle", label: "Rectangle", icon: "rect", shortcut: "Alt+Shift+R" },
    ],
  },
  {
    id: "text",
    label: "Text",
    tools: [{ tool: "text", label: "Text", icon: "text" }],
  },
  {
    id: "measure",
    label: "Measure",
    tools: [
      { tool: "measure", label: "Measure", icon: "ruler", shortcut: "Shift+click" },
    ],
  },
];

export const ALL_TOOLS: ToolInfo[] = TOOL_GROUPS.flatMap((g) => g.tools);

export const toolInfo = (tool: DrawingTool): ToolInfo | undefined =>
  ALL_TOOLS.find((t) => t.tool === tool);

export const groupOf = (tool: DrawingTool): ToolGroup | undefined =>
  TOOL_GROUPS.find((g) => g.tools.some((t) => t.tool === tool));

/** `Alt+T` → `⌥T` on Apple platforms. */
export function shortcutLabel(shortcut: string, apple: boolean): string {
  if (!apple) return shortcut.replace("Mod", "Ctrl");
  return shortcut
    .replace("Mod+", "⌘")
    .replace("Alt+", "⌥")
    .replace("Shift+click", "⇧ click")
    .replace("Shift+", "⇧");
}

/** Colours offered in the style bar (`null` = theme accent, follows the theme). */
export const DRAWING_COLORS: (string | null)[] = [
  null,
  "#F23645FF",
  "#FF9800FF",
  "#FFEB3BFF",
  "#089981FF",
  "#00BCD4FF",
  "#2962FFFF",
  "#9C27B0FF",
  "#E91E63FF",
  "#787B86FF",
  "#D1D4DCFF",
  "#131722FF",
];

export const LINE_WIDTHS = [1, 2, 3, 4];
export const LINE_STYLES: LineStyle[] = ["solid", "dashed", "dotted"];
export const FONT_SIZES = [10, 12, 14, 18, 24, 32];

/** Kinds that draw a line (width and line style apply). */
export const hasLine = (kind: DrawingKind) => kind !== "text";
/** Kinds with extend left/right. */
export const canExtend = (kind: DrawingKind) =>
  kind === "trend_line" || kind === "fib_retracement" || kind === "rectangle";
