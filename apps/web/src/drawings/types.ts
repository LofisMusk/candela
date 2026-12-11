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
  | "text";
/** `measure` is transient and never saved. */
export type DrawingTool = DrawingKind | "measure";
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
}

export interface DrawingJson {
  version: 1;
  id: string;
  kind: DrawingKind;
  points: DrawingPoint[];
  style: DrawingStyle;
  locked: boolean;
  visible: boolean;
}

export interface DrawingChanges {
  created: string[];
  updated: string[];
  removed: string[];
  tool: boolean;
  selection: boolean;
  hidden: boolean;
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
  measurement(): Measurement | undefined;
  cancelDrawing(): boolean;
  /** Keyboard input (also handles the tool shortcuts, Delete and Esc). */
  key(code: string, shift: boolean, ctrl: boolean, alt: boolean, meta: boolean): boolean;
}
