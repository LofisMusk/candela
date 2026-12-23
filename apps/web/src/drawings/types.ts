// The drawings contract of candela-wasm (crates/AGENTS.md, "TypeScript
// contract: drawings"). Coordinates are CSS px, times UTC ms, colours "#RRGGBBAA".

export type DrawingKind =
  | "trend_line"
  | "ray"
  | "extended_line"
  | "horizontal_line"
  | "horizontal_ray"
  | "vertical_line"
  | "fib_retracement"
  | "rectangle"
  | "text"
  | "arrow_line"
  | "info_line"
  | "trend_angle"
  | "cross_line"
  | "parallel_channel"
  | "flat_channel"
  | "regression_trend"
  | "pitchfork"
  | "schiff_pitchfork"
  | "modified_schiff_pitchfork"
  | "inside_pitchfork"
  | "long_position"
  | "short_position"
  | "fib_extension"
  | "fib_channel"
  | "fib_time_zones"
  | "fib_fan"
  | "fib_circles"
  | "gann_box"
  | "gann_fan"
  | "ellipse"
  | "circle"
  | "triangle"
  | "rotated_rectangle"
  | "path"
  | "polyline"
  | "arc"
  | "curve"
  | "brush"
  | "highlighter"
  | "arrow_up"
  | "arrow_down"
  | "callout"
  | "price_label"
  | "note"
  | "date_range"
  | "price_range"
  | "date_price_range"
  | "xabcd"
  | "abcd"
  | "head_shoulders"
  | "three_drives"
  | "triangle_pattern"
  | "elliott_impulse"
  | "elliott_correction";
/** `measure` and `zoom` leave nothing to save. */
export type DrawingTool = DrawingKind | "measure" | "zoom";
export type MagnetMode = "off" | "weak" | "strong";
export type LineStyle = "solid" | "dashed" | "dotted";

export interface DrawingPoint {
  time: number;
  price: number;
}

export interface FibLevel {
  value: number;
  color?: string;
  visible?: boolean;
}

export interface DrawingStyle {
  /** Absent = theme accent (follows the theme). */
  color?: string;
  width?: number;
  lineStyle?: LineStyle;
  extendLeft?: boolean;
  extendRight?: boolean;
  fillColor?: string;
  text?: string;
  fontSize?: number;
  levels?: FibLevel[];
  hideLabels?: boolean;
  /** Polylines: joined and filled. */
  closed?: boolean;
}

/** Account and risk of a long or short position. */
export interface PositionSettings {
  accountSize: number;
  risk: number;
  riskUnit: "percent" | "amount";
}

export interface DrawingJson {
  version: 1;
  id: string;
  kind: DrawingKind;
  points: DrawingPoint[];
  style: DrawingStyle;
  locked: boolean;
  visible: boolean;
  /** Long and short positions; absent = 10 000 and 1 %. */
  position?: PositionSettings;
}

/** A group of settings the style bar shows. */
export type DrawingOption =
  | "color"
  | "line"
  | "fill"
  | "extend"
  | "levels"
  | "labels"
  | "text"
  | "closed"
  | "position";

/** What the engine knows about a kind. */
export interface KindInfo {
  kind: DrawingKind;
  /** Clicks that finish it; `maxClicks` is larger when the user decides. */
  minClicks: number;
  maxClicks: number;
  options: DrawingOption[];
  /** What a new drawing has until the app sets defaults; no `color` = the theme's. */
  style: DrawingStyle;
  /** Used while a drawing has no `style.levels`. */
  levels: FibLevel[];
  /** Theme colour without `style.color`. */
  defaultColor: "accent" | "up" | "down";
  /** 0..1, without `style.fillColor`. */
  fillOpacity: number;
}

/** The drawing being created. */
export interface DrawingProgress {
  tool: DrawingTool;
  placed: number;
  min: number;
  max: number;
  canFinish: boolean;
}

export interface DrawingChanges {
  created: string[];
  updated: string[];
  removed: string[];
  tool: boolean;
  selection: boolean;
  hidden: boolean;
  progress: boolean;
}

export interface SetDrawingsResult {
  loaded: number;
  skipped: { index: number; id?: string; error: string }[];
}

export interface Measurement {
  from: DrawingPoint;
  to: DrawingPoint;
  priceChange: number;
  percent: number | null;
  bars: number;
  durationMs: number;
  active: boolean;
}

/** The drawing part of `CandelaChart`. */
export interface DrawingApi {
  setDrawingTool(tool: DrawingTool | null): void;
  drawingTool(): DrawingTool | undefined;
  setMagnet(mode: MagnetMode): void;
  magnet(): string;
  setStayInDrawingMode(stay: boolean): void;
  setDrawingsHidden(hidden: boolean): void;
  drawingsHidden(): boolean;
  setDrawingsLocked(locked: boolean): void;
  drawingsLocked(): boolean;
  setDrawingIdPrefix(prefix: string): void;
  /** What new drawings start with: `{ [kind]: { style?, position? } }`. */
  setDrawingDefaults(json: string): void;
  drawings(): DrawingJson[];
  setDrawings(json: string): SetDrawingsResult;
  addDrawing(json: string): string;
  updateDrawing(id: string, patchJson: string): boolean;
  removeDrawing(id: string): boolean;
  selectedDrawing(): string | undefined;
  selectDrawing(id: string | null): void;
  deleteSelectedDrawing(): boolean;
  drawingAt(x: number, y: number): string | undefined;
  takeDrawingChanges(): DrawingChanges | undefined;
  drawingKinds(): KindInfo[];
  drawingProgress(): DrawingProgress | undefined;
  finishDrawing(): boolean;
  canZoomBack(): boolean;
  zoomBack(): boolean;
  measurement(): Measurement | undefined;
  cancelDrawing(): boolean;
  /** Keyboard input (also handles the tool shortcuts, Delete and Esc). */
  key(code: string, shift: boolean, ctrl: boolean, alt: boolean, meta: boolean): boolean;
}
