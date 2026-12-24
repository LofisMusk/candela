// The favorite drawing tools, floating over the chart area (desktop layout; docs/design.md).
// One bar for all charts. It is dragged by its handle, also with a finger or the arrow
// keys, folds up to a stub and lies or stands. Positions and wrapping: `barPlacement.ts`.
import { For, Show, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { isApple } from "../shortcuts/keymap";
import Icon from "../ui/Icon";
import { MARGIN, anchorAt, barGrid, place } from "./barPlacement";
import { favoriteTools, favoritesBar, setFavoritesBar } from "./favoritesStore";
import { activeTool, pickTool } from "./store";
import { withShortcut } from "./tools";
import "../ui/tooltip.css";
import "./favorites-bar.css";

/** The bar without its buttons and handle: separator, padding and border. */
const CHROME = 17;
/** Its padding and border alone, from edge to edge. */
const PADDING = 8;
/** The bar stands only where this many tools fit below each other. */
const MIN_STANDING = 3;
const SIZES = { mouse: { button: 30, handle: 16 }, touch: { button: 44, handle: 36 } };
/** One press of an arrow key moves the bar this far, with Shift by 1 px. */
const STEP = 16;

const ARROWS: Record<string, [x: number, y: number]> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};

export default function FavoritesBar() {
  return (
    <Show when={favoriteTools().length > 0}>
      <Bar />
    </Show>
  );
}

