// Toolbar groups and labels for the drawing tools (docs/design.md: groups open
// flyouts with the last-used tool remembered; shortcuts from docs/keybindings.md).
import type { IconName } from "../ui/Icon";
import type {
  DrawingJson,
  DrawingKind,
  DrawingProgress,
  DrawingTool,
  LineStyle,
} from "./types";

export interface ToolInfo {
  tool: DrawingTool;
  label: string;
  icon: IconName;
  /** Shown in the flyout; `Mod`/`Alt` are spelled per platform by `shortcutLabel`. */
  shortcut?: string;
}

/** Tools under one heading of a flyout. */
export interface ToolSection {
  label: string;
  tools: ToolInfo[];
}

/** One toolbar button with its flyout. */
export interface ToolGroup {
  id: string;
  label: string;
  sections: ToolSection[];
}

export const TOOL_GROUPS: ToolGroup[] = [
  {
    id: "lines",
    label: "Lines",
    sections: [
      {
        label: "Lines",
        tools: [
          { tool: "trend_line", label: "Trend line", icon: "trend", shortcut: "Alt+T" },
          { tool: "ray", label: "Ray", icon: "ray" },
          { tool: "info_line", label: "Info line", icon: "d-info" },
          { tool: "extended_line", label: "Extended line", icon: "extline" },
          { tool: "trend_angle", label: "Trend angle", icon: "d-angle" },
          { tool: "arrow_line", label: "Arrow", icon: "d-arrow" },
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
          {
            tool: "vertical_line",
            label: "Vertical line",
            icon: "vline",
            shortcut: "Alt+V",
          },
          { tool: "cross_line", label: "Cross line", icon: "d-cross" },
        ],
      },
      {
        label: "Channels",
        tools: [
          { tool: "parallel_channel", label: "Parallel channel", icon: "d-channel" },
          { tool: "flat_channel", label: "Flat top/bottom", icon: "d-flat" },
          { tool: "regression_trend", label: "Regression trend", icon: "d-regression" },
        ],
      },
      {
        label: "Pitchforks",
        tools: [
          { tool: "pitchfork", label: "Pitchfork", icon: "d-fork" },
          { tool: "schiff_pitchfork", label: "Schiff pitchfork", icon: "d-fork-schiff" },
          {
            tool: "modified_schiff_pitchfork",
            label: "Modified Schiff pitchfork",
            icon: "d-fork-mschiff",
          },
          { tool: "inside_pitchfork", label: "Inside pitchfork", icon: "d-fork-inside" },
        ],
      },
    ],
  },
  {
    id: "fib",
    label: "Fib and Gann",
    sections: [
      {
        label: "Fibonacci",
        tools: [
          {
            tool: "fib_retracement",
            label: "Fib retracement",
            icon: "fib",
            shortcut: "Alt+F",
          },
          { tool: "fib_extension", label: "Trend-based fib extension", icon: "d-fibext" },
          { tool: "fib_channel", label: "Fib channel", icon: "d-fibch" },
          { tool: "fib_time_zones", label: "Fib time zones", icon: "d-fibtime" },
          { tool: "fib_fan", label: "Fib fan", icon: "d-fibfan" },
          { tool: "fib_circles", label: "Fib circles", icon: "d-fibcirc" },
        ],
      },
      {
        label: "Gann",
        tools: [
          { tool: "gann_box", label: "Gann box", icon: "d-gannbox" },
          { tool: "gann_fan", label: "Gann fan", icon: "d-gannfan" },
        ],
      },
    ],
  },
  {
    id: "shapes",
    label: "Shapes",
    sections: [
      {
        label: "Brushes",
        tools: [
          { tool: "brush", label: "Brush", icon: "d-brush" },
          { tool: "highlighter", label: "Highlighter", icon: "d-marker" },
        ],
      },
      {
        label: "Arrows",
        tools: [
          { tool: "arrow_up", label: "Arrow mark up", icon: "d-up" },
          { tool: "arrow_down", label: "Arrow mark down", icon: "d-down" },
        ],
      },
      {
        label: "Shapes",
        tools: [
          {
            tool: "rectangle",
            label: "Rectangle",
            icon: "rect",
            shortcut: "Alt+Shift+R",
          },
          { tool: "rotated_rectangle", label: "Rotated rectangle", icon: "d-rotrect" },
          { tool: "path", label: "Path", icon: "d-path" },
          { tool: "polyline", label: "Polyline", icon: "d-polyline" },
          { tool: "ellipse", label: "Ellipse", icon: "d-ellipse" },
          { tool: "circle", label: "Circle", icon: "d-circle" },
          { tool: "triangle", label: "Triangle", icon: "d-triangle" },
          { tool: "arc", label: "Arc", icon: "d-arc" },
          { tool: "curve", label: "Curve", icon: "d-curve" },
        ],
      },
    ],
  },
  {
    id: "text",
    label: "Text",
    sections: [
      {
        label: "Text and notes",
        tools: [
          { tool: "text", label: "Text", icon: "text" },
          { tool: "note", label: "Note", icon: "d-note" },
          { tool: "callout", label: "Callout", icon: "d-callout" },
          { tool: "price_label", label: "Price label", icon: "d-price" },
        ],
      },
    ],
  },
  {
    id: "patterns",
    label: "Patterns",
    sections: [
      {
        label: "Chart patterns",
        tools: [
          { tool: "xabcd", label: "XABCD pattern", icon: "pattern" },
          { tool: "abcd", label: "ABCD pattern", icon: "d-abcd" },
          { tool: "head_shoulders", label: "Head and shoulders", icon: "d-hs" },
          { tool: "triangle_pattern", label: "Triangle pattern", icon: "d-tripat" },
          { tool: "three_drives", label: "Three drives pattern", icon: "d-drives" },
        ],
      },
      {
        label: "Elliott waves",
        tools: [
          {
            tool: "elliott_impulse",
            label: "Elliott impulse wave (12345)",
            icon: "d-wave5",
          },
          {
            tool: "elliott_correction",
            label: "Elliott correction wave (ABC)",
            icon: "d-wave3",
          },
        ],
      },
    ],
  },
  {
    id: "position",
    label: "Positions",
    sections: [
      {
        label: "Positions",
        tools: [
          { tool: "long_position", label: "Long position", icon: "d-long" },
          { tool: "short_position", label: "Short position", icon: "d-short" },
        ],
      },
      {
        label: "Ranges",
        tools: [
          { tool: "date_range", label: "Date range", icon: "d-daterange" },
          { tool: "price_range", label: "Price range", icon: "d-pricerange" },
          { tool: "date_price_range", label: "Date and price range", icon: "d-dprange" },
        ],
      },
    ],
  },
  {
    id: "measure",
    label: "Measure",
    sections: [
      {
        label: "Measure",
        tools: [
          { tool: "measure", label: "Measure", icon: "ruler", shortcut: "Shift+click" },
        ],
      },
    ],
  },
  {
    id: "zoom",
    label: "Zoom",
    sections: [
      {
        label: "Zoom",
        tools: [{ tool: "zoom", label: "Zoom in", icon: "zoom" }],
      },
    ],
  },
];

