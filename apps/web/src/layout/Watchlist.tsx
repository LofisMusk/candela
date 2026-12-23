import {
  For,
  Index,
  Show,
  batch,
  createMemo,
  createSignal,
  onCleanup,
  onMount,
  untrack,
  type JSX,
} from "solid-js";
import { openCreateAlert } from "../alerts/store";
import type { PaperSide } from "../api/types";
import { visibleQuote } from "../chart/replay";
import { change, watchQuote } from "../market/quotes";
import {
  formatChange,
  formatPercent,
  formatPrice,
  splitSymbol,
  symbolExchange,
  symbolSource,
  symbolVenue,
} from "../market/format";
import {
  addSection,
  isSection,
  moveEntry,
  moveToSection,
  removeAt,
  renameSection,
  sectionTitle,
  sharedTickers,
} from "../state/watchlist";
import {
  removeFromWatchlist,
  setSymbol,
  setWatchlist,
  symbol,
  watchlist,
} from "../state/workspace";
import ContextMenu from "../ui/ContextMenu";
import Icon from "../ui/Icon";
import SymbolLogo from "../ui/SymbolLogo";
import { copyText } from "../ui/clipboard";
import type { MenuItem } from "../ui/menu";
import { watchMenu, watchSheet } from "./menus";
import { createRowDrag } from "./rowDrag";
import "./watchlist.css";

const tone = (v: number | undefined) =>
  v === undefined ? "" : v > 0 ? "up" : v < 0 ? "down" : "";

/** The list with the line that shows where the dragged rows will go. */
function DragArea(props: {
  drag: ReturnType<typeof createRowDrag>;
  children: JSX.Element;
}) {
  return (
    <div class="wl-drag" classList={{ active: props.drag.active() }}>
      {props.children}
      <Show when={props.drag.line() !== undefined}>
        <div class="wl-drop" style={{ top: `${props.drag.line()}px` }} />
      </Show>
    </div>
  );
}

/**
 * Desktop watchlist table: Symbol | Last | Chg | Chg%. Right click edits the list, rows
 * and sections can be dragged. A held finger opens the menu too, once it lets go.
 */
