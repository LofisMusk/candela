// The Pine/indicator contract of candela-wasm (crates/AGENTS.md, "TypeScript
// contract: Pine and indicators"). The generated .d.ts types these results as
// `any`; the engine wrappers cast them to the interfaces below.

export interface PineDiagnostic {
  severity: "error";
  message: string;
  /** 1-based; columns in UTF-16 code units. */
  line: number;
  column: number;
  endLine: number;
  endColumn: number;
  /** UTF-16 offsets into the source (CodeMirror positions). */
  from: number;
  to: number;
  byteStart: number;
  byteEnd: number;
  /** Runtime errors only: the bar the script stopped at. */
  barIndex?: number;
}

/** `null` = na. */
export type PineValue = number | boolean | string | null;

export type PineInputKind =
  | "int"
  | "float"
  | "bool"
  | "string"
  | "color"
  | "source"
  | "timeframe"
  /** UTC ms (`input.time`). */
  | "time"
  /** A float (`input.price`). */
  | "price"
  | "session"
  | "symbol"
  /** Multi-line string (`input.text_area`). */
  | "text_area";

export interface PineInput {
  id: number;
  kind: PineInputKind;
  title: string;
  defval: PineValue;
  options: PineValue[];
  // Properties the script set; `null` when it passed `na`.
  min?: number | null;
  max?: number | null;
  step?: number | null;
  group?: string | null;
  tooltip?: string | null;
  inline?: string | null;
  confirm?: boolean | null;
}

export interface PineOutput {
  id: number;
  kind:
    | "plot"
    | "plotshape"
    | "plotchar"
    | "plotarrow"
    | "plotcandle"
    | "plotbar"
    | "hline"
    | "fill"
    | "bgcolor"
    | "barcolor";
  title: string;
}

/** What the script declares itself to be (its `indicator()` / `strategy()` / `library()` call). */
export type PineScriptKind = "indicator" | "strategy" | "library";

export interface PineScriptInfo {
  /** A library added to the chart runs its own demo code (plots). */
  kind: PineScriptKind;
  title: string;
  shortTitle: string;
  overlay: boolean;
  precision: number | null;
  format: string;
  inputs: PineInput[];
  outputs: PineOutput[];
  /** `alertcondition()` calls, ids in source order (`[]` if none). */
  alertConditions: PineAlertCondition[];
}

/** An `alertcondition()` of a script; `message` may hold `{{...}}` placeholders. */
export interface PineAlertCondition {
  id: number;
  title: string;
  message: string;
}

/** One exported item of a library (`compilePine(...).library.exports`). */
export interface PineLibraryExport {
  kind: "function" | "method" | "type" | "enum" | "constant";
  name: string;
  /** One line, e.g. `mid(float a, float b)`. */
  signature: string;
  /** The `//@function` (`@type`, `@enum`, `@variable`) text above it. */
  doc: string;
}

export interface PineLibraryInfo {
  title: string;
  overlay: boolean;
  dynamicRequests: boolean;
  exports: PineLibraryExport[];
}

/** An `import` statement (`pineImports`); positions in UTF-16 units. */
export interface PineImport {
  /** `owner/Name/version`. */
  path: string;
  owner: string;
  name: string;
  version: number;
  /** The namespace: `as <alias>`, else the library name. */
  alias: string;
  line: number;
  column: number;
  from: number;
  to: number;
}

export type PineCompileResult =
  | ({
      ok: true;
      diagnostics: [];
      /** Compiled after the automatic Pine v4/v5 → v6 upgrade. */
      upgraded: boolean;
      /** Set for `library()` scripts. */
      library?: PineLibraryInfo;
    } & PineScriptInfo)
  | {
      ok: false;
      /** Still read from the declaration statement; `null` if none parsed. */
      kind: PineScriptKind | null;
      diagnostics: PineDiagnostic[];
    };

export interface IndicatorState extends PineScriptInfo {
  id: number;
  /** 0 = price pane. */
  pane: number | null;
  visible: boolean;
  /** Effective values (overrides or defaults), keyed by input id. */
  inputValues: Record<string, PineValue>;
  inputsSummary: string;
  /** Number of `log.*()` messages (`indicatorLogs(id)` returns them). */
  logCount: number;
  /** Runtime error: the script stopped at `error.barIndex`. */
  error: PineDiagnostic | null;
  /** Series the script requests with `request.security` (as far as known). */
  requests: DataRequest[];
  /** Status-line text while requested data is loading (`Loading X (1D)…`), else null. */
  loading: string | null;
}

/** `pineRequests`: the series a script requests (dry run on one bar). */
export type PineRequestsResult =
  { ok: true; requests: DataRequest[] } | { ok: false; diagnostics: PineDiagnostic[] };

/** A series a script requests (`request.security`, `request.security_lower_tf`). */
export interface DataRequest {
  /** `PROVIDER:TICKER`, as for GET /bars. */
  symbol: string;
  /** Pine v6 notation, normalised (`"60"`, `"1D"`, `"1W"`). */
  timeframe: string;
  /** Lower than the chart's timeframe (intrabars): the chart's span is enough. */
  lower: boolean;
  /** Only this many of the latest bars are used (`calc_bars_count`), or null. */
  calcBarsCount: number | null;
}

export interface BuiltinIndicator {
  id: string;
  title: string;
  shortTitle: string;
  category: string;
}

export type AddIndicatorResult =
  { ok: true; id: number } | { ok: false; diagnostics: PineDiagnostic[] };