export const toolsOf = (g: ToolGroup): ToolInfo[] => g.sections.flatMap((s) => s.tools);

export const ALL_TOOLS: ToolInfo[] = TOOL_GROUPS.flatMap(toolsOf);

export const toolInfo = (tool: DrawingTool): ToolInfo | undefined =>
  ALL_TOOLS.find((t) => t.tool === tool);

export const groupOf = (tool: DrawingTool): ToolGroup | undefined =>
  TOOL_GROUPS.find((g) => toolsOf(g).some((t) => t.tool === tool));

/** `Alt+T` → `⌥T` on Apple platforms. */
export function shortcutLabel(shortcut: string, apple: boolean): string {
  if (!apple) return shortcut.replace("Mod", "Ctrl");
  return shortcut
    .replace("Mod+", "⌘")
    .replace("Alt+", "⌥")
    .replace("Shift+click", "⇧ click")
    .replace("Shift+", "⇧");
}

/** A tool's tooltip: its name and shortcut. */
export const withShortcut = (
  label: string,
  shortcut: string | undefined,
  apple: boolean,
) => (shortcut ? `${label} (${shortcutLabel(shortcut, apple)})` : label);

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
/** The highlighter is much wider than a line. */
export const HIGHLIGHTER_WIDTHS = [8, 12, 16, 24, 32];
export const LINE_STYLES: LineStyle[] = ["solid", "dashed", "dotted"];
export const FONT_SIZES = [10, 12, 14, 18, 24, 32];

/**
 * Kinds that can have a text: the engine's "text" option, for lists and menus that
 * work without a chart. A test in candela-wasm compares the two.
 */
export const HAS_TEXT: ReadonlySet<DrawingKind> = new Set<DrawingKind>([
  "arrow_up",
  "arrow_down",
  "text",
  "callout",
  "price_label",
  "note",
]);

/** A drawing's name in lists: its own text, else the tool's name. */
export function drawingTitle(d: Pick<DrawingJson, "kind" | "style">): string {
  const text = HAS_TEXT.has(d.kind) ? d.style.text?.trim() : undefined;
  const label = toolInfo(d.kind)?.label ?? d.kind;
  // "Text" is what a new callout or note says until the user writes something.
  return text && text !== "Text" ? text : label;
}

/** Kinds whose text the user writes: the editor opens when one is created. */
export const WRITES_TEXT: ReadonlySet<DrawingKind> = new Set<DrawingKind>([
  "text",
  "callout",
  "note",
]);

/**
 * What the user does next while a drawing with more than two points (or as many
 * as they like) is being created; undefined for simpler ones.
 */
export function progressHint(p: DrawingProgress, touch = false): string | undefined {
  if (p.max <= 2) return undefined;
  const label = toolInfo(p.tool)?.label ?? "Drawing";
  if (p.min === p.max) return `${label}: point ${p.placed + 1} of ${p.max}`;
  return p.canFinish
    ? `${label}: ${touch ? "tap" : "click"} the last point to finish`
    : `${label}: place the next point`;
}
