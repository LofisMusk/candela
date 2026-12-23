import {
  For,
  Match,
  Show,
  Switch,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
} from "solid-js";
import { Portal } from "solid-js/web";
import Icon from "../ui/Icon";
import {
  choicesFor,
  effectiveValue,
  joinColor,
  layoutInputs,
  optionLabel,
  overridesFrom,
  parseNumberField,
  parseTimeField,
  splitColor,
  timeFieldText,
} from "./inputs";
import {
  chartIndicators,
  indicatorTitle,
  indicatorViews,
  recordChartIndicatorInputs,
  setChartIndicatorInputs,
} from "./store";
import type { PineInput, PineValue } from "./types";
import "./pine.css";

export interface IndicatorSettingsProps {
  uid: string;
  /** Full-screen sheet (phones). */
  sheet?: boolean;
  onClose: () => void;
}

/**
 * Indicator settings generated from the script's inputs. Changes apply to the
 * chart as you edit; Cancel restores what was there, OK keeps it.
 */
export default function IndicatorSettings(props: IndicatorSettingsProps) {
  let dialog!: HTMLDivElement;
  const ind = () => chartIndicators().find((i) => i.uid === props.uid);
  const state = () => indicatorViews()[props.uid]?.state;
  const inputs = createMemo(() => state()?.inputs ?? []);
  const original = { ...(ind()?.inputs ?? {}) };
  // However the settings are closed, what they changed is one undo step.
  const uid = props.uid;
  onCleanup(() => recordChartIndicatorInputs(uid, original));
  const [values, setValues] = createSignal<Record<string, PineValue>>({ ...original });
  const [errors, setErrors] = createSignal<Record<string, string>>({});
  /** What is typed in number fields, so "2." or "-" are not rewritten while typing. */
  const [texts, setTexts] = createSignal<Record<string, string>>({});

  onMount(() => {
    // On phones focusing a field would open the keyboard over the form.
    if (!props.sheet)
      (dialog.querySelector("input, select") as HTMLElement | null)?.focus();
  });

  const apply = (next: Record<string, PineValue>) => {
    setValues(next);
    setChartIndicatorInputs(props.uid, overridesFrom(inputs(), next));
  };
  const set = (input: PineInput, v: PineValue) => {
    const key = String(input.id);
    const { [key]: _, ...rest } = errors();
    setErrors(rest);
    apply({ ...values(), [key]: v });
  };
  const fail = (input: PineInput, msg: string) =>
    setErrors({ ...errors(), [String(input.id)]: msg });

  const value = (input: PineInput) => effectiveValue(input, values());

  const cancel = () => {
    setChartIndicatorInputs(props.uid, original);
    props.onClose();
  };
  const ok = () => props.onClose();
  const defaults = () => {
    setErrors({});
    setTexts({});
    apply({});
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
    } else if (e.key === "Enter" && (e.target as HTMLElement).tagName === "INPUT") {
      e.preventDefault();
      if (Object.keys(errors()).length === 0) ok();
    }
  };

  /** `compact`: inline rows; a colour gets a swatch and an opacity field, no slider. */
  const field = (input: PineInput, compact = false) => {
    const id = `pi-${props.uid}-${input.id}`;
    const choices = choicesFor(input);
    return (
      <Switch
        fallback={
          <input
            id={id}
            type="text"
            value={String(value(input) ?? "")}
            onInput={(e) => set(input, e.currentTarget.value)}
          />
        }
      >
        <Match when={input.kind === "bool"}>
          <input
            id={id}
            type="checkbox"
            checked={value(input) === true}
            onChange={(e) => set(input, e.currentTarget.checked)}
          />
        </Match>
        <Match when={choices}>
          {(list) => (
            <select
              id={id}
              value={JSON.stringify(value(input))}
              onChange={(e) => set(input, JSON.parse(e.currentTarget.value) as PineValue)}
            >
              <For each={list()}>
                {(v) => (
                  <option value={JSON.stringify(v)}>{optionLabel(input, v)}</option>
                )}
              </For>
            </select>
          )}
        </Match>
        <Match when={input.kind === "time"}>
          <input
            id={id}
            type="datetime-local"
            title="UTC"
            classList={{ invalid: !!errors()[String(input.id)] }}
            value={timeFieldText(value(input))}
            onInput={(e) => {
              const r = parseTimeField(e.currentTarget.value);
              if (r.ok) set(input, r.value);
              else fail(input, r.error);
            }}
          />
        </Match>
        <Match when={input.kind === "text_area"}>
          <textarea
            id={id}
            rows={3}
            value={String(value(input) ?? "")}
            onInput={(e) => set(input, e.currentTarget.value)}
          />
        </Match>
        <Match
          when={input.kind === "int" || input.kind === "float" || input.kind === "price"}
        >
          <input
            id={id}
            type="number"
            inputmode={input.kind === "int" ? "numeric" : "decimal"}
            classList={{ invalid: !!errors()[String(input.id)] }}
            value={
              texts()[String(input.id)] ??
              (value(input) === null ? "" : String(value(input)))
            }
            min={input.min ?? undefined}
            max={input.max ?? undefined}
            step={input.step ?? (input.kind === "int" ? 1 : "any")}
            onInput={(e) => {
              const text = e.currentTarget.value;
              setTexts({ ...texts(), [String(input.id)]: text });
              const r = parseNumberField(text, input);
              if (r.ok) set(input, r.value);
              else fail(input, r.error);
            }}
          />
        </Match>
        <Match when={input.kind === "color"}>
          <span class="ps-color">
            <input
              id={id}
              type="color"
              value={splitColor(value(input)).rgb}
              onInput={(e) =>
                set(
                  input,
                  joinColor(e.currentTarget.value, splitColor(value(input)).opacity),
                )
              }
            />
            <Show
              when={!compact}
              fallback={
                <input
                  type="number"
                  class="ps-opacity-field"
                  min="0"
                  max="100"
                  step="5"
                  title="Opacity %"
                  aria-label={`${input.title} opacity (%)`}
                  value={splitColor(value(input)).opacity}
                  onInput={(e) => {
                    const n = Number(e.currentTarget.value);
                    if (e.currentTarget.value !== "" && Number.isFinite(n))
                      set(input, joinColor(splitColor(value(input)).rgb, n));
                  }}
                />
              }
            >
              <input
                type="range"
                min="0"
                max="100"
                aria-label={`${input.title} opacity`}
                value={splitColor(value(input)).opacity}
                onInput={(e) =>
                  set(
                    input,
                    joinColor(
                      splitColor(value(input)).rgb,
                      Number(e.currentTarget.value),
                    ),
                  )
                }
              />
              <span class="ps-opacity">{splitColor(value(input)).opacity}%</span>
            </Show>
          </span>
        </Match>
      </Switch>
    );
  };

  const label = (input: PineInput) => (
    <label for={`pi-${props.uid}-${input.id}`} title={input.tooltip ?? undefined}>
      {input.title || `Input ${input.id + 1}`}
      <Show when={input.tooltip}>
        <span class="ps-tip" aria-label={input.tooltip ?? undefined}>
          <Icon name="help" size={14} />
        </span>
      </Show>
    </label>
  );

  const title = () => {
    const i = ind();
    return i ? indicatorTitle(i) : "Indicator";
  };

  return (
    <Portal>
      <div
        class="pd-scrim"
        classList={{ full: props.sheet }}
        onPointerDown={(e) => e.target === e.currentTarget && cancel()}
      >
        <div
          ref={dialog}
          class="pd-dialog ps-dialog"
          classList={{ full: props.sheet }}
          role="dialog"
          aria-modal="true"
          aria-label={`${title()} settings`}
          onKeyDown={onKey}
        >
          <div class="pd-head">
            <Show when={props.sheet}>
              <button type="button" class="pd-text-btn" onClick={cancel}>
                Cancel
              </button>
            </Show>
            <h2>{title()}</h2>
            <span class="pd-spacer" />
            <Show
              when={props.sheet}
              fallback={
                <button type="button" class="pd-icon" aria-label="Close" onClick={cancel}>
                  <Icon name="close" />
                </button>
              }
            >
              <button
                type="button"
                class="pd-text-btn strong"
                disabled={Object.keys(errors()).length > 0}
                onClick={ok}
              >
                Done
              </button>
            </Show>
          </div>
          <div class="ps-tabs" role="tablist">
            <span role="tab" aria-selected="true" class="current">
              Inputs
            </span>
          </div>
          <div class="ps-body">
            <Show when={state()?.error}>
              {(e) => <p class="pm-error">{e().message}</p>}
            </Show>
            <Show
              when={inputs().length}
              fallback={<p class="muted">This indicator has no inputs.</p>}
            >
              <For each={layoutInputs(inputs())}>
                {(section) => (
                  <section class="ps-section">
                    <Show when={section.group}>
                      <h3>{section.group}</h3>
                    </Show>
                    <For each={section.rows}>
                      {(row) => (
                        <div class="ps-row" classList={{ inline: row.length > 1 }}>
                          <Show
                            when={row.length === 1 && row[0]!.kind === "bool"}
                            fallback={
                              <>
                                {label(row[0]!)}
                                <div class="ps-fields">
                                  <For each={row}>
                                    {(input, i) => (
                                      <>
                                        <Show when={i() > 0}>
                                          <span class="ps-inline-label">
                                            {input.title}
                                          </span>
                                        </Show>
                                        {field(input, row.length > 1)}
                                        <Show when={errors()[String(input.id)]}>
                                          {(msg) => <span class="ps-error">{msg()}</span>}
                                        </Show>
                                      </>
                                    )}
                                  </For>
                                </div>
                              </>
                            }
                          >
                            <span class="ps-check">
                              {field(row[0]!)}
                              {label(row[0]!)}
                            </span>
                          </Show>
                        </div>
                      )}
                    </For>
                  </section>
                )}
              </For>
            </Show>
          </div>
          <div class="ps-foot">
            <button type="button" class="pd-btn" onClick={defaults}>
              Defaults
            </button>
            <span class="pd-spacer" />
            <Show when={!props.sheet}>
              <button type="button" class="pd-btn" onClick={cancel}>
                Cancel
              </button>
              <button
                type="button"
                class="pd-btn primary"
                disabled={Object.keys(errors()).length > 0}
                onClick={ok}
              >
                OK
              </button>
            </Show>
          </div>
        </div>
      </div>
    </Portal>
  );
}