export function WatchlistTable(props: { onTrade: (side: PaperSide) => void }) {
  const [menu, setMenu] = createSignal<{ x: number; y: number; index: number }>();
  /** Index of the section whose name is being edited. */
  const [renaming, setRenaming] = createSignal<number>();
  const shared = createMemo(() => sharedTickers(watchlist()));
  const drag = createRowDrag({
    list: watchlist,
    setList: setWatchlist,
    onHold: (index, x, y) => setMenu({ x, y, index }),
  });

  const openMenu = (e: MouseEvent, index: number) => {
    if (renaming() === index) return; // the text field has the browser's own menu
    e.preventDefault();
    setMenu({ x: e.clientX, y: e.clientY, index });
  };

  const entries = (i: number) => {
    const list = watchlist();
    const item = list[i]!;
    return watchMenu(list, i, {
      open: () => setSymbol(item),
      // The alert dialog and the order ticket work on the chart's symbol.
      addAlert: () => {
        setSymbol(item);
        openCreateAlert();
      },
      trade: (side) => {
        setSymbol(item);
        props.onTrade(side);
      },
      copySymbol: () => void copyText(item),
      move: (by) => setWatchlist(moveEntry(list, i, by).list),
      addSection: () => {
        setWatchlist(addSection(list, i, "New section"));
        setRenaming(i);
      },
      rename: () => setRenaming(i),
      remove: () => setWatchlist(removeAt(list, i)),
    });
  };

  return (
    <>
      <DragArea drag={drag}>
        <table class="wl-table">
          <thead>
            <tr>
              <th>Symbol</th>
              <th>Last</th>
              <th>Chg</th>
              <th>Chg%</th>
            </tr>
          </thead>
          <tbody ref={drag.attach}>
            <For each={watchlist()}>
              {(item, i) =>
                isSection(item) ? (
                  <tr
                    class="wl-section"
                    classList={{ dragged: drag.isDragged(i()) }}
                    tabIndex={0}
                    onContextMenu={(e) => openMenu(e, i())}
                  >
                    <td colSpan={4}>
                      <Show when={renaming() === i()} fallback={sectionTitle(item)}>
                        <SectionName
                          name={sectionTitle(item)}
                          onDone={(name) => {
                            setRenaming(undefined);
                            if (name !== undefined)
                              setWatchlist(renameSection(watchlist(), i(), name));
                          }}
                        />
                      </Show>
                    </td>
                  </tr>
                ) : (
                  <TableRow
                    symbol={item}
                    dragged={drag.isDragged(i())}
                    showSource={shared().has(splitSymbol(item).ticker)}
                    onContextMenu={(e) => openMenu(e, i())}
                  />
                )
              }
            </For>
          </tbody>
        </table>
      </DragArea>
      <Show when={menu()} keyed>
        {(m) => (
          <ContextMenu
            x={m.x}
            y={m.y}
            label="Watchlist"
            title={untrack(watchlist)[m.index]?.replace(/^###/, "")}
            entries={untrack(() => entries(m.index))}
            onClose={() => setMenu(undefined)}
          />
        )}
      </Show>
    </>
  );
}

/** The name field of a section header: Enter or leaving it saves, Escape does not. */
function SectionName(props: { name: string; onDone: (name?: string) => void }) {
  let input!: HTMLInputElement;
  let done = false;
  const finish = (name?: string) => {
    if (done) return; // removing the field blurs it
    done = true;
    props.onDone(name);
  };
  onMount(() => {
    input.focus();
    input.select();
  });
  return (
    <input
      ref={input}
      class="wl-section-input"
      aria-label="Section name"
      maxLength={60}
      enterkeyhint="done"
      value={props.name}
      onBlur={() => finish(input.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter") finish(input.value);
        else if (e.key === "Escape") finish();
      }}
    />
  );
}

function TableRow(props: {
  symbol: string;
  /** Another row has the same ticker: name the data source. */
  showSource: boolean;
  dragged: boolean;
  onContextMenu: (e: MouseEvent) => void;
}) {
  onCleanup(watchQuote(props.symbol));
  const q = () => visibleQuote(props.symbol);
  const ch = () => change(q());
  const { ticker, provider } = splitSymbol(props.symbol);
  return (
    <tr
      class="wl-row"
      classList={{ selected: symbol() === props.symbol, dragged: props.dragged }}
      tabIndex={0}
      onClick={() => setSymbol(props.symbol)}
      onKeyDown={(e) => {
        if (e.key === "Enter" && e.target === e.currentTarget) setSymbol(props.symbol);
      }}
      onContextMenu={(e) => props.onContextMenu(e)}
      title={[q()?.name ?? ticker, ...symbolVenue(props.symbol, q()?.exchange)].join(
        " · ",
      )}
    >
      <td>
        <SymbolLogo symbol={props.symbol} class="wl-badge" />
        {ticker}
        <Show when={props.showSource}>
          <span class="wl-tag">{symbolSource(props.symbol) ?? provider}</span>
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

/**
 * Phone watchlist: 60 px rows, a coloured change pill, tap opens the chart. In edit mode
 * a tap opens a sheet that moves, renames and removes entries and adds sections. A held
 * row or section can be dragged, in both modes.
 */
export function WatchlistList(props: {
  editing: boolean;
  onOpen: (symbol: string) => void;
}) {
  /** Index of the entry whose sheet is open. */
  const [selected, setSelected] = createSignal<number>();
  /** Index of the section whose name is being edited. */
  const [renaming, setRenaming] = createSignal<number>();
  const drag = createRowDrag({ list: watchlist, setList: setWatchlist });
  const add = (i: number) => {
    setWatchlist(addSection(watchlist(), i, "New section"));
    setRenaming(i);
  };
  return (
    <>
      <DragArea drag={drag}>
        <div class="wl-list" ref={drag.attach}>
          <For each={watchlist()}>
            {(item, i) =>
              isSection(item) ? (
                <Show
                  when={props.editing}
                  fallback={
                    <div
                      class="wl-list-section"
                      classList={{ dragged: drag.isDragged(i()) }}
                    >
                      {sectionTitle(item)}
                    </div>
                  }
                >
                  <Show
                    when={renaming() === i()}
                    fallback={
                      <button
                        type="button"
                        class="wl-list-section edit"
                        classList={{ dragged: drag.isDragged(i()) }}
                        aria-label={`Edit section ${sectionTitle(item)}`}
                        onClick={() => setSelected(i())}
                      >
                        <span>{sectionTitle(item)}</span>
                        <Icon name="dots" />
                      </button>
                    }
                  >
                    <div class="wl-list-section edit">
                      <SectionName
                        name={sectionTitle(item)}
                        onDone={(name) => {
                          setRenaming(undefined);
                          if (name !== undefined)
                            setWatchlist(renameSection(watchlist(), i(), name));
                        }}
                      />
                    </div>
                  </Show>
                </Show>
              ) : (
                <ListRow
                  symbol={item}
                  editing={props.editing}
                  dragged={drag.isDragged(i())}
                  onOpen={() => (props.editing ? setSelected(i()) : props.onOpen(item))}
                />
              )
            }
          </For>
          <Show when={props.editing}>
            <button
              type="button"
              class="wl-list-add"
              onClick={() => add(watchlist().length)}
            >
              <Icon name="plus" />
              Add section
            </button>
          </Show>
        </div>
      </DragArea>
      <Show when={props.editing && watchlist()[selected() ?? -1]}>
        {(item) => (
          <EditSheet
            item={item()}
            index={selected()!}
            onMoved={setSelected}
            onAddSection={add}
            onRename={setRenaming}
            onClose={() => setSelected(undefined)}
          />
        )}
      </Show>
    </>
  );
}

function EditSheet(props: {
  item: string;
  index: number;
  onMoved: (index: number) => void;
  onAddSection: (index: number) => void;
  onRename: (index: number) => void;
  onClose: () => void;
}) {
  const title = () =>
    isSection(props.item) ? sectionTitle(props.item) : splitSymbol(props.item).ticker;
  const entries = createMemo(() => {
    const [list, i] = [watchlist(), props.index];
    const { onAddSection, onMoved, onRename } = props;
    return watchSheet(list, i, {
      move: (by) => {
        const moved = moveEntry(list, i, by);
        batch(() => {
          setWatchlist(moved.list);
          onMoved(moved.index);
        });
      },
      moveTo: (header) => setWatchlist(moveToSection(list, i, header)),
      addSection: () => onAddSection(i),
      rename: () => onRename(i),
      remove: () => setWatchlist(removeAt(list, i)),
    });
  });
  const row = (entry: MenuItem) => (
    <button
      type="button"
      class="wl-sheet-row"
      classList={{ danger: entry.danger }}
      onClick={() => {
        props.onClose();
        entry.run();
      }}
    >
      <span>{entry.label}</span>
      <Show when={entry.icon} keyed>
        {(name) => <Icon name={name} />}
      </Show>
    </button>
  );
  return (
    <div class="ms-scrim" onClick={() => props.onClose()}>
      <div
        class="ms-sheet wl-sheet"
        role="dialog"
        aria-label={`Edit ${title()}`}
        onClick={(e) => e.stopPropagation()}
      >
        <span class="ms-grab" />
        <h2>{title()}</h2>
        <div class="wl-steps">
          {/* By index, so the button keeps the focus after a move. */}
          <Index each={entries().steps}>
            {(step) => (
              <button
                type="button"
                disabled={step().disabled}
                onClick={() => step().run()}
              >
                <Icon name={step().icon!} />
                {step().label}
              </button>
            )}
          </Index>
        </div>
        <Show when={entries().to.length}>
          <h3>Move to section</h3>
          <For each={entries().to}>{row}</For>
        </Show>
        <div class="wl-sheet-rest">
          <For each={entries().rest}>{row}</For>
        </div>
      </div>
    </div>
  );
}

function ListRow(props: {
  symbol: string;
  editing: boolean;
  dragged: boolean;
  onOpen: () => void;
}) {
  onCleanup(watchQuote(props.symbol));
  const q = () => visibleQuote(props.symbol);
  const ch = () => change(q());
  const { ticker } = splitSymbol(props.symbol);
  return (
    <div class="wl-list-row" classList={{ dragged: props.dragged }}>
      <button
        type="button"
        class="wl-list-main"
        aria-label={props.editing ? `Edit ${ticker}` : undefined}
        onClick={() => props.onOpen()}
      >
        <SymbolLogo symbol={props.symbol} class="wl-badge large" />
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
        <Show
          when={!props.editing}
          fallback={
            <span class="wl-list-dots">
              <Icon name="dots" />
            </span>
          }
        >
          <span class="wl-list-last">
            {q()?.last !== undefined ? formatPrice(q()!.last!, q()!.decimals) : "—"}
          </span>
          <span class={`wl-pill ${tone(ch()?.abs) || "flat"}`}>
            {ch() ? formatPercent(ch()!.pct) : "—"}
          </span>
        </Show>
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
