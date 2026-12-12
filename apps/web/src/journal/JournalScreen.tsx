// Phone journal (More → Journal): a full-screen list, then one entry per page.
// The editor opens as its own full-screen page (rendered by MobileShell).
import { For, Show, createMemo, createSignal, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { loadAccounts } from "../paper/store";
import Icon from "../ui/Icon";
import { openJournalEditor } from "./actions";
import { activeFilterCount, createJournalList } from "./list";
import { EntryDetail, EntryRow, Filters } from "./parts";
import "./journal.css";

export default function JournalScreen(props: { onClose: () => void }) {
  const list = createJournalList();
  const [open, setOpen] = createSignal<string>();
  const [filtersShown, setFiltersShown] = createSignal(false);
  onMount(() => void loadAccounts());
  const entry = createMemo(() => list.entries().find((e) => e.id === open()));

  return (
    <Portal>
      <div class="pd-scrim full">
        <div
          class="pd-dialog full jr-screen"
          role="dialog"
          aria-modal="true"
          aria-label="Journal"
        >
          <div class="pd-head">
            <button
              type="button"
              class="pd-icon md-back"
              aria-label="Back"
              onClick={() => (entry() ? setOpen(undefined) : props.onClose())}
            >
              <Icon name="back" size={22} />
            </button>
            <h2>{entry() ? "Entry" : "Journal"}</h2>
            <span class="pd-spacer" />
            <Show when={!entry()}>
              <button
                type="button"
                class="pd-text-btn"
                aria-pressed={filtersShown()}
                onClick={() => setFiltersShown(!filtersShown())}
              >
                Filter
                <Show when={activeFilterCount(list.filters())}>
                  {(n) => <> ({n()})</>}
                </Show>
              </button>
              <button
                type="button"
                class="pd-icon md-back"
                aria-label="New entry"
                onClick={() => openJournalEditor({ kind: "new" })}
              >
                <Icon name="plus" size={22} />
              </button>
            </Show>
          </div>
          <Show
            when={entry()}
            fallback={
              <div class="jr-screen-body">
                <Show when={filtersShown()}>
                  <Filters list={list} touch />
                </Show>
                <Show when={list.error()}>
                  <p class="tr-note">
                    <span class="down">{list.error()}</span>{" "}
                    <button type="button" class="pt-link" onClick={list.reload}>
                      Retry
                    </button>
                  </p>
                </Show>
                <Show when={list.loaded() && !list.entries().length && !list.error()}>
                  <p class="muted tr-note">
                    {activeFilterCount(list.filters())
                      ? "No entries match these filters."
                      : "No entries yet. Tap + to write one, or use “Add to journal” on a fill in Trade → History."}
                  </p>
                </Show>
                <div class="jr-list touch" role="list">
                  <For each={list.entries()}>
                    {(e) => <EntryRow entry={e} onOpen={() => setOpen(e.id)} />}
                  </For>
                </div>
                <Show when={list.hasMore()}>
                  <button
                    type="button"
                    class="ms-row jr-more-touch"
                    disabled={list.loading()}
                    onClick={list.more}
                  >
                    {list.loading() ? "Loading…" : "Load more"}
                  </button>
                </Show>
              </div>
            }
          >
            {(e) => (
              <div class="jr-screen-body">
                <EntryDetail entry={e()} touch onDeleted={() => setOpen(undefined)} />
              </div>
            )}
          </Show>
        </div>
      </div>
    </Portal>
  );
}
