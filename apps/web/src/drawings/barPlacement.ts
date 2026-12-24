// Where the favorites bar is in the chart area, and how its tools wrap. Pure and in px;
// one axis at a time, `start` is the left or the top.

/** The smallest gap between the bar and the edges of the chart area. */
export const MARGIN = 4;
/** A bar this close to the right or the bottom edge belongs to that edge. */
const NEAR = 96;

/**
 * The distance to one edge. A bar that belongs to the right or the bottom edge keeps its
 * distance to it when its size or the chart area changes, so it unfolds to the inside.
 */
export interface Anchor {
  side: "start" | "end";
  offset: number;
}

/** Position of a bar of `size` in an area of `area` that keeps it inside. */
export function place({ side, offset }: Anchor, area: number, size: number): number {
  const at = side === "start" ? offset : area - size - offset;
  // A bar larger than the area sticks out at the end: its handle is at the start.
  return Math.max(MARGIN, Math.min(at, area - size - MARGIN));
}

/** The anchor of a bar that was put at `at`. */
export function anchorAt(at: number, area: number, size: number): Anchor {
  const start = place({ side: "start", offset: at }, area, size);
  const end = area - size - start;
  return end < NEAR && end < start
    ? { side: "end", offset: Math.max(0, end) }
    : { side: "start", offset: start };
}

export interface BarGrid {
  /** Tools in one row, or in one column when the bar stands. */
  perLine: number;
  /** The rows do not all fit: they scroll. */
  scroll: boolean;
}

/**
 * How `count` square buttons of `size` wrap: `along` is the room in the direction of the
 * bar, `across` the room for its rows.
 */
export function barGrid(
  count: number,
  size: number,
  along: number,
  across: number,
): BarGrid {
  const fits = Math.max(1, Math.floor(along / size));
  const perLine = Math.max(1, Math.min(count, fits));
  return { perLine, scroll: Math.ceil(count / perLine) * size > across };
}
