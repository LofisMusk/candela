// The larger popovers of the style bar: fill, levels, and a position's account.
import { For, Index, Show, createSignal, type JSX } from "solid-js";
import Icon from "../ui/Icon";
import {
  MAX_LEVELS,
  addLevel,
  formatLevel,
  levelsOf,
  opacityOf,
  parseNumber,
  removeLevel,
  setLevel,
  withOpacity,
} from "./levels";
import { patchSelected } from "./store";
import { DRAWING_COLORS } from "./tools";
import type { DrawingJson, FibLevel, KindInfo, PositionSettings } from "./types";

/** The drawing's own colour as a swatch style; the theme's when it has none. */
export const swatchStyle = (color: string | undefined, info?: KindInfo) => ({
  background: color ? color.slice(0, 7) : `var(--c-${info?.defaultColor ?? "accent"})`,
});

/** The colour grid; `null` is "no own colour". */
export function ColorGrid(props: {
  label: string;
  value: string | null;
  auto: string;
  info?: KindInfo;
  onPick: (color: string | null) => void;
  /** More swatches before the colours. */
  children?: JSX.Element;
}) {
  const same = (c: string | null) =>
    c === null
      ? props.value === null
      : props.value?.slice(0, 7).toUpperCase() === c.slice(0, 7);
  return (
    <div class="dsb-colors" role="listbox" aria-label={props.label}>
      {props.children}
      <For each={DRAWING_COLORS}>
        {(c) => (
          <button
            type="button"
            role="option"
            aria-selected={same(c)}
            aria-label={c?.slice(0, 7) ?? props.auto}
            title={c?.slice(0, 7) ?? props.auto}
            class="dsb-swatch"
            classList={{ auto: c === null, on: same(c) }}
            style={swatchStyle(c ?? undefined, props.info)}
            onClick={() => props.onPick(c)}
          />
        )}
      </For>
    </div>
  );
}

/** Fill colour and opacity; opacity 0 is "no fill". */
export function FillPopover(props: { drawing: DrawingJson; info?: KindInfo }) {
  const own = () => props.drawing.style.fillColor;
  const opacity = () => {
    const c = own();
    return c ? opacityOf(c) : (props.info?.fillOpacity ?? 0.2);
  };
  // The fill without its own colour is the drawing's; a slider needs a real one.
  const base = () => {
    const c = own() ?? props.drawing.style.color;
    if (c) return c;
    const name = `--c-${props.info?.fillOpacity === 1 ? "bg-chart" : "accent"}`;
    const css = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    return /^#[0-9a-f]{6}/i.test(css) ? css.slice(0, 7).toUpperCase() : "#2962FF";
  };
  const set = (c: string | null) => patchSelected({ style: { fillColor: c } });
  const off = () => opacity() === 0;
  return (
    <>
      <ColorGrid
        label="Fill colour"
        value={off() ? "" : (own() ?? null)}
        auto="Default fill"
        info={props.info}
        onPick={(c) => set(c && withOpacity(c, opacity() || 0.2))}
      >
        <button
          type="button"
          role="option"
          class="dsb-swatch none"
          classList={{ on: off() }}
          aria-selected={off()}
          aria-label="No fill"
          title="No fill"
          onClick={() => set(withOpacity(base(), 0))}
        />
      </ColorGrid>
      <label class="dsb-field">
        <span>Opacity</span>
        <input
          type="range"
          min="0"
          max="100"
          step="5"
          value={Math.round(opacity() * 100)}
          onChange={(e) => set(withOpacity(base(), Number(e.currentTarget.value) / 100))}
        />
        <span class="dsb-num">{Math.round(opacity() * 100)}%</span>
      </label>
    </>
  );
}

