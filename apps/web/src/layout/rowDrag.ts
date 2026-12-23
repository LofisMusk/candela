// Dragging watchlist rows to another place, with the mouse, a pen or a finger. The mouse
// lifts a row once it has moved a little, a finger after a short hold, so clicks, taps and
// scrolling work as before. Where a row may go is decided in state/watchlist.ts.
import { createEffect, createSignal, on, onCleanup } from "solid-js";
import {
  blockSize,
  dropGaps,
  findAgain,
  moveToGap,
  staysPut,
  type WatchItem,
} from "../state/watchlist";

const HOLD_MS = 350;
const SLOP = { mouse: 4, touch: 8 };
/** The list scrolls while the pointer is this close to its edge (px) … */
const EDGE = 36;
/** … at most this fast (px per second). */
const MAX_SPEED = 900;

/** The gap whose edge is closest to `y`; `edges[gap]` is its position. */
export function nearestGap(
  edges: readonly number[],
  gaps: readonly number[],
  y: number,
): number {
  const distance = (gap: number) => Math.abs(edges[gap]! - y);
  return gaps.reduce((best, gap) => (distance(gap) < distance(best) ? gap : best));
}

/** Scroll speed (px per second, negative = up) for a pointer at `y`. */
export function scrollSpeed(y: number, top: number, bottom: number): number {
  const edge = Math.min(EDGE, (bottom - top) / 3);
  const speed = (depth: number) => MAX_SPEED * Math.min(depth / edge, 1);
  if (y < top + edge) return -speed(top + edge - y);
  if (y > bottom - edge) return speed(y - bottom + edge);
  return 0;
}

export interface RowDragOptions {
  list: () => WatchItem[];
  setList: (list: WatchItem[]) => void;
  /** A finger held a row and let go without moving it. */
  onHold?: (index: number, x: number, y: number) => void;
}

interface Press {
  id: number;
  /** The entry, as an index in `list`. */
  index: number;
  list: WatchItem[];
  touch: boolean;
  startX: number;
  startY: number;
  y: number;
  /** The pointer left the place where it was pressed. */
  moved: boolean;
  lifted: boolean;
  /** Ends the listeners and timers of this press. */
  done: AbortController;
}

/**
 * `attach` is the ref of the element whose first children are the rows, in the order of
 * the list. It has to be inside a positioned `.wl-drag`, which `line` is relative to.
 */
