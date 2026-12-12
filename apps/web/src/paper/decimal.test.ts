import { describe, expect, it } from "vitest";
import {
  formatDecimal,
  formatMoney,
  formatQty,
  fromNumber,
  parseNonNegative,
  parsePositive,
  signOf,
  toneOf,
} from "./decimal";

describe("formatDecimal", () => {
  it("rounds half away from zero on the digits", () => {
    expect(formatDecimal("10015.125", { decimals: 2 })).toBe("10 015.13");
    expect(formatDecimal("-10015.125", { decimals: 2 })).toBe("−10 015.13");
    expect(formatDecimal("0.004", { decimals: 2 })).toBe("0.00");
    expect(formatDecimal("-0.004", { decimals: 2 })).toBe("0.00");
    expect(formatDecimal("999.995", { decimals: 2 })).toBe("1 000.00");
    expect(formatDecimal("9.5", { decimals: 0 })).toBe("10");
    // a float detour would print 1.00 here (1.005 is 1.00499… as a double)
    expect(formatDecimal("1.005", { decimals: 2 })).toBe("1.01");
  });

  it("pads and groups", () => {
    expect(formatDecimal("10000", { decimals: 2 })).toBe("10 000.00");
    expect(formatDecimal("1234567.5", { decimals: 1 })).toBe("1 234 567.5");
    expect(formatDecimal("007", { decimals: 0 })).toBe("7");
  });

  it("trims trailing zeros without fixed decimals", () => {
    expect(formatDecimal("0.50000000")).toBe("0.5");
    expect(formatDecimal("2")).toBe("2");
    expect(formatDecimal("0.123456789")).toBe("0.12345679");
    expect(formatDecimal("45.6136", { maxDecimals: 2 })).toBe("45.61");
  });

  it("signs", () => {
    expect(formatMoney("1.5", true)).toBe("+1.50");
    expect(formatMoney("-1.5", true)).toBe("−1.50");
    expect(formatMoney("0", true)).toBe("0.00");
  });

  it("passes through what it cannot parse", () => {
    expect(formatDecimal(null)).toBe("—");
    expect(formatDecimal(undefined)).toBe("—");
    expect(formatDecimal("1e-7")).toBe("1e-7");
    expect(formatQty("12.000")).toBe("12");
  });
});

describe("helpers", () => {
  it("signOf and toneOf", () => {
    expect(signOf("-0.01")).toBe(-1);
    expect(signOf("0.000")).toBe(0);
    expect(signOf("3")).toBe(1);
    expect(signOf("x")).toBe(0);
    expect(toneOf("-2")).toBe("down");
    expect(toneOf("2")).toBe("up");
    expect(toneOf("0")).toBe("");
  });

  it("parses user input", () => {
    expect(parsePositive("0.5")).toBe("0.5");
    expect(parsePositive(".5")).toBe("0.5");
    expect(parsePositive("1,25")).toBe("1.25");
    expect(parsePositive("10 000")).toBe("10000");
    expect(parsePositive("0")).toBeUndefined();
    expect(parsePositive("-1")).toBeUndefined();
    expect(parsePositive("1e3")).toBeUndefined();
    expect(parsePositive("")).toBeUndefined();
    expect(parseNonNegative("0")).toBe("0");
    expect(parseNonNegative("0.0")).toBe("0");
    expect(parseNonNegative("")).toBeUndefined();
    expect(parseNonNegative("2")).toBe("2");
  });

  it("fromNumber never uses exponent notation", () => {
    expect(fromNumber(1e-7)).toBe("0.0000001000");
    expect(formatMoney(fromNumber(4689.96))).toBe("4 689.96");
    expect(fromNumber(Infinity)).toBeUndefined();
  });
});
