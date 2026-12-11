// Create or edit a journal entry: title, symbol, side, Markdown notes with a
// preview, tags, rating, setup and mistake labels, and fills of one paper
// account. A dialog on desktop, a full-screen page on phones.
import { For, Show, createEffect, createMemo, createSignal, on, onMount } from "solid-js";
import { errorText, isApiError } from "../api";
import type { JournalEntry, JournalEntryInput, JournalSide } from "../api/types";
import { splitSymbol } from "../market/format";
import { formatMoney, formatQty } from "../paper/decimal";
import { formatSymbolPrice, formatTime } from "../paper/format";
import { fillHistory, loadAccounts, loadFills, paper } from "../paper/store";
import Icon from "../ui/Icon";
import Modal from "../ui/Modal";
import { journalChanged, openJournalEditor, type JournalEditRequest } from "./actions";
import { createEntry, splitLabels, updateEntry, validateEntry } from "./api";
import { renderMarkdown } from "./markdown";
import "./journal.css";

const isApple =
  /Mac|iPhone|iPad/.test(navigator.platform) || /Mac OS X/.test(navigator.userAgent);

export default function JournalEditor(props: {
  request: JournalEditRequest;
  sheet?: boolean;
  onSaved?: (entry: JournalEntry) => void;
}) {
  const editing = props.request.kind === "edit" ? props.request.entry : undefined;
  const pre: Partial<JournalEntryInput> =
    props.request.kind === "edit" ? props.request.entry : (props.request.prefill ?? {});

  const [title, setTitle] = createSignal(pre.title ?? "");
  const [symbol, setSymbol] = createSignal(pre.symbol ?? "");
  const [side, setSide] = createSignal<JournalSide | null>(pre.side ?? null);
  const [notes, setNotes] = createSignal(pre.notes ?? "");
  const [preview, setPreview] = createSignal(false);
  const [tags, setTags] = createSignal((pre.tags ?? []).join(", "));
  const [mistakes, setMistakes] = createSignal((pre.mistakes ?? []).join(", "));
  const [setup, setSetup] = createSignal(pre.setup ?? "");
  const [rating, setRating] = createSignal<number | null>(pre.rating ?? null);
  const [accountId, setAccountId] = createSignal<string | null>(pre.account_id ?? null);
  const [fillIds, setFillIds] = createSignal<number[]>(pre.fill_ids ?? []);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [fieldErrors, setFieldErrors] = createSignal<Record<string, string>>({});

  onMount(() => void loadAccounts());
  // Fills belong to one account: load its history when one is picked.
  createEffect(
    on(accountId, (id) => {
      const h = fillHistory(id);
      if (id && !h?.loaded && !h?.loading) void loadFills(id);
    }),
  );

  const history = () => fillHistory(accountId());
  const linked = createMemo(() => new Set(fillIds()));
  /** Linked fills that are not in the loaded pages (older ones): shown as ids. */
  const unseen = createMemo(() => {
    const seen = new Set(history()?.items.map((f) => f.fill.id));
    return fillIds().filter((id) => !seen.has(id));
  });

  const toggleFill = (id: number, on: boolean) =>
    setFillIds((ids) =>
      on ? [...new Set([...ids, id])].sort((a, b) => a - b) : ids.filter((x) => x !== id),
    );

  const pickAccount = (id: string) => {
    setAccountId(id || null);
    setFillIds([]);
  };

  const input = (): JournalEntryInput => ({
    title: title().trim(),
    notes: notes(),
    account_id: accountId(),
    fill_ids: accountId() ? fillIds() : [],
    symbol: symbol().trim() ? symbol().trim().toUpperCase() : null,
    side: side(),
    tags: splitLabels(tags(), true),
    rating: rating(),
    setup: setup().trim() || null,
    mistakes: splitLabels(mistakes()),
  });

  const close = () => openJournalEditor(null);

  const save = async (e?: Event) => {
    e?.preventDefault();
    setError(undefined);
    const body = input();
    const errs = validateEntry(body);
    setFieldErrors(errs);
    if (Object.keys(errs).length) return;
    setBusy(true);
    try {
      const saved = editing
        ? await updateEntry(editing.id, body)
        : await createEntry(body);
      journalChanged();
      props.onSaved?.(saved);
      close();
    } catch (err) {
      if (isApiError(err) && err.fieldErrors.length)
        setFieldErrors(
          Object.fromEntries(
            err.fieldErrors.map((f) => [f.field.split(/[.[]/)[0], f.message]),
          ),
        );
      setError(errorText(err));
    } finally {
      setBusy(false);
    }
  };

  const hint = (key: string, text?: string) => (
    <Show when={fieldErrors()[key] ?? text}>
      <div class="fm-hint" classList={{ "jr-err": !!fieldErrors()[key] }}>
        {fieldErrors()[key] ?? text}
      </div>
    </Show>
  );

  const textRow = (
    id: string,
    label: string,
    value: () => string,
    set: (v: string) => void,
    help?: string,
  ) => (
    <div class="fm-row">
      <label for={`je-${id}`}>{label}</label>
      <div>
        <input
          id={`je-${id}`}
          type="text"
          autocomplete="off"
          value={value()}
          aria-invalid={!!fieldErrors()[id]}
          onInput={(e) => set(e.currentTarget.value)}
        />
        {hint(id, help)}
      </div>
    </div>
  );

  return (
    <Modal
      title={editing ? "Edit journal entry" : "New journal entry"}
      mode={props.sheet ? "full" : "dialog"}
      width={640}
      class="je"
      onClose={close}
      actions={
        <Show when={props.sheet}>
          <button
            type="button"
            class="pd-text-btn strong"
            disabled={busy()}
            onClick={() => void save()}
          >
            Save
          </button>
        </Show>
      }
      footer={
        <Show when={!props.sheet}>
          <span class="fm-hint je-keys">{isApple ? "⌘" : "Ctrl"}+Enter saves</span>
          <button type="button" class="pd-btn" onClick={close}>
            Cancel
          </button>
          <button
            type="button"
            class="pd-btn primary"
            disabled={busy()}
            onClick={() => void save()}
          >
            {editing ? "Save" : "Create"}
          </button>
        </Show>
      }
    >
      <form
        class="fm"
        onSubmit={(e) => void save(e)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            void save();
          }
        }}
      >
        {textRow("title", "Title", title, setTitle)}
        {textRow(
          "symbol",
          "Symbol",
          symbol,
          setSymbol,
          "Empty = from the first linked fill",
        )}
        <div class="fm-row">
          <span class="fm-label">Side</span>
          <div class="seg je-side" role="radiogroup" aria-label="Side">
            <For each={[null, "long", "short"] as (JournalSide | null)[]}>
              {(s) => (
                <button
                  type="button"
                  role="radio"
                  aria-checked={side() === s}
                  classList={{ on: side() === s }}
                  onClick={() => setSide(s)}
                >
                  {s === null ? "—" : s === "long" ? "Long" : "Short"}
                </button>
              )}
            </For>
          </div>
        </div>
        <div class="fm-row">
          <span class="fm-label">Rating</span>
          <Stars value={rating()} onChange={setRating} touch={props.sheet} />
        </div>
        {textRow("setup", "Setup", setup, setSetup)}
        {textRow("tags", "Tags", tags, setTags, "Comma-separated, e.g. breakout, btc")}
        {textRow("mistakes", "Mistakes", mistakes, setMistakes, "Comma-separated")}

        <div class="je-notes-head">
          <h3 class="fm-section">Notes</h3>
          <div class="seg je-mode" role="tablist" aria-label="Notes view">
            <button
              type="button"
              role="tab"
              aria-selected={!preview()}
              classList={{ on: !preview() }}
              onClick={() => setPreview(false)}
            >
              Write
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={preview()}
              classList={{ on: preview() }}
              onClick={() => setPreview(true)}
            >
              Preview
            </button>
          </div>
        </div>
        <Show
          when={preview()}
          fallback={
            <textarea
              aria-label="Notes (Markdown)"
              value={notes()}
              placeholder="Markdown: **bold**, *italic*, lists, > quotes, `code`, links"
              aria-invalid={!!fieldErrors().notes}
              onInput={(e) => setNotes(e.currentTarget.value)}
            />
          }
        >
          <div
            class="jr-md je-preview"
            innerHTML={
              notes().trim() ? renderMarkdown(notes()) : "<p>Nothing to preview.</p>"
            }
          />
        </Show>
        {hint("notes")}

        <h3 class="fm-section">Linked fills</h3>
        <div class="fm-row">
          <label for="je-account">Paper account</label>
          <select
            id="je-account"
            value={accountId() ?? ""}
            onChange={(e) => pickAccount(e.currentTarget.value)}
          >
            <option value="">None</option>
            <For each={paper.accounts}>
              {(a) => <option value={a.id}>{a.name}</option>}
            </For>
            <Show when={accountId() && !paper.accounts.some((a) => a.id === accountId())}>
              <option value={accountId()!}>Deleted account</option>
            </Show>
          </select>
        </div>
        <Show when={accountId()}>
          <div class="je-fills" classList={{ touch: !!props.sheet }}>
            <Show
              when={history()?.items.length}
              fallback={
                <p class="muted je-fills-note">
                  {history()?.error ??
                    (history()?.loaded ? "No fills yet." : "Loading fills…")}
                </p>
              }
            >
              <For each={history()!.items}>
                {(f) => (
                  <label class="je-fill">
                    <input
                      type="checkbox"
                      checked={linked().has(f.fill.id)}
                      onChange={(e) => toggleFill(f.fill.id, e.currentTarget.checked)}
                    />
                    <span class="muted">{formatTime(f.time)}</span>
                    <span>{splitSymbol(f.fill.symbol).ticker}</span>
                    <span class={f.fill.side === "buy" ? "up" : "down"}>
                      {f.fill.side === "buy" ? "Buy" : "Sell"}
                    </span>
                    <span class="n">
                      {formatQty(f.fill.quantity)} @{" "}
                      {formatSymbolPrice(f.fill.symbol, f.fill.price)}
                    </span>
                    <span class="n muted">
                      {f.fill.realized_pnl === "0"
                        ? ""
                        : formatMoney(f.fill.realized_pnl, true)}
                    </span>
                  </label>
                )}
              </For>
              <Show when={history()!.next !== null}>
                <button
                  type="button"
                  class="pt-link je-older"
                  disabled={history()!.loading}
                  onClick={() => void loadFills(accountId()!, true)}
                >
                  {history()!.loading ? "Loading…" : "Load older fills"}
                </button>
              </Show>
            </Show>
          </div>
          <Show when={unseen().length}>
            <div class="fm-hint">
              Also linked:{" "}
              {unseen()
                .map((id) => `#${id}`)
                .join(", ")}{" "}
              <button
                type="button"
                class="pt-link"
                onClick={() =>
                  setFillIds(fillIds().filter((id) => !unseen().includes(id)))
                }
              >
                Unlink
              </button>
            </div>
          </Show>
          {hint("fill_ids", fillIds().length ? `${fillIds().length} linked` : undefined)}
        </Show>

        <Show when={error()}>
          <p class="md-error" role="alert">
            {error()}
          </p>
        </Show>
        <button type="submit" hidden />
      </form>
    </Modal>
  );
}

/** 1–5 stars; clicking the current value clears it. */
export function Stars(props: {
  value: number | null | undefined;
  onChange?: (v: number | null) => void;
  touch?: boolean;
}) {
  return (
    <span
      class="jr-stars"
      classList={{ touch: !!props.touch, ro: !props.onChange }}
      role={props.onChange ? "radiogroup" : "img"}
      aria-label={props.value ? `Rating ${props.value} of 5` : "No rating"}
    >
      <For each={[1, 2, 3, 4, 5]}>
        {(n) =>
          props.onChange ? (
            <button
              type="button"
              role="radio"
              aria-checked={props.value === n}
              aria-label={`${n} of 5`}
              classList={{ on: (props.value ?? 0) >= n }}
              onClick={() => props.onChange!(props.value === n ? null : n)}
            >
              <Icon name="star" size={props.touch ? 24 : 16} />
            </button>
          ) : (
            <span classList={{ on: (props.value ?? 0) >= n }}>
              <Icon name="star" size={12} />
            </span>
          )
        }
      </For>
    </span>
  );
}
