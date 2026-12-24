// Badges we draw ourselves for markets that have no logo: a stock index by the number
// in its name, a US Treasury future by the years of its bond (docs/data-providers.md,
// "Drawn badges"). Which symbol gets which badge is decided here and nowhere else. No
// imports, no DOM and no network, so it can be tested, a badge is there with the first
// frame, and a native app's generator can read the tables (as
// apps/linux/scripts/generate.mjs does with the icons).

export interface MarketBadge {
  text: string;
  /** The disc. White on it has a contrast of at least 4.5 (tested). */
  color: string;
}

interface Market extends MarketBadge {
  /** Futures on it: the exchange and the roots, micro contracts included. */
  futures?: { exchange: "CME" | "CBOT"; roots: readonly string[] };
  /** Yahoo's names of the index itself. */
  indices?: readonly string[];
}

const RATES = "#546070";

/**
 * One number stands for one index. Where two that Candela can show share it, only one
 * gets it and the other keeps its letter: 100 is the Nasdaq-100, not the FTSE; 30 the
 * Dow, not the Sensex; 40 the DAX, not the CAC; 50 the Euro Stoxx, not the Nifty. An
 * index without a number in its name keeps the letter too (^IXIC is the Nasdaq
 * Composite, not the 100), and so do grains: no drawing of ours tells corn from wheat
 * at 18 px.
 */
export const MARKETS: readonly Market[] = [
  // S&P 500
  {
    text: "500",
    color: "#C62828",
    futures: { exchange: "CME", roots: ["ES", "MES"] },
    indices: ["^GSPC", "^SPX"],
  },
  // Nasdaq-100
  {
    text: "100",
    color: "#1565C0",
    futures: { exchange: "CME", roots: ["NQ", "MNQ"] },
    indices: ["^NDX"],
  },
  // Dow Jones Industrial Average, 30 companies
  {
    text: "30",
    color: "#00737A",
    futures: { exchange: "CBOT", roots: ["YM", "MYM"] },
    indices: ["^DJI"],
  },
  // Russell 2000: four digits are not readable at 18 px
  {
    text: "2K",
    color: "#7A3EA8",
    futures: { exchange: "CME", roots: ["RTY", "M2K"] },
    indices: ["^RUT"],
  },
  // Nikkei 225
  {
    text: "225",
    color: "#AD1457",
    futures: { exchange: "CME", roots: ["NKD"] },
    indices: ["^N225"],
  },
  // DAX 40, Euro Stoxx 50, S&P/ASX 200
  { text: "40", color: "#8A5A00", indices: ["^GDAXI"] },
  { text: "50", color: "#3F51B5", indices: ["^STOXX50E"] },
  { text: "200", color: "#2E7D32", indices: ["^AXJO"] },
  // US Treasuries: the futures, and Cboe's yield indices
  {
    text: "2Y",
    color: RATES,
    futures: { exchange: "CBOT", roots: ["ZT"] },
  },
  {
    text: "5Y",
    color: RATES,
    futures: { exchange: "CBOT", roots: ["ZF"] },
    indices: ["^FVX"],
  },
  {
    text: "10Y",
    color: RATES,
    futures: { exchange: "CBOT", roots: ["ZN", "TN"] },
    indices: ["^TNX"],
  },
  {
    text: "30Y",
    color: RATES,
    futures: { exchange: "CBOT", roots: ["ZB", "UB"] },
    indices: ["^TYX"],
  },
];

/** By `^GSPC`, and by `CME ES`. */
const BADGES = new Map<string, MarketBadge>(
  MARKETS.flatMap((market) => [
    ...(market.indices ?? []).map((index) => [index, market] as const),
    ...(market.futures?.roots ?? []).map(
      (root) => [`${market.futures!.exchange} ${root}`, market] as const,
    ),
  ]),
);

/**
 * How a provider writes a future: the root, then which contract. The same spellings as
 * in crates/market/src/databento/catalog.rs and crates/market/src/exchange.rs.
 */
const CONTRACT = {
  /** `NQ1!`, behind the exchange */
  exchange: /^([A-Z0-9]+)[1-9]!$/,
  /** `ES.c.0`, `ESZ6` */
  databento: /^([A-Z0-9]+)(?:\.[cvn]\.[0-9]|[FGHJKMNQUVXZ][0-9])$/,
  /** `ES=F` */
  yahooFront: /^([A-Z0-9]+)=F$/,
  /** `ESZ26.CME` */
  yahooMonth: /^([A-Z0-9]+)[FGHJKMNQUVXZ][0-9]{2}\.(CME|CBT)$/,
};

