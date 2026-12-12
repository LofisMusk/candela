// Floating toolbar for the selected drawing: colour, width, line style, extend,
// text, lock and delete. On phones (`touch`) it sits at the bottom of the chart
// with 44 px targets.
import { For, Show, createSignal } from "solid-js";
import Icon from "../ui/Icon";
import {
  deleteSelected,
  deselectDrawing,
  editText,
  patchSelected,
  selectedDrawing,
} from "./store";
import {
  DRAWING_COLORS,
  FONT_SIZES,
  LINE_STYLES,
  LINE_WIDTHS,
  canExtend,
  hasLine,
  toolInfo,
} from "./tools";
import type { LineStyle } from "./types";
import "./drawings.css";

type Pop = "color" | "width" | "style" | "font" | undefined;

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

export default function StyleBar(props: { touch?: boolean }) {
  const [pop, setPop] = createSignal<Pop>();
  const toggle = (p: Pop) => setPop(pop() === p ? undefined : p);
  return (
    <Show when={selectedDrawing()}>
      {(d) => {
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
                aria-label="Colour"
                aria-expanded={pop() === "color"}
                title="Colour"
                disabled={d().locked}
                onClick={() => toggle("color")}
              >
                <span
                  class="dsb-swatch"
                  classList={{ auto: color() === null }}
                  style={color() ? { background: color()!.slice(0, 7) } : undefined}
                />
              </button>
              <Show when={pop() === "color"}>
                <div class="dsb-pop dsb-colors" role="listbox" aria-label="Colour">
                  <For each={DRAWING_COLORS}>
                    {(c) => (
                      <button
                        type="button"
                        role="option"
                        aria-selected={color() === c}
                        aria-label={c ?? "Theme accent"}
                        title={c ? c.slice(0, 7) : "Theme accent (follows the theme)"}
                        class="dsb-swatch"
                        classList={{ auto: c === null, on: color() === c }}
                        style={c ? { background: c.slice(0, 7) } : undefined}
                        onClick={() => {
                          // null deletes the key in a merge patch: back to the accent.
                          patchSelected({ style: { color: c } });
                          setPop(undefined);
                        }}
                      />
                    )}
                  </For>
                </div>
              </Show>
            </div>

            <Show when={hasLine(d().kind)}>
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
                  <LinePreview width={d().style.width ?? 1} />
                  <span class="dsb-num">{d().style.width ?? 1}px</span>
                </button>
                <Show when={pop() === "width"}>
                  <div class="dsb-pop dsb-list" role="listbox" aria-label="Line width">
                    <For each={LINE_WIDTHS}>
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
                          <LinePreview width={w} />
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

            <Show when={canExtend(d().kind)}>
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

            <Show when={d().kind === "text"}>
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
