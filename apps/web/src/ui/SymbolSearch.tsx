import {
  For,
  Show,
  batch,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  untrack,
  type JSX,
} from "solid-js";
import { Portal } from "solid-js/web";
import { isApiError } from "../api";
import { searchSymbols } from "../market/api";
import { splitSymbol, symbolSource } from "../market/format";
import {
  addRecent,
  clearRecents,
  popularSymbols,
  recentSymbols,
  refreshPopular,
  removeRecent,
} from "../search/store";
import {
  emptyLists,
  highlight,
  isExact,
  restOf,
  suggest,
  type Row,
} from "../search/suggest";
import { addToWatchlist, watchlist } from "../state/workspace";
import Icon from "./Icon";
import { LogoArea, LogoCredit } from "./LogoArea";
import SymbolLogo from "./SymbolLogo";
import "./symbol-search.css";

export interface SymbolSearchProps {
  /** Text typed on the chart that opened the dialog. */
  initialQuery?: string;
  /** Full screen with 44 px rows (phones). */
  fullscreen?: boolean;
  /** What picking a symbol does, when it is not the chart's symbol that changes. */
  label?: string;
  onPick: (symbol: string) => void;
  onClose: () => void;
}

const DEBOUNCE_MS = 200;
/** Typing AAPL passes A, AA and AAP: only a ticker left standing may cost logo credits. */
const SETTLED_MS = 1000;
/**
 * How long the highlight waits for the server before it takes the first suggestion. A
 * usual answer is there after 0.5 to 1 s; a slow provider can take 8 s.
 */
const WAIT_MS = 1500;

const optionId = (symbol: string) => `ss-option-${symbol}`;

/**
 * Symbol search (docs/design.md dialogs): type, arrow keys, Enter. Recent and popular
 * symbols show at once (`src/search/`), the server's results join below them.
 */
