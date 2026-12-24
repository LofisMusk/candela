// Icons Lucide does not have, drawn for this project by Lucide's rules so that the
// two sets look like one: 24 px grid, 2 px stroke, round caps and joins, about 1 px
// of padding, 2 px between separate shapes, no fills except
// a solid candle. Points of a drawing are
// circles of radius 2 (as in Lucide's `spline`), a chart type stands on the axis of
// Lucide's `chart-line`. Never copied from other products (docs/design.md).

/** The axis of Lucide's chart icons. */
const AXIS = '<path d="M3 3v16a2 2 0 0 0 2 2h16"/>';
const FRAME = '<rect width="18" height="18" x="3" y="3" rx="2"/>';

const path = (d: string) => `<path d="${d}"/>`;
const node = (cx: number, cy: number) => `<circle cx="${cx}" cy="${cy}" r="2"/>`;
const box = (x: number, y: number, w: number, h: number) =>
  `<rect width="${w}" height="${h}" x="${x}" y="${y}" rx="1"/>`;
/** A solid candle body. Filled, as Lucide fills the hole of its `tag`: a second stroke would leave gaps. */
const solid = (x: number, y: number, w: number, h: number) =>
  box(x, y, w, h).replace("/>", ' fill="currentColor"/>');

/** The end of the segment from `a` to `b` that touches the circle around `a`. */
function edge(a: number[], b: number[]): string {
  const [ax, ay, bx, by] = [a[0]!, a[1]!, b[0]!, b[1]!];
  const k = 2 / Math.hypot(bx - ax, by - ay);
  const at = (from: number, to: number) => +(from + (to - from) * k).toFixed(2);
  return `${at(ax, bx)} ${at(ay, by)}`;
}
/** Points joined by lines that stop at each point's circle. */
const linked = (...points: [number, number][]) =>
  path(
    points
      .slice(1)
      .map((p, i) => `M${edge(points[i]!, p)}L${edge(p, points[i]!)}`)
      .join(""),
  ) + points.map(([x, y]) => node(x, y)).join("");

/** The crossbar and the outer prongs all pitchforks share. */
const PRONGS = "M8 8 16 16M8 8 13 3M16 16 21 11";

