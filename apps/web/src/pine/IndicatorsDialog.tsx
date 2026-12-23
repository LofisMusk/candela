import { For, Show, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { errorText } from "../api/errors";
import type { CommunityScriptSummary } from "../api/types";
import Icon from "../ui/Icon";
import { volumePref } from "../state/workspace";
import { isStrategyRef, showTester } from "../strategy/store";
import CommunityDetail from "./CommunityDetail";
import {
  addFromCommunity,
  availableUpdate,
  updateCount,
  updateFromCommunity,
  useCommunityList,
} from "./community";
import { communityRef } from "./communityModel";
import type { IndicatorRef } from "./storage";
import {
  VOLUME_UID,
  addChartIndicator,
  builtinIndicators,
  chartIndicators,
  indicatorTitle,
  indicatorViews,
  pineEngine,
  setChartIndicatorVisible,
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
  /** Category to open at (e.g. `STRATEGIES`). */
  category?: string;
}

interface Item {
  key: string;
  title: string;
  detail: string;
  /** For community scripts without the source: it is fetched when adding. */
  ref: IndicatorRef;
  community?: CommunityScriptSummary;
}

/** The chart's own volume columns, listed with the built-ins. */
const VOLUME_ITEM: Item = {
  key: "volume",
  title: "Volume (on the price chart)",
  detail: "Volume",
  ref: { kind: "builtin", id: VOLUME_UID },
};

const ALL = "All";
const MINE = "My scripts";
const ON_CHART = "On chart";
/** Scripts published by the users of this server; searched on the server. */
const COMMUNITY = "Community";
/**
 * Scripts that declare `strategy()`: built-in ones (category "Strategies") and
 * the user's, listed here instead of with the indicators.
 */
export const STRATEGIES = "Strategies";

/**
 * Indicators dialog (docs/design.md): search, categories, "My scripts", scripts
 * published on this server ("Community"); click adds.
 */
export default function IndicatorsDialog(props: IndicatorsDialogProps) {
  let input!: HTMLInputElement;
  let list!: HTMLUListElement;
  const [query, setQuery] = createSignal("");
  const [category, setCategory] = createSignal(
    props.category ?? (props.onChartItem && chartIndicators().length ? ON_CHART : ALL),
  );
  const [active, setActive] = createSignal(0);
  const [detail, setDetail] = createSignal<CommunityScriptSummary>();
  /** What happened to a community script (adding one asks the server). */
  const [note, setNote] = createSignal<{ text: string; error?: boolean }>();
  const inCommunity = () => category() === COMMUNITY;
  const community = useCommunityList(query, inCommunity);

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
      if (b.category !== STRATEGIES && !seen.includes(b.category)) seen.push(b.category);
    return seen;
  });

  const allBuiltins = createMemo<Item[]>(() => {
    const list = builtinIndicators().map((b): Item => ({
      key: `b:${b.id}`,
      title: b.title,
      detail: b.category,
      ref: { kind: "builtin", id: b.id },
    }));
    // Next to the other volume indicators.
    const at = list.findIndex((i) => i.detail === VOLUME_ITEM.detail);
    list.splice(at < 0 ? list.length : at, 0, VOLUME_ITEM);
    return list;
  });
  const allScripts = createMemo<Item[]>(() =>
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
  const isStrategy = (i: Item) =>
    i.ref.kind === "builtin" ? i.detail === STRATEGIES : isStrategyRef(i.ref);
  const builtinItems = createMemo(() => allBuiltins().filter((i) => !isStrategy(i)));
  const scriptItems = createMemo(() => allScripts().filter((i) => !isStrategy(i)));
  /** Built-in strategies, then the user's (marked "My scripts"). */
  const strategyItems = createMemo(() => [
    ...allBuiltins().filter(isStrategy),
    ...allScripts()
      .filter(isStrategy)
      .map((i) => ({ ...i, detail: `${STRATEGIES} · ${MINE}` })),
  ]);

  const communityItems = createMemo(() =>
    community.state().scripts.map((s): Item => ({
      key: `c:${s.id}`,
      title: s.title,
      detail: s.description,
      ref: { kind: "script", community: communityRef(s), source: "" },
      community: s,
    })),
  );

  const items = createMemo(() => {
    if (inCommunity()) return communityItems();
    const q = query().trim().toLowerCase();
    if (q) {
      return [...scriptItems(), ...builtinItems(), ...strategyItems()].filter((i) => {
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
    if (category() === STRATEGIES) return strategyItems();
    if (category() === ALL) return builtinItems();
    return builtinItems().filter((i) => i.detail === category());
  });

  const onChart = (ref: IndicatorRef) => {
    if (ref.kind === "builtin" && ref.id === VOLUME_UID)
      return volumePref() === "removed" ? 0 : 1;
    return chartIndicators().filter((c) =>
      ref.kind === "builtin"
        ? c.ref.kind === "builtin" && c.ref.id === ref.id
        : c.ref.kind === "script" &&
          (ref.community
            ? c.ref.community?.id === ref.community.id
            : c.ref.scriptId === ref.scriptId),
    ).length;
  };

  /** The version the chart's copy of a published script can move to. */
  const updateOf = (s: CommunityScriptSummary) => {
    for (const c of chartIndicators())
      if (c.ref.kind === "script" && c.ref.community?.id === s.id) {
        const v = availableUpdate(c.ref);
        if (v !== undefined) return v;
      }
    return undefined;
  };

  const addCommunity = async (s: CommunityScriptSummary) => {
    const added = await addFromCommunity(s.id);
    setNote({ text: `Added “${added.title}” to the chart.` });
    if (added.kind === "strategy") showTester();
  };
  const updateCommunity = async (s: CommunityScriptSummary) => {
    const now = await updateFromCommunity(s.id);
    setNote({ text: `“${now.title}” on the chart is now version ${now.version}.` });
  };
  /** Runs one of the above from a row and shows why it failed. */
  const fromRow = (job: Promise<void>) => {
    setNote(undefined);
    job.catch((e: unknown) => setNote({ text: errorText(e), error: true }));
  };

  const showOnChart = () => !!props.onChartItem && !query() && category() === ON_CHART;

  const add = (i: Item | undefined) => {
    if (!i) return;
    if (i.community) return fromRow(addCommunity(i.community));
    if (i === VOLUME_ITEM) return setChartIndicatorVisible(VOLUME_UID, true);
    // A script is added with its current source; later edits go through "Update on chart".
    addChartIndicator(i.ref.kind === "script" ? { ...i.ref } : i.ref);
    if (isStrategy(i)) showTester();
  };

  const pickCategory = (c: string) => {
    setCategory(c);
    setQuery("");
    setActive(0);
    setNote(undefined);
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
    } else if (e.key === "Enter" && !(e.target instanceof HTMLButtonElement)) {
      e.preventDefault();
      add(items()[active()]);
    }
  };

  const closeDetail = () => {
    setDetail(undefined);
    // Not on phones, where it would open the keyboard.
    if (!props.sheet) input.focus();
  };

  const engineMissing = () => pineEngine.state === "ready" && !pineEngine();

  return (
    <>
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
                placeholder={inCommunity() ? "Search Community" : "Search"}
                aria-label={inCommunity() ? "Search Community" : "Search indicators"}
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
                  <span class="pd-cats-head">Scripts</span>
                </Show>
                <button
                  type="button"
                  classList={{ current: !query() && category() === MINE }}
                  onClick={() => pickCategory(MINE)}
                >
                  {MINE}
                  <span class="pd-count">{scriptItems().length || ""}</span>
                </button>
                <button
                  type="button"
                  classList={{ current: inCommunity() }}
                  title="Scripts published by the users of this server"
                  onClick={() => pickCategory(COMMUNITY)}
                >
                  {COMMUNITY}
                  <Show when={updateCount()}>
                    {(n) => (
                      <span
                        class="pd-count"
                        title="Newer versions for scripts on the chart"
                      >
                        {n() === 1 ? "1 update" : `${n()} updates`}
                      </span>
                    )}
                  </Show>
                </button>
                <Show when={!props.sheet}>
                  <span class="pd-cats-head">Backtesting</span>
                </Show>
                <button
                  type="button"
                  classList={{ current: !query() && category() === STRATEGIES }}
                  onClick={() => pickCategory(STRATEGIES)}
                >
                  {STRATEGIES}
                  <span class="pd-count">{strategyItems().length || ""}</span>
                </button>
              </nav>
              <Show when={showOnChart()}>
                <ul class="pd-list" aria-label="On the chart">
                  <Show when={volumePref() !== "removed"}>
                    <li role="option" onClick={() => props.onChartItem?.(VOLUME_UID)}>
                      <span
                        class="pd-item-title"
                        classList={{ muted: volumePref() === "hidden" }}
                      >
                        Volume
                      </span>
                      <span class="pd-item-detail">
                        {volumePref() === "hidden" ? "hidden" : ""}
                      </span>
                      <Icon name="dots" />
                    </li>
                  </Show>
                  <For each={chartIndicators()}>
                    {(ind) => (
                      <li role="option" onClick={() => props.onChartItem?.(ind.uid)}>
                        <span class="pd-item-title" classList={{ muted: !ind.visible }}>
                          {indicatorTitle(ind)}
                        </span>
                        <span class="pd-item-detail">
                          {indicatorViews()[ind.uid]?.state?.inputsSummary}
                          {ind.visible ? "" : " hidden"}
                          {availableUpdate(ind.ref) ? " · update available" : ""}
                        </span>
                        <Icon name="dots" />
                      </li>
                    )}
                  </For>
                  <Show
                    when={chartIndicators().length === 0 && volumePref() === "removed"}
                  >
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
                      classList={{
                        active: active() === i(),
                        community: !!item.community,
                      }}
                      onPointerMove={() => setActive(i())}
                      onClick={() => {
                        add(item);
                        // keep arrows, Enter and typing working after a click
                        if (!props.sheet) input.focus({ preventScroll: true });
                      }}
                    >
                      <Show
                        when={item.community}
                        fallback={<span class="pd-item-title">{item.title}</span>}
                      >
                        {(s) => (
                          <span class="pd-item-title">
                            {s().title}
                            <span class="pc-sub">
                              by {s().author}
                              {s().kind === "strategy" ? " · Strategy" : ""}
                              {s().description ? ` · ${s().description}` : ""}
                            </span>
                          </span>
                        )}
                      </Show>
                      <Show
                        when={
                          !item.community &&
                          (query() ||
                            (category() === STRATEGIES && item.ref.kind === "script"))
                        }
                      >
                        <span class="pd-item-detail">{query() ? item.detail : MINE}</span>
                      </Show>
                      <Show when={onChart(item.ref)}>
                        {(n) => (
                          <span class="pd-on-chart" title="On the chart">
                            <Icon name="chart" size={14} />
                            {n() > 1 ? n() : ""}
                          </span>
                        )}
                      </Show>
                      <Show when={item.community}>
                        {(s) => (
                          <>
                            <Show when={updateOf(s())}>
                              {(v) => (
                                <button
                                  type="button"
                                  class="pd-btn pc-row-btn"
                                  title={`Move the script on the chart to version ${v()}`}
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    fromRow(updateCommunity(s()));
                                  }}
                                >
                                  Update
                                </button>
                              )}
                            </Show>
                            <button
                              type="button"
                              class="pd-icon pc-row-icon"
                              title="Description and source"
                              aria-label={`Description and source of ${s().title}`}
                              onClick={(e) => {
                                e.stopPropagation();
                                setDetail(s());
                              }}
                            >
                              <Icon name="info" />
                            </button>
                          </>
                        )}
                      </Show>
                    </li>
                  )}
                </For>
                <Show when={inCommunity()}>
                  <Show
                    when={
                      community.state().error || items().length < community.state().total
                    }
                  >
                    <li class="pd-empty" role="presentation">
                      <Show when={community.state().error}>
                        {(e) => <span>Cannot load the list: {e()}</span>}
                      </Show>
                      <button
                        type="button"
                        class="pd-btn"
                        disabled={community.state().loading}
                        onClick={() =>
                          items().length ? community.more() : community.retry()
                        }
                      >
                        {community.state().error ? "Try again" : "Show more"}
                      </button>
                    </li>
                  </Show>
                  <Show when={items().length === 0 && !community.state().error}>
                    <li class="pd-empty" role="presentation">
                      {community.state().loading
                        ? "Loading…"
                        : query().trim()
                          ? `Nothing in Community matches “${query().trim()}”.`
                          : `Nothing published on this server yet. Publish an indicator from ${
                              props.sheet ? "More → Pine scripts" : "the Pine Editor"
                            } to share it.`}
                    </li>
                  </Show>
                </Show>
                <Show when={!inCommunity() && items().length === 0}>
                  <li class="pd-empty" role="presentation">
                    <Show
                      when={engineMissing()}
                      fallback={
                        <Show
                          when={!query() && category() === MINE}
                          fallback={
                            <>
                              <span>Nothing matches “{query()}”.</span>
                              <button
                                type="button"
                                class="pd-btn"
                                onClick={() => {
                                  setActive(0);
                                  setCategory(COMMUNITY);
                                }}
                              >
                                Search Community
                              </button>
                            </>
                          }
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
              <Show when={inCommunity() && note()}>
                {(n) => (
                  <p class="pc-note" classList={{ error: n().error }} role="status">
                    {n().text}
                  </p>
                )}
              </Show>
            </div>
          </div>
        </div>
      </Portal>
      {/* Outside the dialog: key events in a portal bubble to the component around it. */}
      <Show when={detail()} keyed>
        {(s) => (
          <CommunityDetail
            script={s}
            full={props.sheet}
            action={updateOf(s) ? `Update to v${updateOf(s)}` : "Add to chart"}
            onAction={async () => {
              await (updateOf(s) ? updateCommunity(s) : addCommunity(s));
              closeDetail();
            }}
            onClose={closeDetail}
          />
        )}
      </Show>
    </>
  );
}