export default function SymbolSearch(props: SymbolSearchProps) {
  let input!: HTMLInputElement;
  let list!: HTMLDivElement;
  const [query, setQuery] = createSignal(props.initialQuery ?? "");
  const text = () => query().trim();
  const [results, setResults] = createSignal<Row[]>([]);
  /** The highlighted symbol. It moves only with the user, see `highlight`. */
  const [active, setActive] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [settled, setSettled] = createSignal<string>();
  /** Enter was pressed before anything was highlighted. */
  let entered = false;

  // Not reactive to the lists: rows do not change under the user's eyes.
  const suggested = createMemo(
    on(query, (q) => suggest(q, recentSymbols(), popularSymbols())),
  );
  const rest = createMemo(() => restOf(suggested(), results()));
  const empty = createMemo(() =>
    text() === ""
      ? emptyLists(recentSymbols(), popularSymbols())
      : { recents: [], popular: [] },
  );
  const rows = createMemo((): Row[] => [
    ...empty().recents,
    ...empty().popular,
    ...suggested(),
    ...rest().merged,
    ...rest().bySource,
  ]);

  const reveal = () => {
    const symbol = active();
    if (symbol !== undefined)
      document.getElementById(optionId(symbol))?.scrollIntoView({ block: "nearest" });
  };

  onMount(() => {
    void refreshPopular();
    input.focus();
    const len = input.value.length;
    input.setSelectionRange(len, len);
  });

  createEffect(
    on(query, () => {
      const q = text();
      entered = false;
      batch(() => {
        setError(undefined);
        setSettled(undefined);
        setResults([]);
        setBusy(q !== "");
        setActive(highlight(undefined, q, untrack(suggested), false));
      });
      list.scrollTop = 0;
      if (q === "") return;
      const abort = new AbortController();
      const search = async () => {
        let found: Row[] = [];
        let failed: string | undefined;
        try {
          found = await searchSymbols(q, abort.signal);
        } catch (err) {
          failed = isApiError(err) ? err.message : "Search failed.";
        }
        if (abort.signal.aborted) return;
        batch(() => {
          setResults(found);
          setError(failed);
          setBusy(false);
          setActive((a) => highlight(a, q, rows(), true));
        });
        // The row that an early Enter meant: the ticker as typed, or the first
        // suggestion, which was on screen. Never a row that nobody has seen.
        const row = rows().find((r) => r.symbol === active());
        if (entered && !failed && row && (isExact(row, q) || suggested().includes(row)))
          pick(row);
        else if (!props.fullscreen) reveal();
        entered = false;
      };
      const debounce = setTimeout(() => void search(), DEBOUNCE_MS);
      const settle = setTimeout(() => setSettled(q), SETTLED_MS);
      const wait = setTimeout(() => {
        if (!busy() || !suggested().length) return;
        // Offer what is there; an early Enter has to be pressed again, for this row.
        setActive((a) => highlight(a, q, rows(), true));
        entered = false;
      }, WAIT_MS);
      onCleanup(() => {
        clearTimeout(debounce);
        clearTimeout(settle);
        clearTimeout(wait);
        abort.abort();
      });
    }),
  );

  const pick = (row: Row) => {
    addRecent(row);
    props.onPick(row.symbol);
  };

  const remove = (symbol: string) => {
    const recents = empty().recents;
    const i = recents.findIndex((r) => r.symbol === symbol);
    const next = recents[i + 1] ?? recents[i - 1];
    if (active() === symbol) setActive(next?.symbol);
    removeRecent(symbol);
    refocus();
  };
  /** After a button that is gone; on phones that would open the keyboard. */
  const refocus = () => {
    if (!props.fullscreen) input.focus();
  };

  const move = (by: 1 | -1) => {
    const all = rows();
    if (!all.length) return;
    const i = all.findIndex((r) => r.symbol === active());
    const next = i < 0 ? (by > 0 ? 0 : all.length - 1) : i + by;
    setActive(all[(next + all.length) % all.length]!.symbol);
    entered = false;
    reveal();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      if (!rows().length) return;
      e.preventDefault();
      move(e.key === "ArrowDown" ? 1 : -1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      const row = rows().find((r) => r.symbol === active());
      if (row) pick(row);
      else entered = busy();
    } else if (e.key === "Delete" && query() === "") {
      const row = empty().recents.find((r) => r.symbol === active());
      if (!row) return;
      e.preventDefault();
      remove(row.symbol);
    }
  };

  const option = (r: Row, opts: { known?: boolean; removable?: boolean }) => {
    const { ticker } = splitSymbol(r.symbol);
    const source = symbolSource(r.symbol);
    const inList = () => watchlist().includes(r.symbol);
    return (
      <div
        class="ss-row"
        classList={{ active: r.symbol === active(), removable: opts.removable }}
        id={optionId(r.symbol)}
        role="option"
        aria-selected={r.symbol === active()}
        onPointerMove={() => setActive(r.symbol)}
        onClick={() => pick(r)}
      >
        <SymbolLogo
          symbol={r.symbol}
          exchange={r.exchange}
          class="ss-badge"
          freeOnly={opts.known || ticker !== settled()}
        />
        <span class="ss-ticker">
          {ticker}
          <Show when={source}>
            <span class="ss-source" title={`${source} data only`}>
              {source}
            </span>
          </Show>
        </span>
        <span class="ss-name">{r.name}</span>
        <span class="ss-meta">{[r.kind, r.exchange].filter(Boolean).join(" · ")}</span>
        <button
          type="button"
          class="ss-icon-btn ss-add"
          disabled={inList()}
          aria-label={inList() ? "In watchlist" : `Add ${ticker} to watchlist`}
          title={inList() ? "In watchlist" : "Add to watchlist"}
          onClick={(e) => {
            e.stopPropagation();
            addToWatchlist(r.symbol);
          }}
        >
          <Icon name={inList() ? "check" : "plus"} />
        </button>
        <Show when={opts.removable}>
          <button
            type="button"
            class="ss-icon-btn ss-remove"
            aria-label={`Remove ${ticker} from recent symbols`}
            title="Remove from recent"
            onClick={(e) => {
              e.stopPropagation();
              remove(r.symbol);
            }}
          >
            <Icon name="close" />
          </button>
        </Show>
      </div>
    );
  };

  /** Rows under a heading, which `id` names. */
  const group = (id: string, heading: JSX.Element, children: JSX.Element) => (
    <div role="group" aria-labelledby={id}>
      {heading}
      {children}
    </div>
  );

  return (
    <Portal>
      <div
        class="ss-scrim"
        onPointerDown={(e) => e.target === e.currentTarget && props.onClose()}
      >
        <div
          class="ss-dialog"
          classList={{ fullscreen: props.fullscreen }}
          role="dialog"
          aria-modal="true"
          aria-label={props.label ?? "Symbol search"}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.preventDefault();
            props.onClose();
          }}
        >
          <div class="ss-head">
            <Show when={props.fullscreen}>
              <button
                type="button"
                class="ss-icon-btn"
                aria-label="Back"
                onClick={props.onClose}
              >
                <Icon name="back" />
              </button>
            </Show>
            <Show when={!props.fullscreen}>
              <Icon name="search" class="ss-search-icon" />
            </Show>
            <input
              ref={input}
              class="ss-input"
              value={query()}
              onInput={(e) => setQuery(e.currentTarget.value.toUpperCase())}
              onKeyDown={onKey}
              placeholder={`${props.label ?? "Symbol or name"}, e.g. NQ1! or AAPL`}
              autocomplete="off"
              autocapitalize="characters"
              spellcheck={false}
              enterkeyhint="search"
              role="combobox"
              aria-autocomplete="list"
              aria-expanded={rows().length > 0}
              aria-controls="ss-results"
              aria-activedescendant={
                active() === undefined ? undefined : optionId(active()!)
              }
            />
            <Show when={!props.fullscreen}>
              <button
                type="button"
                class="ss-icon-btn"
                aria-label="Close"
                onClick={props.onClose}
              >
                <Icon name="close" />
              </button>
            </Show>
          </div>
          <LogoArea>
            {/* Outside the listbox, which may only hold options and groups. */}
            <Show when={empty().recents.length > 0}>
              <div class="ss-section ss-recent">
                <span id="ss-recent">Recent</span>
                <button
                  type="button"
                  class="ss-clear"
                  aria-label="Clear recent symbols"
                  onClick={() => {
                    setActive(undefined);
                    clearRecents();
                    refocus();
                  }}
                >
                  Clear
                </button>
              </div>
            </Show>
            <div
              ref={list}
              class="ss-results"
              id="ss-results"
              role="listbox"
              aria-label="Symbols"
            >
              <Show when={empty().recents.length > 0}>
                {group(
                  "ss-recent",
                  null,
                  <For each={empty().recents}>
                    {(r) => option(r, { known: true, removable: true })}
                  </For>,
                )}
              </Show>
              <Show when={empty().popular.length > 0}>
                {group(
                  "ss-popular",
                  <div class="ss-section" id="ss-popular">
                    Popular
                  </div>,
                  <For each={empty().popular}>{(r) => option(r, { known: true })}</For>,
                )}
              </Show>
              <For each={suggested()}>{(r) => option(r, { known: true })}</For>
              <For each={rest().merged}>{(r) => option(r, {})}</For>
              {/* The providers' own symbols, set apart from the exchanges' (CME:NQ1!). */}
              <Show when={rest().bySource.length > 0}>
                {group(
                  "ss-by-source",
                  <div
                    class="ss-section"
                    id="ss-by-source"
                    hidden={suggested().length + rest().merged.length === 0}
                  >
                    By data source
                  </div>,
                  <For each={rest().bySource}>{(r) => option(r, {})}</For>,
                )}
              </Show>
            </div>
            <div class="ss-status" role="status">
              <Show when={error()}>
                <p class="ss-empty">{error()}</p>
              </Show>
              <Show when={busy()}>
                <p class="ss-empty ss-busy">Searching…</p>
              </Show>
              <Show when={!error() && !busy() && text() !== "" && rows().length === 0}>
                <p class="ss-empty">No symbols match “{text()}”.</p>
              </Show>
            </div>
            <Show when={text() === ""}>
              <p class="ss-hint">
                Futures are continuous contracts: NQ1! is the front month, NQ2! the next.
              </p>
            </Show>
            <LogoCredit />
          </LogoArea>
        </div>
      </div>
    </Portal>
  );
}
