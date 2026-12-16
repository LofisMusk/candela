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
  /** Compiled scripts are never libraries (not supported yet). */
  kind: "indicator" | "strategy";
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

export type PineCompileResult =
  | ({
      ok: true;
      diagnostics: [];
      /** Compiled after the automatic Pine v4/v5 → v6 upgrade. */
      upgraded: boolean;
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
