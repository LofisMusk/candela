// The chart settings dialog: chart type with its settings, candle parts and colours,
// background, grid, crosshair and scale text. Every change shows on the chart at once
// (`lookPreview`); OK saves it, anything else brings the saved look back.
import {
  For,
  Match,
  Show,
  Switch,
  createMemo,
  createResource,
  createSignal,
  createUniqueId,
  onCleanup,
  type JSX,
} from "solid-js";
import { visibleQuote } from "./replay";
import { activeChart, chartLook, setChartLook, symbol, theme } from "../state/workspace";
import Modal from "../ui/Modal";
import { loadPine } from "./engine";
import {
  CHART_TYPE_GROUPS,
  DEFAULT_APPEARANCE,
  DEFAULT_TYPES,
  MAX_COUNT,
  isCount,
  isLevel,
  isSize,
  suggestedBoxSize,
  type Appearance,
  type BoxSize,
  type ChartLook,
  type ChartTypeId,
  type ColorKey,
  type TypeSettings,
} from "./look";
import "./chart.css";

const PARTS: {
  key: "body" | "border" | "wick";
  label: string;
  up: ColorKey;
  down: ColorKey;
}[] = [
  { key: "body", label: "Body", up: "bodyUp", down: "bodyDown" },
  { key: "border", label: "Borders", up: "borderUp", down: "borderDown" },
  { key: "wick", label: "Wick", up: "wickUp", down: "wickDown" },
];

/** A number that is applied while it is valid and marked while it is not. */
function NumberField(props: {
  id: string;
  value: number;
  valid: (v: number) => boolean;
  min: number;
  max?: number;
  whole?: boolean;
  hint: string;
  onChange: (v: number) => void;
}) {
  const [text, setText] = createSignal<string>();
  const bad = () => {
    const t = text();
    return t !== undefined && (t.trim() === "" || !props.valid(Number(t)));
  };
  return (
    <span class="cs-number">
      <input
        id={props.id}
        type="number"
        inputmode={props.whole ? "numeric" : "decimal"}
        min={props.min}
        max={props.max}
        step={props.whole ? 1 : "any"}
        value={text() ?? props.value}
        aria-invalid={bad()}
        aria-describedby={bad() ? `${props.id}-hint` : undefined}
        onInput={(e) => {
          setText(e.currentTarget.value);
          if (!bad()) props.onChange(Number(e.currentTarget.value));
        }}
        onChange={() => setText(undefined)}
      />
      <Show when={bad()}>
        <span id={`${props.id}-hint`} class="fm-hint">
          {props.hint}
        </span>
      </Show>
    </span>
  );
}

