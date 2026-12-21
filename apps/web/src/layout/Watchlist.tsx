import { For, Show, onCleanup } from "solid-js";
import { change, quotes, watchQuote } from "../market/quotes";
import {
  formatChange,
  formatPercent,
  formatPrice,
  splitSymbol,
  symbolExchange,
  symbolSource,
} from "../market/format";
import {
  isSection,
  removeFromWatchlist,
  sectionTitle,
  setSymbol,
  symbol,
  watchlist,
} from "../state/workspace";
import Icon from "../ui/Icon";
import "./watchlist.css";

const tone = (v: number | undefined) =>
  v === undefined ? "" : v > 0 ? "up" : v < 0 ? "down" : "";

/** Desktop watchlist table: Symbol | Last | Chg | Chg%. */
export function WatchlistTable() {
  return (
    <table class="wl-table">
      <thead>
        <tr>
          <th>Symbol</th>
          <th>Last</th>
          <th>Chg</th>
          <th>Chg%</th>
        </tr>
      </thead>
      <tbody>
        <For each={watchlist()}>
          {(item) =>
            isSection(item) ? (
              <tr class="wl-section">
                <td colSpan={4}>{sectionTitle(item)}</td>
              </tr>
            ) : (
              <TableRow symbol={item} />
            )
          }
        </For>
      </tbody>
    </table>
  );
}

function TableRow(props: { symbol: string }) {
  onCleanup(watchQuote(props.symbol));
  const q = () => quotes[props.symbol];
  const ch = () => change(q());
  const { ticker } = splitSymbol(props.symbol);
  return (
    <tr
      class="wl-row"
      classList={{ selected: symbol() === props.symbol }}
      onClick={() => setSymbol(props.symbol)}
      title={q()?.name ?? props.symbol}
    >
      <td>
        <span class="wl-badge">{ticker.slice(0, 1)}</span>
        {ticker}
        <Show when={symbolSource(props.symbol)}>
          {(source) => (
            <span class="wl-tag" title={`${source()} data only`}>
              {source()}
            </span>
          )}
        </Show>
        <Show when={q()?.delayedMinutes}>
          <span class="wl-delayed" title={`${q()?.delayedMinutes} min delayed`}>
            D
          </span>
        </Show>
      </td>
      <td>{q()?.last !== undefined ? formatPrice(q()!.last!, q()!.decimals) : "—"}</td>
      <td class={tone(ch()?.abs)}>
        {ch() ? formatChange(ch()!.abs, q()!.decimals) : ""}
      </td>
      <td class={tone(ch()?.abs)}>
        {ch() ? formatPercent(ch()!.pct) : ""}
        <button
          type="button"
          class="wl-remove"
          aria-label={`Remove ${ticker}`}
          title="Remove from watchlist"
          onClick={(e) => {
            e.stopPropagation();
            removeFromWatchlist(props.symbol);
          }}
        >
          <Icon name="close" size={14} />
        </button>
      </td>
    </tr>
  );
}

/** Phone watchlist: 60 px rows, a coloured change pill, tap opens the chart. */
export function WatchlistList(props: {
  editing: boolean;
  onOpen: (symbol: string) => void;
}) {
  return (
    <div class="wl-list">
      <For each={watchlist()}>
        {(item) =>
          isSection(item) ? (
            <div class="wl-list-section">{sectionTitle(item)}</div>
          ) : (
            <ListRow symbol={item} editing={props.editing} onOpen={props.onOpen} />
          )
        }
      </For>
    </div>
  );
}

function ListRow(props: {
  symbol: string;
  editing: boolean;
  onOpen: (symbol: string) => void;
}) {
  onCleanup(watchQuote(props.symbol));
  const q = () => quotes[props.symbol];
  const ch = () => change(q());
  const { ticker } = splitSymbol(props.symbol);
  return (
    <div class="wl-list-row">
      <button
        type="button"
        class="wl-list-main"
        onClick={() => props.onOpen(props.symbol)}
      >
        <span class="wl-badge large">{ticker.slice(0, 1)}</span>
        <span class="wl-list-name">
          <b>{ticker}</b>
          <span>
            {[
              q()?.name ?? symbolExchange(props.symbol, q()?.exchange),
              symbolSource(props.symbol),
            ]
              .filter(Boolean)
              .join(" · ")}
          </span>
        </span>
        <span class="wl-list-last">
          {q()?.last !== undefined ? formatPrice(q()!.last!, q()!.decimals) : "—"}
        </span>
        <span class={`wl-pill ${tone(ch()?.abs) || "flat"}`}>
          {ch() ? formatPercent(ch()!.pct) : "—"}
        </span>
      </button>
      <Show when={props.editing}>
        <button
          type="button"
          class="wl-list-remove"
          aria-label={`Remove ${ticker}`}
          onClick={() => removeFromWatchlist(props.symbol)}
        >
          <Icon name="trash" />
        </button>
      </Show>
    </div>
  );
}