function Bar() {
  let bar!: HTMLDivElement;
  const [area, setArea] = createSignal({ width: 0, height: 0 });
  const [size, setSize] = createSignal({ width: 0, height: 0 });
  /** Where the bar is while it is dragged. */
  const [drag, setDrag] = createSignal<{ x: number; y: number }>();
  /** Where the tooltips open, so that they stay in the window (`favorites-bar.css`). */
  const [tips, setTips] = createSignal("");

  const coarse = matchMedia("(pointer: coarse)");
  const [touch, setTouch] = createSignal(coarse.matches);
  const onCoarse = () => setTouch(coarse.matches);
  coarse.addEventListener("change", onCoarse);
  onCleanup(() => coarse.removeEventListener("change", onCoarse));

  onMount(() => {
    const parent = bar.offsetParent as HTMLElement;
    const measure = () => {
      setArea({ width: parent.clientWidth, height: parent.clientHeight });
      setSize({ width: bar.offsetWidth, height: bar.offsetHeight });
    };
    measure();
    // Runs before the next paint, so the bar never shows outside the area.
    const observer = new ResizeObserver(measure);
    observer.observe(parent);
    observer.observe(bar);
    onCleanup(() => observer.disconnect());
  });

  const state = favoritesBar;
  const sizes = () => (touch() ? SIZES.touch : SIZES.mouse);
  const gridOf = (along: number, across: number) => {
    const { button, handle } = sizes();
    return barGrid(
      favoriteTools().length,
      button,
      along - 2 * MARGIN - CHROME - 2 * button - handle,
      across - 2 * MARGIN - PADDING,
    );
  };
  const standing = createMemo(() => gridOf(area().height, area().width));
  /** A chart area too low for a few tools below each other: the bar lies meanwhile. */
  const low = () => standing().perLine < Math.min(favoriteTools().length, MIN_STANDING);
  const vertical = () => state().vertical && !low();
  const grid = createMemo(() =>
    vertical() ? standing() : gridOf(area().width, area().height),
  );
  const turnLabel = () => {
    if (low()) return "Too little room to turn vertical";
    return vertical() ? "Turn horizontal" : "Turn vertical";
  };

  const at = createMemo(() => {
    const moved = drag();
    const [x, y] = moved
      ? [
          { side: "start", offset: moved.x } as const,
          { side: "start", offset: moved.y } as const,
        ]
      : [state().x, state().y];
    return {
      x: place(x, area().width, size().width),
      y: place(y, area().height, size().height),
    };
  });

  const moveTo = (x: number, y: number) =>
    setFavoritesBar({
      x: anchorAt(x, area().width, size().width),
      y: anchorAt(y, area().height, size().height),
    });

  /** The listeners of the drag under way. */
  let dragging: AbortController | undefined;
  /** Without `moveTo` before it the bar goes back to where it was. */
  const endDrag = () => {
    dragging?.abort();
    dragging = undefined;
    setDrag(undefined);
  };
  onCleanup(endDrag);

  const startDrag = (e: PointerEvent & { currentTarget: HTMLElement }) => {
    if (e.button !== 0 || dragging) return;
    const handle = e.currentTarget;
    const { signal } = (dragging = new AbortController());
    const from = at();
    const [startX, startY] = [e.clientX, e.clientY];
    const listen = (
      type: "pointermove" | "pointerup" | "lostpointercapture",
      fn: (ev: PointerEvent) => void,
    ) =>
      handle.addEventListener(
        type,
        (ev) => {
          if ((ev as PointerEvent).pointerId === e.pointerId) fn(ev as PointerEvent);
        },
        { signal },
      );
    listen("pointermove", (ev) =>
      setDrag({ x: from.x + ev.clientX - startX, y: from.y + ev.clientY - startY }),
    );
    listen("pointerup", () => {
      if (drag()) moveTo(at().x, at().y);
      endDrag();
    });
    // Taken away by the browser.
    listen("lostpointercapture", endDrag);
    window.addEventListener(
      "keydown",
      (ev) => {
        if (ev.key !== "Escape") return;
        ev.preventDefault();
        ev.stopImmediatePropagation();
        endDrag();
      },
      { signal, capture: true },
    );
    handle.setPointerCapture(e.pointerId);
  };

  const onHandleKey = (e: KeyboardEvent) => {
    const arrow = ARROWS[e.key];
    if (!arrow || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    e.stopPropagation();
    const step = e.shiftKey ? 1 : STEP;
    moveTo(at().x + arrow[0] * step, at().y + arrow[1] * step);
  };

  /** Tooltips open away from the nearest edges of the window. */
  const aimTips = (e: Event) => {
    const button = (e.target as Element).closest(".tip");
    if (!button) return;
    const r = button.getBoundingClientRect();
    const right = r.left + r.width / 2 > innerWidth / 2;
    const low = r.top + r.height / 2 > innerHeight / 2;
    setTips(
      vertical()
        ? right
          ? "left"
          : ""
        : `${low ? "above" : "below"} ${right ? "end" : ""}`,
    );
  };

  /** Which way the tools unfold: a bar at the right or the bottom edge grows from it. */
  const chevron = () => {
    const ends = (vertical() ? state().y : state().x).side === "end";
    if (vertical()) return { icon: "chev", class: ends ? "" : "flip" } as const;
    return { icon: ends ? "next" : "back", class: "" } as const;
  };

  return (
    <div
      ref={bar}
      class="fb"
      classList={{ vertical: vertical(), dragging: !!drag() }}
      role="group"
      aria-label="Favorite drawing tools"
      data-tips={tips()}
      style={{
        left: `${at().x}px`,
        top: `${at().y}px`,
        "--fb-button": `${sizes().button}px`,
        "--fb-handle": `${sizes().handle}px`,
      }}
      onPointerOver={aimTips}
      onFocusIn={aimTips}
    >
      <button
        type="button"
        class="fb-handle"
        aria-label="Move the favorites bar (arrow keys)"
        onPointerDown={startDrag}
        onKeyDown={onHandleKey}
      >
        <Icon name={vertical() ? "grip-h" : "grip"} size={16} />
      </button>
      <button
        type="button"
        class="fb-btn tip"
        aria-expanded={!state().collapsed}
        aria-label="Favorite drawing tools"
        data-tip={state().collapsed ? "Show favorite tools" : "Collapse"}
        onClick={() => setFavoritesBar({ collapsed: !state().collapsed })}
      >
        <Show when={!state().collapsed} fallback={<Icon name="star" />}>
          <Icon name={chevron().icon} class={chevron().class} />
        </Show>
      </button>
      <Show when={!state().collapsed}>
        <button
          type="button"
          class="fb-btn tip"
          aria-label={turnLabel()}
          data-tip={turnLabel()}
          disabled={low()}
          onClick={() => setFavoritesBar({ vertical: !vertical() })}
        >
          <Icon name="turn" />
        </button>
        <span class="fb-sep" />
        <div
          class="fb-tools"
          classList={{ scroll: grid().scroll }}
          style={{
            "--fb-line": grid().perLine,
            [vertical() ? "max-width" : "max-height"]:
              `${(vertical() ? area().width : area().height) - 2 * MARGIN - PADDING}px`,
          }}
        >
          <For each={favoriteTools()}>
            {(t) => {
              const on = () => activeTool() === t.tool;
              const label = withShortcut(t.label, t.shortcut, isApple);
              return (
                <button
                  type="button"
                  class="fb-btn"
                  // What scrolls would cut the tooltip off.
                  classList={{ active: on(), tip: !grid().scroll }}
                  title={grid().scroll ? label : undefined}
                  aria-label={t.label}
                  aria-pressed={on()}
                  data-tip={label}
                  onClick={() => pickTool(on() ? null : t.tool)}
                >
                  <Icon name={t.icon} />
                </button>
              );
            }}
          </For>
        </div>
      </Show>
    </div>
  );
}