export default function ChartSettings(props: { sheet?: boolean; onClose: () => void }) {
  const [draft, setDraft] = createSignal<ChartLook>(chartLook());
  const id = createUniqueId();
  const { setLookPreview } = activeChart();
  const change = (look: ChartLook) => {
    setDraft(look);
    setLookPreview(look);
  };
  onCleanup(() => setLookPreview(undefined));

  const setAppearance = (patch: Partial<Appearance>) =>
    change({ ...draft(), appearance: { ...draft().appearance, ...patch } });
  const setType = <K extends keyof TypeSettings>(
    key: K,
    patch: Partial<TypeSettings[K]>,
  ) => {
    const types = draft().types;
    change({ ...draft(), types: { ...types, [key]: { ...types[key], ...patch } } });
  };

  // The theme's colours for the parts the user did not change.
  const [engine] = createResource(() => loadPine().catch(() => undefined));
  const colors = createMemo(() =>
    engine()?.appearanceColors(JSON.stringify(draft().appearance), theme()),
  );

  const Swatch = (p: { color: ColorKey; label: string; disabled?: boolean }) => (
    <input
      type="color"
      class="cs-swatch"
      aria-label={p.label}
      title={p.label}
      disabled={p.disabled}
      value={(
        draft().appearance[p.color] ??
        colors()?.[p.color] ??
        "#808080"
      ).toLowerCase()}
      onInput={(e) => setAppearance({ [p.color]: e.currentTarget.value })}
    />
  );
  const Row = (p: { label: string; for?: string; children: JSX.Element }) => (
    <div class="fm-row">
      <Show when={p.for} fallback={<span class="fm-label">{p.label}</span>}>
        <label for={p.for}>{p.label}</label>
      </Show>
      {p.children}
    </div>
  );
  const BoxRow = (p: {
    label: string;
    size: BoxSize;
    onChange: (s: BoxSize) => void;
  }) => {
    const fieldId = createUniqueId();
    // What to go back to when the kind is switched to and fro.
    let length = p.size.kind === "atr" ? p.size.length : 14;
    let value =
      p.size.kind === "fixed"
        ? p.size.value
        : suggestedBoxSize(visibleQuote(symbol())?.last);
    const atr = () => (p.size.kind === "atr" ? p.size : undefined);
    const fixed = () => (p.size.kind === "fixed" ? p.size : undefined);
    return (
      <>
        <Row label={p.label} for={`${fieldId}-kind`}>
          <select
            id={`${fieldId}-kind`}
            value={p.size.kind}
            onChange={(e) =>
              p.onChange(
                e.currentTarget.value === "fixed"
                  ? { kind: "fixed", value }
                  : { kind: "atr", length },
              )
            }
          >
            <option value="atr">ATR</option>
            <option value="fixed">Fixed</option>
          </select>
        </Row>
        <Show when={atr()}>
          {(s) => (
            <Row label="ATR length" for={fieldId}>
              <NumberField
                id={fieldId}
                value={s().length}
                valid={isCount}
                min={1}
                max={MAX_COUNT}
                whole
                hint={`A whole number from 1 to ${MAX_COUNT}`}
                onChange={(v) => p.onChange({ kind: "atr", length: (length = v) })}
              />
            </Row>
          )}
        </Show>
        <Show when={fixed()}>
          {(s) => (
            <Row label="Size (price)" for={fieldId}>
              <NumberField
                id={fieldId}
                value={s().value}
                valid={isSize}
                min={0}
                hint="A number above 0"
                onChange={(v) => p.onChange({ kind: "fixed", value: (value = v) })}
              />
            </Row>
          )}
        </Show>
      </>
    );
  };
  const CountRow = (p: {
    label: string;
    value: number;
    onChange: (v: number) => void;
  }) => {
    const fieldId = createUniqueId();
    return (
      <Row label={p.label} for={fieldId}>
        <NumberField
          id={fieldId}
          value={p.value}
          valid={isCount}
          min={1}
          max={MAX_COUNT}
          whole
          hint={`A whole number from 1 to ${MAX_COUNT}`}
          onChange={p.onChange}
        />
      </Row>
    );
  };

  const save = () => {
    setChartLook(draft());
    props.onClose();
  };

  return (
    <Modal
      title="Chart settings"
      mode={props.sheet ? "sheet" : "dialog"}
      width={400}
      clear
      class="cs-dialog"
      onClose={() => props.onClose()}
      footer={
        <>
          <button
            type="button"
            class="pd-btn"
            onClick={() =>
              change({
                type: draft().type,
                types: DEFAULT_TYPES,
                appearance: DEFAULT_APPEARANCE,
              })
            }
          >
            Reset to defaults
          </button>
          <span class="md-foot-gap" />
          <button type="button" class="pd-btn" onClick={() => props.onClose()}>
            Cancel
          </button>
          <button type="button" class="pd-btn primary" onClick={save}>
            OK
          </button>
        </>
      }
    >
      <form
        class="fm"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <Row label="Chart type" for={`${id}-type`}>
          <select
            id={`${id}-type`}
            onChange={(e) =>
              change({ ...draft(), type: e.currentTarget.value as ChartTypeId })
            }
          >
            <For each={CHART_TYPE_GROUPS.flat()}>
              {(t) => (
                <option value={t.id} selected={draft().type === t.id}>
                  {t.label}
                </option>
              )}
            </For>
          </select>
        </Row>
        <Switch>
          <Match when={draft().type === "baseline"}>
            <Row label="Level (% of height)" for={`${id}-level`}>
              <NumberField
                id={`${id}-level`}
                value={draft().types.baseline.level}
                valid={isLevel}
                min={0}
                max={100}
                hint="A number from 0 to 100"
                onChange={(level) => setType("baseline", { level })}
              />
            </Row>
          </Match>
          <Match when={draft().type === "renko"}>
            <BoxRow
              label="Box size"
              size={draft().types.renko.size}
              onChange={(size) => setType("renko", { size })}
            />
            <Row label="Wicks" for={`${id}-wicks`}>
              <input
                id={`${id}-wicks`}
                type="checkbox"
                checked={draft().types.renko.wicks}
                onChange={(e) => setType("renko", { wicks: e.currentTarget.checked })}
              />
            </Row>
          </Match>
          <Match when={draft().type === "lineBreak"}>
            <CountRow
              label="Number of lines"
              value={draft().types.lineBreak.lines}
              onChange={(lines) => setType("lineBreak", { lines })}
            />
          </Match>
          <Match when={draft().type === "kagi"}>
            <BoxRow
              label="Reversal"
              size={draft().types.kagi.reversal}
              onChange={(reversal) => setType("kagi", { reversal })}
            />
          </Match>
          <Match when={draft().type === "pointFigure"}>
            <BoxRow
              label="Box size"
              size={draft().types.pointFigure.size}
              onChange={(size) => setType("pointFigure", { size })}
            />
            <CountRow
              label="Reversal (boxes)"
              value={draft().types.pointFigure.reversal}
              onChange={(reversal) => setType("pointFigure", { reversal })}
            />
          </Match>
        </Switch>

        <h3 class="fm-section">Candles</h3>
        <For each={PARTS}>
          {(part) => (
            <div class="cs-row">
              <label class="fm-check">
                <input
                  type="checkbox"
                  checked={draft().appearance[part.key]}
                  onChange={(e) => setAppearance({ [part.key]: e.currentTarget.checked })}
                />
                {part.label}
              </label>
              <Swatch
                color={part.up}
                label={`${part.label}, rising`}
                disabled={!draft().appearance[part.key]}
              />
              <Swatch
                color={part.down}
                label={`${part.label}, falling`}
                disabled={!draft().appearance[part.key]}
              />
            </div>
          )}
        </For>

        <h3 class="fm-section">Chart</h3>
        <div class="cs-row">
          <span>Background</span>
          <Swatch color="background" label="Background" />
        </div>
        <div class="cs-row">
          <label class="fm-check">
            <input
              type="checkbox"
              checked={draft().appearance.grid}
              onChange={(e) => setAppearance({ grid: e.currentTarget.checked })}
            />
            Grid lines
          </label>
          <Swatch
            color="gridColor"
            label="Grid lines"
            disabled={!draft().appearance.grid}
          />
        </div>
        <div class="cs-row">
          <span>Crosshair</span>
          <Swatch color="crosshairColor" label="Crosshair" />
        </div>
        <div class="cs-row">
          <span>Scale text</span>
          <Swatch color="scaleTextColor" label="Scale text" />
        </div>
      </form>
    </Modal>
  );
}
