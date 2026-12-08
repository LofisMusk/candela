import { For, Show, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import Icon from "../ui/Icon";
import type { IndicatorRef } from "./storage";
import {
  addChartIndicator,
  builtinIndicators,
  chartIndicators,
  indicatorTitle,
  indicatorViews,
  pineEngine,
  userScripts,
} from "./store";
import "./pine.css";

export interface IndicatorsDialogProps {
  /** Bottom sheet with 44 px rows (phones) instead of the desktop dialog. */
  sheet?: boolean;
  onClose: () => void;
  /** "New script" in the empty "My scripts" list (desktop: opens the editor). */
  onNewScript?: () => void;
  /**
   * Phones: an "On chart" tab listing the chart's indicators (status lines are
   * small touch targets); tapping one calls this.
   */
  onChartItem?: (uid: string) => void;
}

interface Item {
  key: string;
  title: string;
  detail: string;
  ref: IndicatorRef;
}

const ALL = "All";
const MINE = "My scripts";
const ON_CHART = "On chart";

/** Indicators dialog (docs/design.md): search, categories, "My scripts"; click adds. */
export default function IndicatorsDialog(props: IndicatorsDialogProps) {
  let input!: HTMLInputElement;
  let list!: HTMLUListElement;
  const [query, setQuery] = createSignal("");
  const [category, setCategory] = createSignal(
    props.onChartItem && chartIndicators().length ? ON_CHART : ALL,
  );
  const [active, setActive] = createSignal(0);

  onMount(() => {
    // On phones the keyboard would cover half the sheet; let the user tap the field.
    if (!props.sheet) input.focus();
    // Escape closes the dialog wherever the focus went (clicking a row moves it to
    // the page, out of the dialog's own key handler).
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      props.onClose();
    };
    document.addEventListener("keydown", onEscape);
    onCleanup(() => document.removeEventListener("keydown", onEscape));
  });

  const categories = createMemo(() => {
    const seen: string[] = [];
    for (const b of builtinIndicators())
      if (!seen.includes(b.category)) seen.push(b.category);
    return seen;
  });

  const builtinItems = createMemo<Item[]>(() =>
    builtinIndicators().map((b) => ({
      key: `b:${b.id}`,
      title: b.title,
      detail: b.category,
      ref: { kind: "builtin", id: b.id },
    })),
  );
  const scriptItems = createMemo<Item[]>(() =>
    userScripts()
      .slice()
      .sort((a, b) => b.updated - a.updated)
      .map((s) => ({
        key: `s:${s.id}`,
        title: s.name,
        detail: MINE,
        ref: { kind: "script", scriptId: s.id, source: s.source },
      })),
  );

  const items = createMemo(() => {
    const q = query().trim().toLowerCase();
    if (q) {
      return [...scriptItems(), ...builtinItems()].filter((i) => {
        const b =
          i.ref.kind === "builtin"
            ? builtinIndicators().find((x) => x.id === (i.ref as { id: string }).id)
            : undefined;
        return (
          i.title.toLowerCase().includes(q) ||
          (b?.shortTitle.toLowerCase().includes(q) ?? false)
        );
      });
    }
    if (category() === MINE) return scriptItems();
    if (category() === ALL) return builtinItems();
    return builtinItems().filter((i) => i.detail === category());
  });

  const onChart = (ref: IndicatorRef) =>
    chartIndicators().filter((c) =>
      ref.kind === "builtin"
        ? c.ref.kind === "builtin" && c.ref.id === ref.id
        : c.ref.kind === "script" && c.ref.scriptId === ref.scriptId,
    ).length;

  const showOnChart = () => !!props.onChartItem && !query() && category() === ON_CHART;

  const add = (i: Item | undefined) => {
    if (!i) return;
    // A script is added with its current source; later edits go through "Update on chart".
    addChartIndicator(i.ref.kind === "script" ? { ...i.ref } : i.ref);
  };

  const pickCategory = (c: string) => {
    setCategory(c);
    setQuery("");
    setActive(0);
  };

  const onKey = (e: KeyboardEvent) => {
    const n = items().length;
    if (e.key === "ArrowDown" && n) {
      e.preventDefault();
      setActive((active() + 1) % n);
      list.children[active()]?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "ArrowUp" && n) {
      e.preventDefault();
      setActive((active() - 1 + n) % n);
      list.children[active()]?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter") {
      e.preventDefault();
      add(items()[active()]);
    }
  };

  const engineMissing = () => pineEngine.state === "ready" && !pineEngine();

  return (
    <Portal>
      <div
        class="pd-scrim"
        classList={{ sheet: props.sheet }}
        onPointerDown={(e) => e.target === e.currentTarget && props.onClose()}
      >
        <div
          class="pd-dialog pd-indicators"
          classList={{ sheet: props.sheet }}
          role="dialog"
          aria-modal="true"
          aria-label="Indicators"
          onKeyDown={onKey}
        >
          <Show when={props.sheet}>
            <span class="pd-grab" />
          </Show>
          <div class="pd-head">
            <h2>Indicators</h2>
            <span class="pd-spacer" />
            <Show
              when={props.sheet}
              fallback={
                <button
                  type="button"
                  class="pd-icon"
                  aria-label="Close"
                  onClick={props.onClose}
                >
                  <Icon name="close" />
                </button>
              }
            >
              <button type="button" class="pd-text-btn" onClick={props.onClose}>
                Done
              </button>
            </Show>
          </div>
          <div class="pd-search">
            <Icon name="search" />
            <input
              ref={input}
              type="search"
              placeholder="Search"
              aria-label="Search indicators"
              value={query()}
              onInput={(e) => {
                setQuery(e.currentTarget.value);
                setActive(0);
              }}
            />
          </div>
          <div class="pd-body">
            <nav class="pd-cats" aria-label="Categories">
              <Show when={props.onChartItem}>
                <button
                  type="button"
                  classList={{ current: showOnChart() }}
                  onClick={() => pickCategory(ON_CHART)}
                >
                  {ON_CHART}
                  <span class="pd-count">{chartIndicators().length || ""}</span>
                </button>
              </Show>
              <Show when={!props.sheet}>
                <span class="pd-cats-head">Built-ins</span>
              </Show>
              <For each={[ALL, ...categories()]}>
                {(c) => (
                  <button
                    type="button"
                    classList={{ current: !query() && category() === c }}
                    onClick={() => pickCategory(c)}
                  >
                    {c}
                  </button>
                )}
              </For>
              <Show when={!props.sheet}>
                <span class="pd-cats-head">Personal</span>
              </Show>
              <button
                type="button"
                classList={{ current: !query() && category() === MINE }}
                onClick={() => pickCategory(MINE)}
              >
                {MINE}
                <span class="pd-count">{userScripts().length || ""}</span>
              </button>
            </nav>
            <Show when={showOnChart()}>
              <ul class="pd-list" aria-label="On the chart">
                <For each={chartIndicators()}>
                  {(ind) => (
                    <li role="option" onClick={() => props.onChartItem?.(ind.uid)}>
                      <span class="pd-item-title" classList={{ muted: !ind.visible }}>
                        {indicatorTitle(ind)}
                      </span>
                      <span class="pd-item-detail">
                        {indicatorViews()[ind.uid]?.state?.inputsSummary}
                        {ind.visible ? "" : " hidden"}
                      </span>
                      <Icon name="dots" />
                    </li>
                  )}
                </For>
                <Show when={chartIndicators().length === 0}>
                  <li class="pd-empty" role="presentation">
                    No indicators on the chart yet.
                  </li>
                </Show>
              </ul>
            </Show>
            <ul
              class="pd-list"
              ref={list}
              role="listbox"
              aria-label="Indicators"
              hidden={showOnChart()}
            >
              <For each={items()}>
                {(item, i) => (
                  <li
                    role="option"
                    aria-selected={active() === i()}
                    classList={{ active: active() === i() }}
                    onPointerMove={() => setActive(i())}
                    onClick={() => {
                      add(item);
                      // keep arrows, Enter and typing working after a click
                      if (!props.sheet) input.focus({ preventScroll: true });
                    }}
                  >
                    <span class="pd-item-title">{item.title}</span>
                    <Show when={query()}>
                      <span class="pd-item-detail">{item.detail}</span>
                    </Show>
                    <Show when={onChart(item.ref)}>
                      {(n) => (
                        <span class="pd-on-chart" title="On the chart">
                          <Icon name="chart" size={14} />
                          {n() > 1 ? n() : ""}
                        </span>
                      )}
                    </Show>
                  </li>
                )}
              </For>
              <Show when={items().length === 0}>
                <li class="pd-empty" role="presentation">
                  <Show
                    when={engineMissing()}
                    fallback={
                      <Show
                        when={!query() && category() === MINE}
                        fallback={<span>Nothing matches “{query()}”.</span>}
                      >
                        <span>
                          No scripts yet.{" "}
                          {props.onNewScript
                            ? "Write one in the Pine Editor or import a .pine file."
                            : "Import one under More → Pine scripts."}
                        </span>
                        <Show when={props.onNewScript}>
                          <button
                            type="button"
                            class="pd-btn"
                            onClick={() => props.onNewScript?.()}
                          >
                            New script
                          </button>
                        </Show>
                      </Show>
                    }
                  >
                    The chart engine is not built (pnpm wasm).
                  </Show>
                </li>
              </Show>
            </ul>
          </div>
        </div>
      </div>
    </Portal>
  );
}
