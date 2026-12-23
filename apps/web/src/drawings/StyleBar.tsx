// Floating toolbar for the selected drawing: the settings its kind has (the engine
// says which, `kindInfo`), lock and delete. While a drawing with several points is
// being created it says what to do next. On phones (`touch`) it sits at the bottom
// of the chart with 44 px targets.
import {
  For,
  Show,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  type JSX,
} from "solid-js";
import Icon from "../ui/Icon";
import DrawingTemplates from "./DrawingTemplates";
import {
  ColorGrid,
  FillPopover,
  LevelsPopover,
  PositionPopover,
  swatchStyle,
} from "./StylePopovers";
import {
  cancelDrawing,
  deleteSelected,
  deselectDrawing,
  drawingProgress,
  editText,
  finishDrawing,
  kindInfo,
  patchSelected,
  selectedDrawing,
  selectedIsLocked,
} from "./store";
import {
  FONT_SIZES,
  HIGHLIGHTER_WIDTHS,
  LINE_STYLES,
  LINE_WIDTHS,
  progressHint,
  toolInfo,
} from "./tools";
import type { DrawingOption, LineStyle } from "./types";
import "./drawings.css";

type Pop =
  | "templates"
  | "color"
  | "fill"
  | "width"
  | "style"
  | "font"
  | "levels"
  | "position"
  | undefined;

const DASH: Record<LineStyle, string | undefined> = {
  solid: undefined,
  dashed: "4 3",
  dotted: "1 3",
};

function LinePreview(props: { width?: number; dash?: LineStyle }) {
  return (
    <svg width="28" height="12" viewBox="0 0 28 12" aria-hidden="true">
      <line
        x1="2"
        y1="6"
        x2="26"
        y2="6"
        stroke="currentColor"
        stroke-width={props.width ?? 1.5}
        stroke-dasharray={DASH[props.dash ?? "solid"]}
        stroke-linecap={props.dash === "dotted" ? "round" : "butt"}
      />
    </svg>
  );
}

/** What to click next, for drawings with more than two points. */
function CreationHint(props: { touch?: boolean; text: string; canFinish: boolean }) {
  onMount(() => {
    const key = (e: KeyboardEvent) => {
      const t = e.target;
      if (e.key !== "Enter" || !drawingProgress()?.canFinish) return;
      if (t instanceof HTMLElement && t.closest("input, textarea, select, button, a"))
        return;
      e.preventDefault();
      finishDrawing();
    };
    document.addEventListener("keydown", key);
    onCleanup(() => document.removeEventListener("keydown", key));
  });
  return (
    <div class="dsb" classList={{ touch: props.touch }} role="status">
      <span class="dsb-hint">{props.text}</span>
      <Show when={props.canFinish}>
        <button
          type="button"
          class="dsb-btn dsb-text"
          title="Finish (Enter)"
          onClick={finishDrawing}
        >
          Done
        </button>
      </Show>
      <button
        type="button"
        class="dsb-btn"
        aria-label="Cancel"
        title="Cancel (Esc)"
        onClick={cancelDrawing}
      >
        <Icon name="close" />
      </button>
    </div>
  );
}

export default function StyleBar(props: { touch?: boolean }) {
  const hint = () => {
    const p = drawingProgress();
    const text = p && progressHint(p, props.touch);
    return text ? { text, canFinish: p.canFinish } : undefined;
  };
  return (
    <Show when={hint()} fallback={<SelectedStyle touch={props.touch} />}>
      {(h) => (
        <CreationHint touch={props.touch} text={h().text} canFinish={h().canFinish} />
      )}
    </Show>
  );
}

