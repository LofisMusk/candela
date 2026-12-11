// Formatting of the server's decimal strings ("10015.125", "-0.5"). Rounding is
// done on the digits, so money is shown exactly as the ledger has it (no float
// detour); thousands are grouped with a space and minus is U+2212, like prices
// on the chart (market/format.ts).

const DECIMAL = /^([+-])?(\d+)(?:\.(\d+))?$/;

interface Parts {
  negative: boolean;
  int: string;
  frac: string;
}

function parse(value: string): Parts | undefined {
  const m = DECIMAL.exec(value.trim());
  if (!m) return undefined;
  return {
    negative: m[1] === "-",
    int: m[2]!.replace(/^0+(?=\d)/, ""),
    frac: m[3] ?? "",
  };
}

/** Rounds half away from zero to `decimals` places (digits only, no floats). */
function round(p: Parts, decimals: number): Parts {
  if (p.frac.length <= decimals) return { ...p, frac: p.frac.padEnd(decimals, "0") };
  const keep = p.int + p.frac.slice(0, decimals);
  const up = p.frac.charCodeAt(decimals) - 48 >= 5;
  let digits = keep;
  if (up) {
    const arr = keep.split("");
    let i = arr.length - 1;
    for (; i >= 0; i--) {
      if (arr[i] === "9") arr[i] = "0";
      else {
        arr[i] = String.fromCharCode(arr[i]!.charCodeAt(0) + 1);
        break;
      }
    }
    digits = (i < 0 ? "1" : "") + arr.join("");
  }
  const intLen = digits.length - decimals;
  return {
    negative: p.negative,
    int: digits.slice(0, intLen) || "0",
    frac: digits.slice(intLen),
  };
}

const group = (int: string) => int.replace(/\B(?=(\d{3})+(?!\d))/g, " ");

export interface DecimalFormat {
  /** Fixed number of decimals (rounded). */
  decimals?: number;
  /** Without `decimals`: at most this many, trailing zeros trimmed (default 8). */
  maxDecimals?: number;
  /** Show `+` for positive values. */
  sign?: boolean;
}

/**
 * Formats a decimal string: `formatDecimal("10015.125", { decimals: 2 })` →
 * `10 015.13`. Anything that is not a plain decimal is returned unchanged
 * (`null`/`undefined` become `—`).
 */
export function formatDecimal(
  value: string | null | undefined,
  opts: DecimalFormat = {},
): string {
  if (value === null || value === undefined || value === "") return "—";
  const p = parse(value);
  if (!p) return value;
  let r: Parts;
  if (opts.decimals !== undefined) r = round(p, opts.decimals);
  else {
    r = round(p, Math.min(p.frac.length, opts.maxDecimals ?? 8));
    r = { ...r, frac: r.frac.replace(/0+$/, "") };
  }
  const zero = /^0*$/.test(r.int + r.frac);
  const sign = zero ? "" : r.negative ? "−" : opts.sign ? "+" : "";
  return `${sign}${group(r.int)}${r.frac ? `.${r.frac}` : ""}`;
}

/** Money: two decimals. */
export const formatMoney = (v: string | null | undefined, sign = false) =>
  formatDecimal(v, { decimals: 2, sign });

/** Quantities: as many decimals as they have (up to 8). */
export const formatQty = (v: string | null | undefined) => formatDecimal(v, {});

/** -1, 0 or 1 for a decimal string (0 for anything unparsable). */
export function signOf(value: string | null | undefined): -1 | 0 | 1 {
  const p = value ? parse(value) : undefined;
  if (!p || /^0*$/.test(p.int + p.frac)) return 0;
  return p.negative ? -1 : 1;
}

/** CSS class for a P&L value. */
export const toneOf = (value: string | null | undefined) =>
  ({ [-1]: "down", 0: "", 1: "up" })[signOf(value)];

/** The decimal string without its sign. */
export function absDecimal(value: string): string {
  return value.replace(/^[+-]/, "");
}

/** A positive decimal typed by the user (`"0.5"`, `"12"`, `".5"` → `"0.5"`), or undefined. */
export function parsePositive(input: string): string | undefined {
  const t = input.trim().replace(/,/g, ".").replace(/\s+/g, "");
  const m = /^(\d*)(?:\.(\d*))?$/.exec(t);
  if (!m || (m[1] === "" && !m[2])) return undefined;
  const value = `${m[1] || "0"}${m[2] ? `.${m[2]}` : ""}`;
  return Number(value) > 0 ? value : undefined;
}

/** A non-negative decimal typed by the user (`""` → undefined, `"0"` allowed). */
export function parseNonNegative(input: string): string | undefined {
  const t = input.trim();
  if (/^0*(\.0*)?$/.test(t) && t !== "") return "0";
  return parsePositive(t);
}

/** A JS number as a decimal string for `formatDecimal` (never exponent notation). */
export const fromNumber = (n: number): string | undefined =>
  Number.isFinite(n) ? n.toFixed(10) : undefined;