export const OWN = {
  /** The watchlist: a list of the symbols the user picked. */
  list: path(
    "M3 5h18M3 12h5M3 19h5M16 9.9l1.53 3.5 3.8.37-2.87 2.53.84 3.73L16 18.1l-3.3 1.93.84-3.73-2.87-2.53 3.8-.37z",
  ),

  // ---- layouts, in the frame of Lucide's `columns-2` ----
  /** One chart: the frame with a price line, so it does not read as a bare square. */
  "layout-1": FRAME + path("m7 14 3-3 3 3 4-5"),
  "layout-3": FRAME + path("M12 3v18M12 12h9"),

  /** A candle under the pointer: pick the bar the replay starts from. */
  "pick-bar":
    path("M6 2v4M6 16v4") +
    box(3, 6, 6, 10) +
    path(
      "M12.034 12.681a.498.498 0 0 1 .647-.647l9 3.5a.5.5 0 0 1-.033.943l-3.444 1.068a1 1 0 0 0-.66.66l-1.067 3.443a.5.5 0 0 1-.943.033z",
    ),

  // ---- chart types ----
  /** One hollow and one solid candle. */
  "ct-hollow":
    AXIS + path("M9 5v4M9 15v2M17 3v2M17 13v3") + box(7, 9, 4, 6) + solid(15, 5, 4, 8),
  "ct-bars": AXIS + path("M10 6v11M7 14h3M10 9h3M18 3v11M15 11h3M18 6h3"),
  "ct-high-low": AXIS + path("M8 10v7M13 4v8M18 7v7"),
  "ct-markers": AXIS + linked([9, 14], [14, 7], [20, 12]),
  "ct-step": AXIS + path("M7 16h4v-5h5V6h5"),
  "ct-baseline": AXIS + path("M7 10h.01M21 10h.01M7 15c4 0 3-10 7-10s3 9 7 9"),
  /** Solid candles that climb without lower wicks. */
  "ct-heikin": AXIS + path("M9 7v3M17 3v2") + solid(7, 10, 4, 7) + solid(15, 5, 4, 8),
  "ct-renko": AXIS + box(7, 13, 5, 4) + box(12, 9, 5, 4) + box(17, 5, 4, 4),
  "ct-break":
    AXIS + box(7, 10, 5, 7) + box(12, 3, 5, 7) + path("M17 5h3a1 1 0 0 1 1 1v9"),
  "ct-kagi": AXIS + path("M7 17V7h5v7h5V3h4v7"),
  "ct-pnf":
    AXIS +
    path("m7 4 4 4M11 4 7 8M7 13l4 4M11 13l-4 4") +
    '<circle cx="18" cy="6" r="2.5"/><circle cx="18" cy="14" r="2.5"/>',

  /** The small marker on toolbar buttons that open a flyout, shown at 10 px. */
  corner: '<path d="M20 10v10H10z" fill="currentColor"/>',

  // ---- lines ----
  trend: linked([5, 19], [19, 5]),
  ray: node(5, 19) + path("M6.41 17.59 21 3"),
  extline:
    node(9, 15) +
    node(15, 9) +
    path("M3 21l4.59-4.59M10.41 13.59l3.18-3.18M16.41 7.59 21 3"),
  "d-info":
    node(5, 19) +
    path("M6.41 17.59 11 13M15 8h3") +
    '<rect width="9" height="10" x="12" y="3" rx="2"/>',
  "d-angle": path("M21 21H3L15 3M13 21a10 10 0 0 0-4.45-8.32"),
  hline: node(12, 12) + path("M3 12h7M14 12h7"),
  hray: node(5, 12) + path("M7 12h14"),
  vline: node(12, 12) + path("M12 3v7M12 14v7"),
  "d-cross": node(12, 12) + path("M12 3v7M12 14v7M3 12h7M14 12h7"),
  "d-channel": path("M3 14 14 3M10 21 21 10M7 17l2-2M11 13l2-2M15 9l2-2"),
  "d-flat": path("M3 13 21 4M3 20h18"),
  /** The line that fits a cloud of points. */
  "d-regression": path("M3 19 21 5M6 10h.01M11 7h.01M14 17h.01M19 14h.01"),
  "d-fork": node(4, 20) + path(PRONGS + "M5.41 18.59 21 3"),
  /** Schiff: the handle starts halfway up from the first point. */
  "d-fork-schiff": node(4, 20) + path("M8 5l8 13M8 5l13-2M16 18l5-1M4 14v-2l17-2"),
  /** Modified Schiff: halfway between the first two points. */
  "d-fork-mschiff": node(4, 20) + path("M8 5l8 13M8 5l13-2M16 18l5-1M8 13l13-3"),
  /** Inside: no handle, the median starts between the prongs. */
  "d-fork-inside": node(4, 20) + path(PRONGS + "M12 12l9-9"),

  // ---- Fibonacci and Gann ----
  /** The levels 0, 38.2, 61.8 and 100 % between the two points of the move. */
  fib: node(5, 20) + node(19, 4) + path("M3 4h14M3 10h18M3 14h18M7 20h14"),
  /** A move, its pullback and the levels beyond. */
  "d-fibext": path("m3 21 5-11 4 6h9M12 9h9M12 3h9"),
  "d-fibch": path("M3 10l7-7M3 15 15 3M5 21 21 5M13 21l8-8"),
  "d-fibtime": path("M3 3v18M7 3v18M13 3v18M21 3v18"),
  "d-fibfan": path("M3 21 19 3v18M3 21l16-10M3 21l16-4"),
  "d-gannfan": path("M3 3v18h18M3 21 21 3M3 21 12 3M3 21l18-9"),

  // ---- shapes ----
  "d-rotrect":
    '<rect width="17" height="10" x="3.5" y="7" rx="2" transform="rotate(-35 12 12)"/>',
  "d-path": path("m3 18 6-9 5 5 7-8M15 5.5l6 .5v6"),
  "d-polyline": linked([5, 5], [19, 8], [6, 15], [19, 20]),
  "d-arc": node(4, 18) + node(20, 18) + path("M4 16a8 10 0 0 1 16 0"),

  // ---- patterns ----
  /** Five linked points (XABCD). */
  pattern: linked([4, 19], [7, 5], [12, 13], [17, 5], [20, 19]),
  /** Four linked points (ABCD). */
  "d-abcd": linked([4, 19], [9, 7], [15, 16], [20, 5]),
  /** Three rising peaks, each marked. */
  "d-drives": path("m3 21 4-8 3 4 4-8 3 4 4-7M7 8h.01M14 4h.01M21 2h.01"),
  "d-hs": path("M3 21l3-8 3 4 3-13 3 13 3-4 3 8"),
  "d-tripat": path("M3 3l18 9L3 21M4 16 8 8l4 7 3-5"),
  /** Elliott impulse: five moves up. */
  "d-wave5": path("m3 21 4-9 3 4 5-10 2 4 4-7"),
  /** Elliott correction: three moves down. */
  "d-wave3": path("m3 3 6 12 5-7 7 13"),

  // ---- positions and ranges ----
  /** Target, entry and stop, with L or S in the zone of the profit. */
  "d-long": node(19, 4) + node(5, 15) + path("M3 4h14M7 15h14M3 20h18M10.5 7v4.5H14"),
  "d-short":
    node(5, 9) +
    node(19, 20) +
    path(
      "M3 4h18M7 9h14M3 20h14M14 12.7a1.5 1.2 0 0 0-1.5-.7h-1a1.25 1.25 0 0 0 0 2.5h1a1.25 1.25 0 0 1 0 2.5h-1a1.5 1.2 0 0 1-1.5-.7",
    ),
  "d-daterange": path("M3 3v18M21 3v18M7 12h10M14 9l3 3-3 3"),
  "d-pricerange": path("M3 3h18M3 21h18M12 17V7M9 10l3-3 3 3"),
  "d-dprange": FRAME + path("M16 16H8V8M5.5 10.5 8 8l2.5 2.5M13.5 13.5 16 16l-2.5 2.5"),
} satisfies Record<string, string>;