/** `setScriptContext` payload (`syminfo.*`, `timeframe.period`); all optional. */
export interface ScriptContext {
  ticker?: string;
  prefix?: string;
  description?: string;
  currency?: string;
  baseCurrency?: string;
  type?: string;
  mintick?: number;
  pointValue?: number;
  timezone?: string;
  session?: string;
  timeframe?: string;
}

/** A `log.info/warning/error()` message of a chart indicator. */
export interface PineLog {
  level: "info" | "warning" | "error";
  message: string;
  barIndex: number;
  /** Bar open time, UTC ms. */
  time: number;
  /** `false`: logged by the latest tick of the live bar. */
  confirmed: boolean;
  /** The `log.*()` call: 1-based line/column, UTF-16 offsets. */
  line: number;
  column: number;
  from: number;
  to: number;
}

/** One conversion of the automatic upgrade (positions in the original source). */
export interface PineUpgradeChange {
  message: string;
  line: number;
  column: number;
  from: number;
  to: number;
}

/** `upgradePine(source)`. */
export type PineUpgradeResult =
  | {
      ok: true;
      /** The declared `//@version` (6 when there is none). */
      fromVersion: number;
      changed: boolean;
      source: string;
      changes: PineUpgradeChange[];
    }
  | { ok: false; diagnostics: PineDiagnostic[] };

// Pine drawing objects (crates/AGENTS.md, "TypeScript contract: Pine drawing
// objects"). The chart draws them itself; `indicatorDrawings(id)` returns them
// for listing or export. Strings are the values of the Pine constants
// (`xloc.bar_time` -> "bar_time", `label.style_triangleup` -> "triangleup").
export type PineXLoc = "bar_index" | "bar_time";
export type PineExtend = "none" | "left" | "right" | "both";
export type PineLineStyle =
  "solid" | "dotted" | "dashed" | "arrow_left" | "arrow_right" | "arrow_both";
export type PineLabelStyle =
  | "none"
  | "xcross"
  | "cross"
  | "triangleup"
  | "triangledown"
  | "flag"
  | "circle"
  | "arrowup"
  | "arrowdown"
  | "label_up"
  | "label_down"
  | "label_left"
  | "label_right"
  | "label_lower_left"
  | "label_lower_right"
  | "label_upper_left"
  | "label_upper_right"
  | "label_center"
  | "square"
  | "diamond"
  | "text_outline";
export type PineTextSize = "auto" | "tiny" | "small" | "normal" | "large" | "huge";
export type PinePosition =
  | "top_left"
  | "top_center"
  | "top_right"
  | "middle_left"
  | "middle_center"
  | "middle_right"
  | "bottom_left"
  | "bottom_center"
  | "bottom_right";

/** Colours are "#RRGGBBAA", `null` = na (not drawn). x values: bar index or UTC ms by `xloc`. */
export interface PineTextStyle {
  text: string;
  color: string | null;
  /** A named size, or a number (`size = 14`). */
  size: PineTextSize | number;
  halign: "left" | "center" | "right";
  valign: "top" | "center" | "bottom";
  wrap: "none" | "auto";
  font: "default" | "monospace";
  format: { bold: boolean; italic: boolean };
}
export interface PineLine {
  id: number;
  x1: number | null;
  y1: number | null;
  x2: number | null;
  y2: number | null;
  xloc: PineXLoc;
  extend: PineExtend;
  color: string | null;
  style: PineLineStyle;
  width: number;
  forceOverlay: boolean;
}
export interface PineLabel {
  id: number;
  x: number | null;
  y: number | null;
  xloc: PineXLoc;
  yloc: "price" | "abovebar" | "belowbar";
  style: PineLabelStyle;
  color: string | null;
  text: PineTextStyle;
  tooltip: string;
  forceOverlay: boolean;
}
export interface PineBox {
  id: number;
  left: number | null;
  top: number | null;
  right: number | null;
  bottom: number | null;
  xloc: PineXLoc;
  extend: PineExtend;
  borderColor: string | null;
  borderWidth: number;
  borderStyle: PineLineStyle;
  bgcolor: string | null;
  text: PineTextStyle;
  forceOverlay: boolean;
}
export interface PinePolyline {
  id: number;
  points: { x: number | null; y: number | null }[];
  curved: boolean;
  closed: boolean;
  xloc: PineXLoc;
  lineColor: string | null;
  fillColor: string | null;
  lineStyle: PineLineStyle;
  lineWidth: number;
  forceOverlay: boolean;
}
/** Fill between two lines (ids in `lines`). */
export interface PineLinefill {
  id: number;
  line1: number;
  line2: number;
  color: string | null;
}
export interface PineTableCell {
  column: number;
  row: number;
  text: PineTextStyle;
  width: number;
  height: number; // % of the pane, 0 = fit the text
  bgcolor: string | null;
  tooltip: string;
}
export interface PineTable {
  id: number;
  position: PinePosition;
  columns: number;
  rows: number;
  bgcolor: string | null;
  frameColor: string | null;
  frameWidth: number;
  borderColor: string | null;
  borderWidth: number;
  cells: PineTableCell[];
  merges: { startColumn: number; startRow: number; endColumn: number; endRow: number }[];
  forceOverlay: boolean;
}
/** Each list in creation order; drawn back to front: linefills, boxes, lines, polylines, labels, tables. */
export interface PineDrawings {
  lines: PineLine[];
  labels: PineLabel[];
  boxes: PineBox[];
  polylines: PinePolyline[];
  linefills: PineLinefill[];
  tables: PineTable[];
}
