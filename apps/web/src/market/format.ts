// Pure helpers for symbols, timeframes and number formatting. Kept free of DOM and
// Solid so they are easy to unit test.

/** Timeframes offered in the toolbar, in Pine notation (docs/api-market.md). */
export const TIMEFRAMES = ["1", "5", "15", "60", "240", "1D", "1W"] as const;

/** Toolbar label for a Pine timeframe: `60` → `1h`, `1D` → `D`. */
export function timeframeLabel(tf: string): string {
  const m = /^(\d*)([SDWM]?)$/.exec(tf);
  if (!m) return tf;
  const n = m[1] === "" ? 1 : Number(m[1]);
  switch (m[2]) {
    case "S":
      return `${n}s`;
    case "D":
      return n === 1 ? "D" : `${n}D`;
    case "W":
      return n === 1 ? "W" : `${n}W`;
    case "M":
      return n === 1 ? "M" : `${n}M`;
    default:
      if (n % 60 === 0) return `${n / 60}h`;
      return `${n}m`;
  }
}

/**
 * Parses what a user types on the chart into a Pine timeframe: `5` → `5`,
 * `1h` → `60`, `4H` → `240`, `d` → `1D`, `2w` → `2W`, `30s` → `30S`.
 * Returns null for anything else.
 */
export function parseTimeframe(input: string): string | null {
  const m = /^\s*(\d*)\s*([smhdwSMHDW]?)\s*$/.exec(input);
  if (!m) return null;
  const digits = m[1] ?? "";
  const unit = m[2] ?? "";
  if (digits === "" && unit === "") return null;
  const n = digits === "" ? 1 : Number(digits);
  if (!Number.isInteger(n) || n <= 0) return null;
  switch (unit) {
    case "":
    case "m":
      return n <= 1440 ? String(n) : null;
    case "h":
    case "H":
      return n <= 24 ? String(n * 60) : null;
    case "s":
    case "S":
      return n < 60 ? `${n}S` : null;
    case "d":
    case "D":
      return `${n}D`;
    case "w":
    case "W":
      return `${n}W`;
    case "M":
      return `${n}M`;
  }
  return null;
}

/** `BINANCE:BTCUSDT` → `{ provider: "BINANCE", ticker: "BTCUSDT" }`. */
export function splitSymbol(symbol: string): { provider: string; ticker: string } {
  const i = symbol.indexOf(":");
  return i < 0
    ? { provider: "", ticker: symbol }
    : { provider: symbol.slice(0, i), ticker: symbol.slice(i + 1) };
}

/** Data providers that prefix symbols, with their display names. */
const PROVIDER_NAMES: Record<string, string> = {
  BINANCE: "Binance",
  ALPACA: "Alpaca",
  YAHOO: "Yahoo",
  DATABENTO: "Databento",
  COINBASE: "Coinbase",
};

/**
 * The data provider a symbol names, for display: `YAHOO:NQ=F` → `Yahoo`.
 * Undefined for exchange symbols (`CME:NQ1!`, `NASDAQ:AAPL`), which the
 * server merges from several providers (docs/data-providers.md).
 */
export function symbolSource(symbol: string): string | undefined {
  return PROVIDER_NAMES[splitSymbol(symbol).provider];
}

/**
 * Where a symbol trades, for display: the prefix of an exchange symbol
 * (`CME:NQ1!` → `CME`), else the instrument's exchange (`NASDAQ` for
 * `YAHOO:AAPL`), else the provider's name.
 */
export function symbolExchange(symbol: string, exchange?: string): string {
  const { provider } = splitSymbol(symbol);
  if (!(provider in PROVIDER_NAMES)) return provider;
  return exchange || symbolSource(symbol) || provider;
}

/**
 * The exchange and, for provider symbols, the provider, for one line of
 * text: `["NASDAQ", "Yahoo"]`, `["CME"]`; the provider is left out when it
 * is the exchange (`BINANCE:BTCUSDT` → `["BINANCE"]`).
 */
export function symbolVenue(symbol: string, exchange?: string): string[] {
  const shown = symbolExchange(symbol, exchange);
  const source = symbolSource(symbol);
  return source && source.toLowerCase() !== shown.toLowerCase()
    ? [shown, source]
    : [shown];
}

/**
 * Index of the first provider symbol in search results that start with
 * exchange symbols (the server lists those first); -1 when the list has no
 * exchange symbols or no provider symbols, so no divider is needed.
 */
export function providerSectionStart(symbols: readonly string[]): number {
  const i = symbols.findIndex((s) => symbolSource(s) !== undefined);
  return i > 0 ? i : -1;
}

/** Decimals needed to show prices at `tickSize` (0.01 → 2, 0.00001 → 5, 0.25 → 2). */
export function decimalsForTick(tickSize: number | undefined): number {
  if (!tickSize || !Number.isFinite(tickSize) || tickSize <= 0) return 2;
  for (let d = 0; d <= 10; d++) {
    const scaled = tickSize * 10 ** d;
    if (Math.abs(scaled - Math.round(scaled)) < 1e-9 * Math.max(1, scaled)) return d;
  }
  return 10;
}

/** Decimals for a price without metadata: more for small numbers. */
export function autoDecimals(price: number): number {
  const a = Math.abs(price);
  if (a >= 1000) return 2;
  if (a >= 1) return 2;
  if (a >= 0.01) return 4;
  return 6;
}

const groupFormatters = new Map<number, Intl.NumberFormat>();

/** Price with a thin space as thousands separator, e.g. `97 412.30`. */
export function formatPrice(value: number, decimals = autoDecimals(value)): string {
  let f = groupFormatters.get(decimals);
  if (!f) {
    f = new Intl.NumberFormat("en-US", {
      minimumFractionDigits: decimals,
      maximumFractionDigits: decimals,
    });
    groupFormatters.set(decimals, f);
  }
  return f.format(value).replaceAll(",", " ").replace("-", "−");
}

/** Signed change, e.g. `+1.24` / `−0.50`. */
export function formatChange(value: number, decimals: number): string {
  const sign = value > 0 ? "+" : value < 0 ? "−" : "";
  return sign + formatPrice(Math.abs(value), decimals);
}

/** Signed percent with two decimals, e.g. `+1.29%`. */
export function formatPercent(value: number): string {
  const sign = value > 0 ? "+" : value < 0 ? "−" : "";
  return `${sign}${Math.abs(value).toFixed(2)}%`;
}

/** Compact volume: `1234` → `1.23K`, `5.6e6` → `5.6M`. */
export function formatVolume(value: number): string {
  const a = Math.abs(value);
  if (a >= 1e9) return `${trim(value / 1e9)}B`;
  if (a >= 1e6) return `${trim(value / 1e6)}M`;
  if (a >= 1e3) return `${trim(value / 1e3)}K`;
  return trim(value);
}

function trim(v: number): string {
  return v.toFixed(2).replace(/\.?0+$/, "");
}
