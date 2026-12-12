// Pieces shared by the desktop journal panel and the phone journal screen.
import { For, Show, createEffect, createSignal } from "solid-js";
import { errorText } from "../api";
import type { JournalEntry } from "../api/types";
import { splitSymbol } from "../market/format";
import { formatMoney, formatQty } from "../paper/decimal";
import { formatSymbolPrice, formatTime } from "../paper/format";
import { accountById, fillHistory, loadFills, paper } from "../paper/store";
import { Confirm } from "../ui/Modal";
import { journalChanged, openJournalEditor } from "./actions";
import { deleteEntry } from "./api";
import AttachmentGallery from "./AttachmentGallery";
import { Stars } from "./JournalEditor";
import type { JournalList } from "./list";
import { renderMarkdown } from "./markdown";

const ticker = (s: string | null | undefined) => (s ? splitSymbol(s).ticker : "");

/** Account, symbol, tag and date filters. */
export function Filters(props: { list: JournalList; touch?: boolean }) {
  const f = () => props.list.filters();
  return (
    <div class="jr-filters" classList={{ touch: !!props.touch }}>
      <select
        aria-label="Account"
        value={f().accountId ?? ""}
        onChange={(e) => props.list.setFilter("accountId", e.currentTarget.value)}
      >
        <option value="">All accounts</option>
        <For each={paper.accounts}>{(a) => <option value={a.id}>{a.name}</option>}</For>
      </select>
      <input
        type="text"
        aria-label="Symbol"
        placeholder="Symbol"
        autocomplete="off"
        value={f().symbol ?? ""}
        onInput={(e) => props.list.setFilter("symbol", e.currentTarget.value)}
      />
      <input
        type="text"
        aria-label="Tag"
        placeholder="Tag"
        autocomplete="off"
        value={f().tag ?? ""}
        onInput={(e) => props.list.setFilter("tag", e.currentTarget.value)}
      />
      <label class="jr-date">
        <span>From</span>
        <input
          type="date"
          value={f().from ?? ""}
          onChange={(e) => props.list.setFilter("from", e.currentTarget.value)}
        />
      </label>
      <label class="jr-date">
        <span>To</span>
        <input
          type="date"
          value={f().to ?? ""}
          onChange={(e) => props.list.setFilter("to", e.currentTarget.value)}
        />
      </label>
      <Show when={Object.values(f()).some(Boolean)}>
        <button type="button" class="pt-link" onClick={() => props.list.clearFilters()}>
          Clear
        </button>
      </Show>
    </div>
  );
}

/** One line of the list: title, symbol and side, rating, date, tags. */
export function EntryRow(props: {
  entry: JournalEntry;
  current?: boolean;
  onOpen: () => void;
}) {
  const e = () => props.entry;
  return (
    <button
      type="button"
      class="jr-row"
      classList={{ current: !!props.current }}
      aria-current={props.current ? "true" : undefined}
      onClick={() => props.onOpen()}
    >
      <span class="jr-row-top">
        <span class="jr-title">{e().title}</span>
        <span class="muted jr-time">{formatTime(e().created_at)}</span>
      </span>
      <span class="jr-row-meta">
        <Show when={e().symbol}>
          <span>{ticker(e().symbol)}</span>
        </Show>
        <Show when={e().side}>
          <span class={e().side === "long" ? "up" : "down"}>
            {e().side === "long" ? "Long" : "Short"}
          </span>
        </Show>
        <Show when={e().rating}>
          <Stars value={e().rating} />
        </Show>
        <For each={e().tags.slice(0, 4)}>{(t) => <span class="jr-tag">{t}</span>}</For>
      </span>
    </button>
  );
}

