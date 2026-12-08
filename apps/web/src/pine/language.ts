// Pine Script v6 language mode for CodeMirror 6: our own stream tokenizer
// (written from the public language reference), highlighting through Lezer
// tags, `//` comments and 4-space block indentation.
import {
  HighlightStyle,
  StreamLanguage,
  indentUnit,
  syntaxHighlighting,
  type StreamParser,
  type StringStream,
} from "@codemirror/language";
import { tags as t } from "@lezer/highlight";

const CONTROL = new Set([
  "if",
  "else",
  "for",
  "to",
  "by",
  "in",
  "while",
  "switch",
  "break",
  "continue",
]);
const DEFINITION = new Set([
  "var",
  "varip",
  "method",
  "type",
  "enum",
  "import",
  "export",
  "as",
]);
const OPERATOR_WORDS = new Set(["and", "or", "not"]);
const QUALIFIERS = new Set(["series", "simple", "const"]);
/** Types; most double as namespaces (`color.red`, `array.new<float>()`). */
const TYPES = new Set([
  "int",
  "float",
  "bool",
  "string",
  "color",
  "line",
  "label",
  "box",
  "table",
  "linefill",
  "polyline",
  "array",
  "matrix",
  "map",
]);
export const NAMESPACES = new Set([
  "ta",
  "math",
  "str",
  "color",
  "input",
  "request",
  "strategy",
  "syminfo",
  "timeframe",
  "barstate",
  "session",
  "array",
  "matrix",
  "map",
  "line",
  "label",
  "box",
  "table",
  "polyline",
  "linefill",
  "chart",
  "runtime",
  "log",
  "ticker",
  "plot",
  "hline",
  "display",
  "shape",
  "location",
  "size",
  "position",
  "text",
  "xloc",
  "yloc",
  "extend",
  "format",
  "scale",
  "currency",
  "dayofweek",
  "font",
  "order",
  "alert",
  "barmerge",
  "adjustment",
  "earnings",
  "dividends",
  "splits",
  "backadjustment",
]);
const BUILTIN_VARS = new Set([
  "open",
  "high",
  "low",
  "close",
  "volume",
  "hl2",
  "hlc3",
  "ohlc4",
  "hlcc4",
  "time",
  "time_close",
  "time_tradingday",
  "timenow",
  "bar_index",
  "last_bar_index",
  "last_bar_time",
  "year",
  "month",
  "weekofyear",
  "dayofmonth",
  "hour",
  "minute",
  "second",
]);
/** Statements whose body is the indented block below them. */
const BLOCK_STARTS = new Set(["if", "else", "for", "while", "switch"]);

export interface PineState {
  /** The previous token was a `.` (member access). */
  afterDot: boolean;
  /** The identifier before that dot. */
  object: string | null;
  /** Indentation (columns) of the current line's first token. */
  indent: number;
  /** First word of the current line. */
  firstWord: string | null;
  /** Last significant token of the current line. */
  last: string | null;
}

