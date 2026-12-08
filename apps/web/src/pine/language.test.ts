import { StringStream } from "@codemirror/language";
import { describe, expect, it } from "vitest";
import { pineParser, type PineState } from "./language";

/** Tokens of `lines` as [text, style] pairs (whitespace and unstyled tokens dropped). */
function tokenize(lines: string | string[], state?: PineState) {
  const st = state ?? pineParser.startState!(4);
  const out: [string, string][] = [];
  for (const line of typeof lines === "string" ? [lines] : lines) {
    const s = new StringStream(line, 4, 4);
    while (!s.eol()) {
      const start = s.pos;
      const style = pineParser.token(s, st);
      if (s.pos === start) s.next();
      if (style) out.push([line.slice(start, s.pos), style]);
    }
  }
  return { tokens: out, state: st };
}

const styleOf = (line: string, text: string) =>
  tokenize(line).tokens.find(([t]) => t === text)?.[1];

/** Indentation the parser proposes for the line after `lines`. */
function indentAfter(lines: string[], textAfter = "") {
  const { state } = tokenize(lines);
  return pineParser.indent!(state, textAfter, {
    unit: 4,
  } as Parameters<NonNullable<typeof pineParser.indent>>[2]);
}

describe("Pine tokenizer", () => {
  it("highlights the version annotation and comments", () => {
    expect(tokenize("//@version=6").tokens).toEqual([["//@version=6", "meta"]]);
    expect(tokenize("x = 1 // note").tokens.at(-1)).toEqual(["// note", "lineComment"]);
  });

  it("recognises keywords by role", () => {
    const { tokens } = tokenize("if a and not b");
    expect(tokens).toEqual([
      ["if", "controlKeyword"],
      ["a", "variableName"],
      ["and", "operatorKeyword"],
      ["not", "operatorKeyword"],
      ["b", "variableName"],
    ]);
    expect(styleOf("var float x = na", "var")).toBe("definitionKeyword");
    expect(styleOf("for i = 0 to 10 by 2", "to")).toBe("controlKeyword");
    expect(styleOf("series float x = close", "series")).toBe("modifier");
    expect(styleOf("x = true", "true")).toBe("bool");
    expect(styleOf("x = na", "na")).toBe("null");
  });

  it("tells types from namespaces", () => {
    expect(styleOf("float x = 1.0", "float")).toBe("typeName");
    expect(styleOf("color c = color.red", "color")).toBe("typeName");
    const { tokens } = tokenize("c = color.new(color.red, 50)");
    expect(tokens).toEqual([
      ["c", "variableName"],
      ["=", "operator"],
      ["color", "namespace"],
      [".", "punctuation"],
      ["new", "variableName.function"],
      ["(", "paren"],
      ["color", "namespace"],
      [".", "punctuation"],
      ["red", "color"],
      [",", "separator"],
      ["50", "number"],
      [")", "paren"],
    ]);
  });

  it("marks calls, members and built-in series", () => {
    const { tokens } = tokenize("r = ta.rsi(close, 14)");
    expect(tokens.slice(2, 5)).toEqual([
      ["ta", "namespace"],
      [".", "punctuation"],
      ["rsi", "variableName.function"],
    ]);
    expect(styleOf("r = ta.rsi(close, 14)", "close")).toBe("variableName.standard");
    expect(styleOf('indicator("RSI")', "indicator")).toBe("variableName.function");
    expect(styleOf("x = syminfo.mintick", "mintick")).toBe("propertyName");
    expect(styleOf("f(x) => x * 2", "f")).toBe("variableName.function");
  });

  it("reads strings with escapes and both quotes", () => {
    expect(tokenize('s = "a \\" b"').tokens.at(-1)).toEqual(['"a \\" b"', "string"]);
    expect(tokenize("s = 'it''s'").tokens.slice(2)).toEqual([
      ["'it'", "string"],
      ["'s'", "string"],
    ]);
    // An unterminated string stops at the end of the line.
    expect(tokenize('s = "open').tokens.at(-1)).toEqual(['"open', "string"]);
  });

  it("reads numbers and colour literals", () => {
    expect(styleOf("x = 1.5e-3", "1.5e-3")).toBe("number");
    expect(styleOf("x = .25", ".25")).toBe("number");
    expect(styleOf("c = #FF000080", "#FF000080")).toBe("color");
    expect(styleOf("c = #2962ff", "#2962ff")).toBe("color");
    expect(styleOf("x = a[1]", "[")).toBe("squareBracket");
  });

  it("reads multi-character operators as one token", () => {
    const ops = tokenize("a := b >= c ? d : e == f != g")
      .tokens.filter(([, s]) => s === "operator")
      .map(([t]) => t);
    expect(ops).toEqual([":=", ">=", "?", ":", "==", "!="]);
  });
});

describe("Pine indentation", () => {
  it("indents by 4 after block statements and arrows", () => {
    expect(indentAfter(["if close > open"])).toBe(4);
    expect(indentAfter(["for i = 0 to 9"])).toBe(4);
    expect(indentAfter(["f(x) =>"])).toBe(4);
    expect(indentAfter(["switch", "    a => 1"])).toBe(4);
    expect(indentAfter(["if a", "    b := 1"])).toBe(4);
    expect(indentAfter(["    x := 1"])).toBe(4);
  });

  it("keeps the level after plain statements and one-line functions", () => {
    expect(indentAfter(["x = 1"])).toBe(0);
    expect(indentAfter(["f(x) => x * 2"])).toBe(0);
    expect(indentAfter(["if a // comment"])).toBe(4);
  });

  it("outdents else to its if", () => {
    expect(indentAfter(["if a", "    b := 1"], "else")).toBe(0);
  });
});