/** Which levels are shown, their values and colours. */
export function LevelsPopover(props: { drawing: DrawingJson; info?: KindInfo }) {
  const [coloring, setColoring] = createSignal<number>();
  const list = () => levelsOf(props.drawing.style.levels, props.info?.levels ?? []);
  const save = (levels: FibLevel[] | null) => patchSelected({ style: { levels } });
  const own = () => props.drawing.style.color;
  return (
    <>
      <div class="dsb-levels">
        <Index each={list()}>
          {(l, i) => (
            <div class="dsb-level">
              <input
                type="checkbox"
                aria-label={`Show level ${formatLevel(l().value)}`}
                checked={l().visible !== false}
                onChange={(e) =>
                  save(setLevel(list(), i, { visible: e.currentTarget.checked }))
                }
              />
              <input
                type="text"
                inputmode="decimal"
                aria-label={`Level ${i + 1}`}
                value={formatLevel(l().value)}
                onChange={(e) => {
                  const v = parseNumber(e.currentTarget.value);
                  if (v === undefined) e.currentTarget.value = formatLevel(l().value);
                  else save(setLevel(list(), i, { value: v }));
                }}
              />
              <button
                type="button"
                class="dsb-swatch"
                aria-label={`Colour of level ${formatLevel(l().value)}`}
                aria-expanded={coloring() === i}
                title="Colour"
                style={swatchStyle(l().color ?? own(), props.info)}
                onClick={() => setColoring(coloring() === i ? undefined : i)}
              />
              <button
                type="button"
                class="dsb-mini"
                aria-label={`Remove level ${formatLevel(l().value)}`}
                title="Remove"
                onClick={() => {
                  setColoring(undefined);
                  save(removeLevel(list(), i));
                }}
              >
                <Icon name="close" size={14} />
              </button>
              <Show when={coloring() === i}>
                <ColorGrid
                  label={`Colour of level ${formatLevel(l().value)}`}
                  value={l().color ?? null}
                  auto="Same as the drawing"
                  info={props.info}
                  onPick={(c) => {
                    setColoring(undefined);
                    save(setLevel(list(), i, { color: c ?? undefined }));
                  }}
                />
              </Show>
            </div>
          )}
        </Index>
      </div>
      <div class="dsb-foot">
        <button
          type="button"
          disabled={list().length >= MAX_LEVELS}
          onClick={() => save(addLevel(list()))}
        >
          Add level
        </button>
        <button
          type="button"
          disabled={!props.drawing.style.levels}
          onClick={() => {
            setColoring(undefined);
            save(null);
          }}
        >
          Reset
        </button>
      </div>
    </>
  );
}

const DEFAULT_POSITION: PositionSettings = {
  accountSize: 10_000,
  risk: 1,
  riskUnit: "percent",
};

/** Account size and risk; the engine works out the quantity from them. */
export function PositionPopover(props: { drawing: DrawingJson }) {
  const p = () => ({ ...DEFAULT_POSITION, ...props.drawing.position });
  const save = (patch: Partial<PositionSettings>) =>
    patchSelected({ position: { ...p(), ...patch } });
  const number = (label: string, key: "accountSize" | "risk") => (
    <input
      type="text"
      inputmode="decimal"
      aria-label={label}
      value={String(p()[key])}
      onChange={(e) => {
        const v = parseNumber(e.currentTarget.value);
        if (v === undefined || v < 0) e.currentTarget.value = String(p()[key]);
        else save({ [key]: v });
      }}
    />
  );
  return (
    <div class="dsb-form">
      <label class="dsb-field">
        <span>Account size</span>
        {number("Account size", "accountSize")}
      </label>
      <div class="dsb-field">
        <span>Risk</span>
        {number("Risk", "risk")}
        <select
          aria-label="Risk unit"
          value={p().riskUnit}
          onChange={(e) =>
            save({ riskUnit: e.currentTarget.value as PositionSettings["riskUnit"] })
          }
        >
          <option value="percent">%</option>
          <option value="amount">amount</option>
        </select>
      </div>
      <p>For planning only. No order is placed.</p>
    </div>
  );
}
