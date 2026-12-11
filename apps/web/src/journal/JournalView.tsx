// Desktop "Journal" tab of the bottom panel: filters on top, the entry list on
// the left and the selected entry on the right.
import { For, Show, createMemo, createSignal, onMount } from "solid-js";
import { loadAccounts } from "../paper/store";
import Icon from "../ui/Icon";
import { openJournalEditor } from "./actions";
import { createJournalList } from "./list";
import { EntryDetail, EntryRow, Filters } from "./parts";
import "./journal.css";

export default function JournalView() {
  const list = createJournalList();
  const [selected, setSelected] = createSignal<string>();
  onMount(() => void loadAccounts());

  // The selected entry, or the newest one shown.
  const current = createMemo(
    () => list.entries().find((e) => e.id === selected()) ?? list.entries()[0],
  );

  return (
    <div class="jr">
      <div class="jr-bar">
        <Filters list={list} />
        <span class="ds-spacer" />
        <span class="muted small">
          {list.loaded()
            ? `${list.total().toLocaleString("en-US")} ${list.total() === 1 ? "entry" : "entries"}`
            : ""}
        </span>
        <button
          type="button"
          class="pt-act jr-new"
          onClick={() => openJournalEditor({ kind: "new" })}
        >
          <Icon name="plus" size={14} />
          New entry
        </button>
      </div>
      <div class="jr-split">
        <div class="jr-list" role="list" aria-label="Journal entries">
          <Show when={list.error()}>
            <p class="pt-empty">
              <span class="down">{list.error()}</span>{" "}
              <button type="button" class="pt-link" onClick={list.reload}>
                Retry
              </button>
            </p>
          </Show>
          <Show when={list.loaded() && !list.entries().length && !list.error()}>
            <p class="muted pt-empty">
              {Object.values(list.filters()).some(Boolean)
                ? "No entries match these filters."
                : "No entries yet. Write one, or use “Add to journal” on a fill in Paper Trading."}
            </p>
          </Show>
          <For each={list.entries()}>
            {(e) => (
              <EntryRow
                entry={e}
                current={current()?.id === e.id}
                onOpen={() => setSelected(e.id)}
              />
            )}
          </For>
          <Show when={list.hasMore()}>
            <button
              type="button"
              class="pt-link jr-more"
              disabled={list.loading()}
              onClick={list.more}
            >
              {list.loading() ? "Loading…" : "Load more"}
            </button>
          </Show>
        </div>
        <div class="jr-pane">
          <Show when={current()}>
            {(e) => <EntryDetail entry={e()} onDeleted={() => setSelected(undefined)} />}
          </Show>
        </div>
      </div>
    </div>
  );
}