/** The badge of a symbol; undefined for whatever is not certain. */
export function marketBadge(symbol: string): MarketBadge | undefined {
  const colon = symbol.indexOf(":");
  const provider = symbol.slice(0, Math.max(colon, 0));
  const ticker = symbol.slice(colon + 1);
  const future = (root: string | undefined, exchange?: string) =>
    exchange
      ? BADGES.get(`${exchange} ${root}`)
      : (BADGES.get(`CME ${root}`) ?? BADGES.get(`CBOT ${root}`));
  switch (provider) {
    case "CME":
    case "CBOT":
      return future(CONTRACT.exchange.exec(ticker)?.[1], provider);
    case "DATABENTO":
      return future(CONTRACT.databento.exec(ticker)?.[1]);
    case "YAHOO": {
      if (ticker.startsWith("^")) return BADGES.get(ticker);
      const month = CONTRACT.yahooMonth.exec(ticker);
      return month
        ? future(month[1], month[2] === "CBT" ? "CBOT" : "CME")
        : future(CONTRACT.yahooFront.exec(ticker)?.[1]);
    }
    default:
      return undefined;
  }
}

// ---- drawing ----

/** Side of the square a badge is drawn in; the disc fills it. */
export const BADGE_BOX = 36;
/** Line width of the characters, before `scale`. */
export const BADGE_STROKE = 3;

interface Glyph {
  /** Between the centre lines at its left and right edge. */
  width: number;
  /** Lines of `BADGE_STROKE`, butt caps. */
  lines: string;
  /** Filled: slanted strokes, so that they end level with the others. */
  solid?: string;
}

/** Centre lines run from 0 to 13, so with the stroke a character is 16 high. */
const TOP = -BADGE_STROKE / 2;
const BOTTOM = 13 + BADGE_STROKE / 2;

/** A straight stroke with horizontal ends. */
function slant(x1: number, y1: number, x2: number, y2: number): string {
  const [dx, dy] = [x2 - x1, y2 - y1];
  const half = ((BADGE_STROKE / 2) * Math.hypot(dx, dy)) / Math.abs(dy);
  const at = (x: number, y: number) => `${+x.toFixed(2)} ${y}`;
  return `M${at(x1 - half, y1)}L${at(x1 + half, y1)}L${at(x2 + half, y2)}L${at(x2 - half, y2)}z`;
}

/**
 * Our own narrow, heavy characters, drawn for 18 px: a font of the system would look
 * different on every device, and few have three digits that fit.
 */
export const GLYPHS: Record<string, Glyph> = {
  "0": {
    width: 6.2,
    lines: "M0 3.4A3.1 3.4 0 0 1 6.2 3.4V9.6A3.1 3.4 0 0 1 0 9.6z",
  },
  "1": { width: 3.4, lines: `M0 3.1L3.4 .4M3.4 ${TOP}V${BOTTOM}` },
  "2": {
    width: 6.2,
    lines: "M0 3.6V3.2A3.1 3.2 0 0 1 6.2 3.2C6.2 5.4 4.6 7 .4 12.6V13H7.4",
  },
  "3": {
    width: 6.2,
    lines:
      "M.1 3.1A3 3 0 0 1 3 0A2.95 2.95 0 0 1 3 6H1.9M3 6A3.2 3.5 0 0 1 3 13A3.1 3.2 0 0 1 -.1 9.8",
  },
  "4": {
    width: 7,
    lines: `M.2 9H8.2M5.4 5.2V${BOTTOM}`,
    solid: slant(4.6, TOP, 0.2, 10.5),
  },
  "5": {
    width: 6.2,
    lines:
      "M6.3 0H1V6.7M1.6 6C2 5.4 2.5 5 3.1 5A3.1 3.5 0 0 1 6.2 8.5V9.6A3.1 3.4 0 0 1 3.1 13A3.1 3 0 0 1 .1 10.6",
  },
  K: {
    width: 6.2,
    lines: `M0 ${TOP}V${BOTTOM}`,
    solid: slant(6.1, TOP, 0.9, 7.6) + slant(2.6, 4.6, 6.4, BOTTOM),
  },
  Y: {
    width: 6.2,
    lines: `M3.1 6V${BOTTOM}`,
    solid: slant(-0.2, TOP, 3.1, 7.6) + slant(6.4, TOP, 3.1, 7.6),
  },
};

/** Between the centre lines of two characters. */
const GAP = 5;

/** The characters of a badge as SVG, white, for a `BADGE_BOX` square. */
export function badgeMarkup(text: string): string {
  const glyphs = [...text].map((char) => GLYPHS[char]!);
  const width = glyphs.reduce((sum, g) => sum + g.width + GAP, -GAP);
  const scale = text.length > 2 ? 0.9 : 1.06;
  const num = (v: number) => String(+v.toFixed(3));
  let x = -width / 2;
  const drawn = glyphs.map((g) => {
    const solid = g.solid ? `<path d="${g.solid}" fill="#fff" stroke="none"/>` : "";
    const glyph = `<g transform="translate(${num(x)} -6.5)"><path d="${g.lines}"/>${solid}</g>`;
    x += g.width + GAP;
    return glyph;
  });
  return (
    `<g transform="translate(${BADGE_BOX / 2} ${BADGE_BOX / 2}) scale(${scale})" ` +
    `fill="none" stroke="#fff" stroke-width="${BADGE_STROKE}">${drawn.join("")}</g>`
  );
}