const IDENT = /^[A-Za-z_][A-Za-z0-9_]*/;
const NUMBER = /^(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?/;
const COLOR = /^#([0-9a-fA-F]{8}|[0-9a-fA-F]{6})(?![0-9a-zA-Z_])/;
const OPERATOR = /^(=>|:=|==|!=|<=|>=|\+=|-=|\*=|\/=|%=|[-+*/%<>=?:])/;

function lineOpensBlock(s: PineState): boolean {
  return s.last === "=>" || (s.firstWord !== null && BLOCK_STARTS.has(s.firstWord));
}

/** Does the rest of the line (after spaces) start with `ch`? */
const nextIs = (stream: StringStream, ch: string) =>
  stream.string.slice(stream.pos).trimStart().startsWith(ch);

export const pineParser: StreamParser<PineState> = {
  name: "pine",

  startState: () => ({
    afterDot: false,
    object: null,
    indent: 0,
    firstWord: null,
    last: null,
  }),

  copyState: (s) => ({ ...s }),

  token(stream, state) {
    if (stream.sol()) {
      state.indent = stream.indentation();
      state.firstWord = null;
      state.last = null;
      state.afterDot = false;
    }
    if (stream.eatSpace()) return null;

    // Comments; `//@version=6` and other `//@` annotations.
    if (stream.match("//")) {
      const annotation = stream.peek() === "@";
      stream.skipToEnd();
      return annotation ? "meta" : "lineComment";
    }

    const note = (tok: string) => {
      state.firstWord ??= tok;
      state.last = tok;
    };

    const ch = stream.peek()!;
    if (ch === '"' || ch === "'") {
      stream.next();
      let escaped = false;
      let c: string | void;
      while ((c = stream.next()) !== undefined) {
        if (c === ch && !escaped) break;
        escaped = !escaped && c === "\\";
      }
      note("string");
      state.afterDot = false;
      return "string";
    }

    if (stream.match(COLOR)) {
      note("color");
      state.afterDot = false;
      return "color";
    }

    if (stream.match(NUMBER)) {
      note("number");
      state.afterDot = false;
      return "number";
    }

    const m = stream.match(IDENT) as RegExpMatchArray | null;
    if (m) {
      const word = m[0];
      note(word);
      if (state.afterDot) {
        state.afterDot = false;
        const object = state.object;
        state.object = word;
        if (nextIs(stream, "(")) return "variableName.function";
        if (object === "color") return "color";
        return "propertyName";
      }
      state.object = word;
      if (nextIs(stream, ".") && NAMESPACES.has(word)) return "namespace";
      if (CONTROL.has(word)) return "controlKeyword";
      if (DEFINITION.has(word)) return "definitionKeyword";
      if (OPERATOR_WORDS.has(word)) return "operatorKeyword";
      if (QUALIFIERS.has(word)) return "modifier";
      if (word === "true" || word === "false") return "bool";
      if (word === "na") return "null";
      if (nextIs(stream, "(")) return "variableName.function";
      if (TYPES.has(word)) return "typeName";
      if (BUILTIN_VARS.has(word)) return "variableName.standard";
      return "variableName";
    }

    if (stream.eat(".")) {
      state.afterDot = true;
      state.last = ".";
      return "punctuation";
    }
    state.afterDot = false;

    const op = stream.match(OPERATOR) as RegExpMatchArray | null;
    if (op) {
      note(op[0]);
      return "operator";
    }

    stream.next();
    note(ch);
    if (ch === "(" || ch === ")") return "paren";
    if (ch === "[" || ch === "]") return "squareBracket";
    if (ch === ",") return "separator";
    return null;
  },

  indent(state, textAfter, cx) {
    // `state` is the state after the previous non-blank line.
    if (/^else\b/.test(textAfter) && state.indent >= cx.unit && !lineOpensBlock(state))
      return state.indent - cx.unit;
    return lineOpensBlock(state) ? state.indent + cx.unit : state.indent;
  },

  languageData: {
    commentTokens: { line: "//" },
    indentOnInput: /^\s*else$/,
  },
};

export const pineLanguage = StreamLanguage.define(pineParser);

/** Colours come from the design tokens (`syntax.*`), so both themes work. */
export const pineHighlightStyle = HighlightStyle.define([
  {
    tag: [t.controlKeyword, t.definitionKeyword, t.operatorKeyword, t.modifier],
    color: "var(--c-syntax-keyword)",
  },
  { tag: [t.typeName, t.bool, t.null], color: "var(--c-syntax-type)" },
  { tag: t.namespace, color: "var(--c-syntax-namespace)" },
  { tag: t.function(t.variableName), color: "var(--c-syntax-function)" },
  { tag: t.standard(t.variableName), color: "var(--c-syntax-builtin)" },
  { tag: t.string, color: "var(--c-syntax-string)" },
  { tag: t.number, color: "var(--c-syntax-number)" },
  { tag: t.color, color: "var(--c-syntax-color)" },
  { tag: t.lineComment, color: "var(--c-syntax-comment)" },
  { tag: t.meta, color: "var(--c-syntax-annotation)" },
  { tag: t.operator, color: "var(--c-text-primary)" },
]);

/** Language, highlighting and 4-space indentation. */
export function pine() {
  return [pineLanguage, syntaxHighlighting(pineHighlightStyle), indentUnit.of("    ")];
}
