import { For, Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { isApiError } from "../api";
import type { Instrument } from "../api/types";
import { searchSymbols } from "../market/api";
import { providerSectionStart, splitSymbol, symbolSource } from "../market/format";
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

/** Symbol search (docs/design.md dialogs): type, arrow keys, Enter. */
export default function SymbolSearch(props: SymbolSearchProps) {
  let input!: HTMLInputElement;
  const [query, setQuery] = createSignal(props.initialQuery ?? "");
  const [results, setResults] = createSignal<Instrument[]>([]);
  const [active, setActive] = createSignal(0);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [settled, setSettled] = createSignal<string>();

  onMount(() => {
    input.focus();
    const len = input.value.length;
    input.setSelectionRange(len, len);
  });

  createEffect(
    on(query, (q) => {
      const text = q.trim();
      setError(undefined);
      setSettled(undefined);
      if (text === "") {
        setResults([]);
        setBusy(false);
        return;
      }
      const abort = new AbortController();
      setBusy(true);
      const t = setTimeout(() => {
        searchSymbols(text, abort.signal)
          .then((r) => {
            setResults(r);
            setActive(0);
          })
          .catch((err: unknown) => {
            if (abort.signal.aborted) return;
            setResults([]);
            setError(isApiError(err) ? err.message : "Search failed.");
          })
          .finally(() => {
            if (!abort.signal.aborted) setBusy(false);
          });
      }, DEBOUNCE_MS);
      const settle = setTimeout(() => setSettled(text), SETTLED_MS);
      onCleanup(() => {
        clearTimeout(t);
        clearTimeout(settle);
        abort.abort();
      });
    }),
  );

  // Exchange symbols (CME:NQ1!) come first; a divider sets the providers' own
  // symbols apart.
  const providersFrom = () => providerSectionStart(results().map((r) => r.symbol));

  const pick = (i: number) => {
    const r = results()[i];
    if (r) props.onPick(r.symbol);
  };

  const onKey = (e: KeyboardEvent) => {
    const n = results().length;
    if (e.key === "Escape") {
      e.preventDefault();
      props.onClose();
    } else if (e.key === "ArrowDown" && n) {
      e.preventDefault();
      setActive((active() + 1) % n);
    } else if (e.key === "ArrowUp" && n) {
      e.preventDefault();
      setActive((active() - 1 + n) % n);
    } else if (e.key === "Enter") {
      e.preventDefault();
      pick(active());
    }
  };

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
              aria-expanded={results().length > 0}
              aria-controls="ss-results"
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
            <ul class="ss-results" id="ss-results" role="listbox">
              <For each={results()}>
                {(r, i) => {
                  const { ticker } = splitSymbol(r.symbol);
                  const source = symbolSource(r.symbol);
                  const inList = () => watchlist().includes(r.symbol);
                  return (
                    <>
                      <Show when={i() === providersFrom()}>
                        <li class="ss-section" role="presentation">
                          By data source
                        </li>
                      </Show>
                      <li
                        class="ss-row"
                        classList={{ active: i() === active() }}
                        role="option"
                        aria-selected={i() === active()}
                        onPointerMove={() => setActive(i())}
                        onClick={() => pick(i())}
                      >
                        <SymbolLogo
                          symbol={r.symbol}
                          exchange={r.exchange}
                          class="ss-badge"
                          freeOnly={ticker !== settled()}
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
                        <span class="ss-meta">
                          {r.kind} · {r.exchange}
                        </span>
                        <button
                          type="button"
                          class="ss-icon-btn ss-add"
                          disabled={inList()}
                          aria-label={
                            inList() ? "In watchlist" : `Add ${ticker} to watchlist`
                          }
                          title={inList() ? "In watchlist" : "Add to watchlist"}
                          onClick={(e) => {
                            e.stopPropagation();
                            addToWatchlist(r.symbol);
                          }}
                        >
                          <Icon name={inList() ? "check" : "plus"} />
                        </button>
                      </li>
                    </>
                  );
                }}
              </For>
            </ul>
            <Show when={error()}>
              <p class="ss-empty">{error()}</p>
            </Show>
            <Show
              when={
                !error() && !busy() && query().trim() !== "" && results().length === 0
              }
            >
              <p class="ss-empty">No symbols match “{query().trim()}”.</p>
            </Show>
            <Show when={query().trim() === ""}>
              <p class="ss-empty">
                Type a ticker or a name. Futures are continuous contracts: NQ1! is the
                front month, NQ2! the next.
              </p>
            </Show>
            <LogoCredit />
          </LogoArea>
        </div>
      </div>
    </Portal>
  );
}