function SelectedStyle(props: { touch?: boolean }) {
  const [pop, setPop] = createSignal<Pop>();
  const toggle = (p: Pop) => setPop(pop() === p ? undefined : p);
  // Every edit replaces the drawing object; only another drawing closes the popover.
  const id = createMemo(() => selectedDrawing()?.id);
  createEffect(on(id, () => setPop(undefined)));
  /** A button that opens a popover under (on phones: over) it. */
  const popButton = (
    id: NonNullable<Pop>,
    label: string,
    face: () => JSX.Element,
    body: () => JSX.Element,
  ) => (
    <div class="dsb-item">
      <button
        type="button"
        class="dsb-btn"
        aria-label={label}
        aria-expanded={pop() === id}
        title={label}
        disabled={selectedDrawing()?.locked}
        onClick={() => toggle(id)}
      >
        {face()}
      </button>
      <Show when={pop() === id && !selectedDrawing()?.locked}>
        <div class="dsb-pop" role="group" aria-label={label}>
          {body()}
        </div>
      </Show>
    </div>
  );
  return (
    <Show when={selectedDrawing()}>
      {(d) => {
        const info = () => kindInfo(d().kind);
        const has = (o: DrawingOption) => info()?.options.includes(o) ?? false;
        const widths = () =>
          d().kind === "highlighter" ? HIGHLIGHTER_WIDTHS : LINE_WIDTHS;
        const color = () => d().style.color ?? null;
        return (
          <div
            class="dsb"
            classList={{ touch: props.touch }}
            role="toolbar"
            aria-label={`${toolInfo(d().kind)?.label ?? "Drawing"} style`}
          >
            <div class="dsb-item">
              <button
                type="button"
                class="dsb-btn"
                aria-label="Templates"
                aria-expanded={pop() === "templates"}
                title="Templates"
                disabled={selectedIsLocked()}
                onClick={() => toggle("templates")}
              >
                <Icon name="templates" />
              </button>
              <Show when={pop() === "templates" && !selectedIsLocked()}>
                <Show
                  when={props.touch}
                  fallback={
                    <div class="dsb-pop" role="group" aria-label="Templates">
                      <DrawingTemplates
                        kind={d().kind}
                        onClose={() => setPop(undefined)}
                      />
                    </div>
                  }
                >
                  <DrawingTemplates
                    sheet
                    kind={d().kind}
                    onClose={() => setPop(undefined)}
                  />
                </Show>
              </Show>
            </div>
            <Show when={has("color")}>
              {popButton(
                "color",
                "Colour",
                () => (
                  <span
                    class="dsb-swatch"
                    classList={{ auto: color() === null }}
                    style={swatchStyle(d().style.color, info())}
                  />
                ),
                () => (
                  <ColorGrid
                    label="Colour"
                    value={color()}
                    auto="Default colour (follows the theme)"
                    info={info()}
                    onPick={(c) => {
                      // null deletes the key in a merge patch: back to the theme's.
                      patchSelected({ style: { color: c } });
                      setPop(undefined);
                    }}
                  />
                ),
              )}
            </Show>
            <Show when={has("fill")}>
              {popButton(
                "fill",
                "Fill",
                () => (
                  <Icon name="d-fill" />
                ),
                () => (
                  <FillPopover drawing={d()} info={info()} />
                ),
              )}
            </Show>

            <Show when={has("line")}>
              <div class="dsb-item">
                <button
                  type="button"
                  class="dsb-btn"
                  aria-label="Line width"
                  title="Line width"
                  aria-expanded={pop() === "width"}
                  disabled={d().locked}
                  onClick={() => toggle("width")}
                >
                  <LinePreview width={Math.min(10, d().style.width ?? 1)} />
                  <span class="dsb-num">{d().style.width ?? 1}px</span>
                </button>
                <Show when={pop() === "width"}>
                  <div class="dsb-pop dsb-list" role="listbox" aria-label="Line width">
                    <For each={widths()}>
                      {(w) => (
                        <button
                          type="button"
                          role="option"
                          aria-selected={(d().style.width ?? 1) === w}
                          classList={{ on: (d().style.width ?? 1) === w }}
                          onClick={() => {
                            patchSelected({ style: { width: w } });
                            setPop(undefined);
                          }}
                        >
                          <LinePreview width={Math.min(10, w)} />
                          <span>{w}px</span>
                        </button>
                      )}
                    </For>
                  </div>
                </Show>
              </div>
              <div class="dsb-item">
                <button
                  type="button"
                  class="dsb-btn"
                  aria-label="Line style"
                  title="Line style"
                  aria-expanded={pop() === "style"}
                  disabled={d().locked}
                  onClick={() => toggle("style")}
                >
                  <LinePreview dash={d().style.lineStyle ?? "solid"} width={1.5} />
                </button>
                <Show when={pop() === "style"}>
                  <div class="dsb-pop dsb-list" role="listbox" aria-label="Line style">
                    <For each={LINE_STYLES}>
                      {(s) => (
                        <button
                          type="button"
                          role="option"
                          aria-selected={(d().style.lineStyle ?? "solid") === s}
                          classList={{ on: (d().style.lineStyle ?? "solid") === s }}
                          onClick={() => {
                            patchSelected({ style: { lineStyle: s } });
                            setPop(undefined);
                          }}
                        >
                          <LinePreview dash={s} width={1.5} />
                          <span>{s[0]!.toUpperCase() + s.slice(1)}</span>
                        </button>
                      )}
                    </For>
                  </div>
                </Show>
              </div>
            </Show>

            <Show when={has("extend")}>
              <button
                type="button"
                class="dsb-btn dsb-text"
                aria-pressed={!!d().style.extendLeft}
                classList={{ on: !!d().style.extendLeft }}
                title="Extend left"
                disabled={d().locked}
                onClick={() =>
                  patchSelected({ style: { extendLeft: !d().style.extendLeft } })
                }
              >
                ←
              </button>
              <button
                type="button"
                class="dsb-btn dsb-text"
                aria-pressed={!!d().style.extendRight}
                classList={{ on: !!d().style.extendRight }}
                title="Extend right"
                disabled={d().locked}
                onClick={() =>
                  patchSelected({ style: { extendRight: !d().style.extendRight } })
                }
              >
                →
              </button>
            </Show>

            <Show when={has("levels")}>
              {popButton(
                "levels",
                "Levels",
                () => (
                  <Icon name="d-levels" />
                ),
                () => (
                  <LevelsPopover drawing={d()} info={info()} />
                ),
              )}
            </Show>
            <Show when={has("position")}>
              {popButton(
                "position",
                "Account and risk",
                () => (
                  <>
                    <Icon name="gear" />
                    <span>Account</span>
                  </>
                ),
                () => (
                  <PositionPopover drawing={d()} />
                ),
              )}
            </Show>
            <Show when={has("closed")}>
              <button
                type="button"
                class="dsb-btn"
                aria-label="Closed shape"
                aria-pressed={!!d().style.closed}
                classList={{ on: !!d().style.closed }}
                title="Closed shape"
                disabled={d().locked}
                onClick={() => patchSelected({ style: { closed: !d().style.closed } })}
              >
                <Icon name="d-closed" />
              </button>
            </Show>
            <Show when={has("labels")}>
              <button
                type="button"
                class="dsb-btn"
                aria-label="Labels"
                aria-pressed={!d().style.hideLabels}
                classList={{ on: !d().style.hideLabels }}
                title={d().style.hideLabels ? "Show labels" : "Hide labels"}
                disabled={d().locked}
                onClick={() =>
                  patchSelected({ style: { hideLabels: !d().style.hideLabels } })
                }
              >
                <Icon name="d-labels" />
              </button>
            </Show>

            <Show when={has("text")}>
              <div class="dsb-item">
                <button
                  type="button"
                  class="dsb-btn dsb-text"
                  aria-label="Font size"
                  title="Font size"
                  aria-expanded={pop() === "font"}
                  disabled={d().locked}
                  onClick={() => toggle("font")}
                >
                  {d().style.fontSize ?? 14}
                </button>
                <Show when={pop() === "font"}>
                  <div class="dsb-pop dsb-list" role="listbox" aria-label="Font size">
                    <For each={FONT_SIZES}>
                      {(f) => (
                        <button
                          type="button"
                          role="option"
                          aria-selected={(d().style.fontSize ?? 14) === f}
                          classList={{ on: (d().style.fontSize ?? 14) === f }}
                          onClick={() => {
                            patchSelected({ style: { fontSize: f } });
                            setPop(undefined);
                          }}
                        >
                          <span>{f}</span>
                        </button>
                      )}
                    </For>
                  </div>
                </Show>
              </div>
              <button
                type="button"
                class="dsb-btn"
                aria-label="Edit text"
                title="Edit text"
                disabled={d().locked}
                onClick={() => editText(d().id)}
              >
                <Icon name="edit" />
              </button>
            </Show>

            <span class="dsb-sep" />
            <button
              type="button"
              class="dsb-btn"
              aria-label={d().locked ? "Unlock" : "Lock"}
              aria-pressed={d().locked}
              classList={{ on: d().locked }}
              title={d().locked ? "Unlock" : "Lock"}
              onClick={() => patchSelected({ locked: !d().locked })}
            >
              <Icon name={d().locked ? "lock" : "unlock"} />
            </button>
            <button
              type="button"
              class="dsb-btn"
              aria-label="Delete"
              title={d().locked ? "Unlock the drawing to delete it" : "Delete"}
              disabled={d().locked}
              onClick={deleteSelected}
            >
              <Icon name="trash" />
            </button>
            <Show when={props.touch}>
              <button
                type="button"
                class="dsb-btn"
                aria-label="Done"
                title="Done"
                onClick={deselectDrawing}
              >
                <Icon name="check" />
              </button>
            </Show>
          </div>
        );
      }}
    </Show>
  );
}