export function createRowDrag(o: RowDragOptions) {
  /** The rows being dragged. */
  const [block, setBlock] = createSignal<{ from: number; size: number }>();
  /** Where the insertion line is; undefined while a drop would change nothing. */
  const [line, setLine] = createSignal<number>();
  let rows!: HTMLElement;
  let press: Press | undefined;
  /** The click that a browser makes of the end of a drag is not for the row. */
  let swallowClick = false;

  const end = () => {
    press?.done.abort();
    press = undefined;
    setBlock(undefined);
    setLine(undefined);
  };

  /** Finds the gap under the pointer, moves the line there and returns the gap. */
  const aim = (p: Press): number => {
    const rects = [...rows.children]
      .slice(0, p.list.length)
      .map((row) => row.getBoundingClientRect());
    const edges = [...rects.map((r) => r.top), rects.at(-1)!.bottom];
    const gap = nearestGap(edges, dropGaps(p.list, p.index), p.y);
    const box = rows.closest(".wl-drag")!.getBoundingClientRect();
    setLine(
      staysPut(p.list, p.index, gap)
        ? undefined
        : Math.min(Math.max(edges[gap]! - box.top - 1, 0), box.height - 2),
    );
    return gap;
  };

  const showBlock = (p: Press) =>
    setBlock({ from: p.index, size: blockSize(p.list, p.index) });

  const lift = (p: Press) => {
    // Saves a section name being typed: its field goes by the index.
    const field = document.activeElement;
    if (field instanceof HTMLInputElement && rows.contains(field)) field.blur();
    if (press !== p) return;
    p.lifted = true;
    swallowClick = true;
    showBlock(p);
    aim(p);

    const scroller = rows.closest<HTMLElement>(".ds-panel-body, .ms-scroll")!;
    let [last, top, carry] = [performance.now(), scroller.scrollTop, 0];
    const step = (now: number) => {
      if (press !== p) return;
      const view = scroller.getBoundingClientRect();
      const speed = scrollSpeed(p.y, view.top, view.bottom);
      // Whole pixels, or slow scrolling is rounded away.
      carry = speed ? carry + (speed * Math.min(now - last, 50)) / 1000 : 0;
      const px = Math.trunc(carry);
      carry -= px;
      last = now;
      if (px) scroller.scrollTop += px;
      // Also after the wheel.
      if (scroller.scrollTop !== top) aim(p);
      top = scroller.scrollTop;
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  };

  const onDown = (e: PointerEvent) => {
    if (press || !e.isPrimary || e.button !== 0) return;
    swallowClick = false;
    const target = e.target as Element;
    if (target.closest("input, .wl-remove, .wl-list-remove")) return;
    const list = o.list();
    const index = [...rows.children].findIndex((row) => row.contains(target));
    if (index < 0 || index >= list.length) return;

    const done = new AbortController();
    const p: Press = {
      id: e.pointerId,
      index,
      list,
      touch: e.pointerType === "touch",
      startX: e.clientX,
      startY: e.clientY,
      y: e.clientY,
      moved: false,
      lifted: false,
      done,
    };
    press = p;
    if (p.touch) {
      const timer = setTimeout(() => lift(p), HOLD_MS);
      done.signal.addEventListener("abort", () => clearTimeout(timer));
    }

    const move = (ev: PointerEvent) => {
      if (ev.pointerId !== p.id) return;
      if (!p.touch && !ev.buttons) return end(); // released where we did not see it
      p.y = ev.clientY;
      const distance = Math.hypot(ev.clientX - p.startX, ev.clientY - p.startY);
      p.moved ||= distance > SLOP[p.touch ? "touch" : "mouse"];
      if (p.lifted) aim(p);
      else if (p.moved && p.touch)
        end(); // scrolling
      else if (p.moved) lift(p);
    };
    const up = (ev: PointerEvent) => {
      if (ev.pointerId !== p.id) return;
      if (!p.lifted) return end();
      const gap = aim(p);
      end();
      if (!p.moved) o.onHold?.(p.index, p.startX, p.startY);
      else if (!staysPut(p.list, p.index, gap))
        o.setList(moveToGap(p.list, p.index, gap));
    };
    const cancel = (ev: PointerEvent) => ev.pointerId === p.id && end();
    const key = (ev: KeyboardEvent) => {
      if (!p.lifted || ev.key !== "Escape") return;
      ev.preventDefault();
      ev.stopPropagation();
      end();
    };
    // On the window: the list may replace the pressed row, and a drag may leave the list.
    const { signal } = done;
    addEventListener("pointermove", move, { signal });
    addEventListener("pointerup", up, { signal });
    addEventListener("pointercancel", cancel, { signal });
    addEventListener("blur", end, { signal });
    addEventListener("keydown", key, { signal, capture: true });
  };

  // The list changed during a press (a menu, an import, another device): go on with the
  // same entry, or stop when it is gone. Runs after the rows have been updated.
  createEffect(
    on(
      o.list,
      (list) => {
        if (!press || press.list === list) return;
        const index = findAgain(press.list, press.index, list);
        if (index < 0) return end();
        Object.assign(press, { index, list });
        if (!press.lifted) return;
        showBlock(press);
        aim(press);
      },
      { defer: true },
    ),
  );

  const attach = (el: HTMLElement) => {
    rows = el;
    el.addEventListener("pointerdown", onDown);
    // Once a row is lifted the finger moves it and no longer scrolls the list.
    el.addEventListener("touchmove", (e) => press?.lifted && e.preventDefault(), {
      passive: false,
    });
    // A held finger also asks for the context menu (Android).
    el.addEventListener("contextmenu", (e) => {
      if (!press?.touch) return;
      e.preventDefault();
      e.stopPropagation();
    });
    el.addEventListener("dragstart", (e) => e.preventDefault());
    el.addEventListener(
      "click",
      (e) => {
        // `detail` is 0 for a click made with the keyboard.
        if (!swallowClick || !e.detail) return;
        swallowClick = false;
        e.preventDefault();
        e.stopPropagation();
      },
      { capture: true },
    );
  };
  onCleanup(end);

  return {
    attach,
    line,
    active: () => block() !== undefined,
    isDragged: (index: number) => {
      const b = block();
      return !!b && index >= b.from && index < b.from + b.size;
    },
  };
}