/** The full entry: metadata, labels, linked fills and rendered notes. */
export function EntryDetail(props: {
  entry: JournalEntry;
  touch?: boolean;
  onDeleted: () => void;
}) {
  const e = () => props.entry;
  const [confirm, setConfirm] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();

  createEffect(() => {
    const id = e().account_id;
    const h = fillHistory(id);
    if (id && e().fill_ids.length && accountById(id) && !h?.loaded && !h?.loading)
      void loadFills(id);
  });
  const fills = () => {
    const byId = new Map(fillHistory(e().account_id)?.items.map((f) => [f.fill.id, f]));
    return e().fill_ids.map((id) => ({ id, f: byId.get(id) }));
  };

  const remove = async () => {
    setBusy(true);
    setError(undefined);
    try {
      await deleteEntry(e().id);
      setConfirm(false);
      journalChanged();
      props.onDeleted();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <article class="jr-detail" classList={{ touch: !!props.touch }}>
      <header class="jr-detail-head">
        <h3>{e().title}</h3>
        <span class="ds-spacer" />
        <button
          type="button"
          class="pt-act"
          onClick={() => openJournalEditor({ kind: "edit", entry: e() })}
        >
          Edit
        </button>
        <button type="button" class="pt-act" onClick={() => setConfirm(true)}>
          Delete
        </button>
      </header>
      <dl class="jr-meta">
        <dt>Created</dt>
        <dd>{new Date(e().created_at).toLocaleString()}</dd>
        <Show when={e().updated_at !== e().created_at}>
          <dt>Edited</dt>
          <dd>{new Date(e().updated_at).toLocaleString()}</dd>
        </Show>
        <Show when={e().account_id}>
          <dt>Account</dt>
          <dd>{accountById(e().account_id)?.name ?? "Deleted account"}</dd>
        </Show>
        <Show when={e().symbol}>
          <dt>Symbol</dt>
          <dd>
            {e().symbol}
            <Show when={e().side}>
              {" · "}
              <span class={e().side === "long" ? "up" : "down"}>
                {e().side === "long" ? "Long" : "Short"}
              </span>
            </Show>
          </dd>
        </Show>
        <Show when={e().rating}>
          <dt>Rating</dt>
          <dd>
            <Stars value={e().rating} />
          </dd>
        </Show>
        <Show when={e().setup}>
          <dt>Setup</dt>
          <dd>{e().setup}</dd>
        </Show>
        <Show when={e().tags.length}>
          <dt>Tags</dt>
          <dd class="jr-labels">
            <For each={e().tags}>{(t) => <span class="jr-tag">{t}</span>}</For>
          </dd>
        </Show>
        <Show when={e().mistakes.length}>
          <dt>Mistakes</dt>
          <dd class="jr-labels">
            <For each={e().mistakes}>{(t) => <span class="jr-tag down">{t}</span>}</For>
          </dd>
        </Show>
      </dl>
      <Show when={e().fill_ids.length}>
        <h4 class="fm-section">Linked fills</h4>
        <ul class="jr-fills">
          <For each={fills()}>
            {({ id, f }) => (
              <li>
                <span class="muted">#{id}</span>
                <Show when={f} fallback={<span class="muted">not loaded</span>}>
                  {(x) => (
                    <>
                      <span class="muted">{formatTime(x().time)}</span>
                      <span>{ticker(x().fill.symbol)}</span>
                      <span class={x().fill.side === "buy" ? "up" : "down"}>
                        {x().fill.side === "buy" ? "Buy" : "Sell"}
                      </span>
                      <span>
                        {formatQty(x().fill.quantity)} @{" "}
                        {formatSymbolPrice(x().fill.symbol, x().fill.price)}
                      </span>
                      <Show when={x().fill.realized_pnl !== "0"}>
                        <span
                          class={x().fill.realized_pnl.startsWith("-") ? "down" : "up"}
                        >
                          {formatMoney(x().fill.realized_pnl, true)}
                        </span>
                      </Show>
                    </>
                  )}
                </Show>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <Show when={e().id} keyed>
        <AttachmentGallery entry={e()} touch={props.touch} />
      </Show>
      <Show when={e().notes.trim()} fallback={<p class="muted jr-no-notes">No notes.</p>}>
        <div class="jr-md" innerHTML={renderMarkdown(e().notes)} />
      </Show>
      <Show when={confirm()}>
        <Confirm
          title="Delete entry"
          message={
            <p>
              Delete “{e().title}”? This cannot be undone; linked fills stay in the
              account history.
            </p>
          }
          confirm="Delete"
          danger
          mode={props.touch ? "sheet" : "dialog"}
          busy={busy()}
          error={error()}
          onConfirm={() => void remove()}
          onClose={() => setConfirm(false)}
        />
      </Show>
    </article>
  );
}
