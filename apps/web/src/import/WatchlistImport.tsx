import {
  createMemo,
  createResource,
  createSignal,
  createUniqueId,
  For,
  Show,
} from "solid-js";
import { errorText } from "../api";
import { setWatchlist, watchlist } from "../state/workspace";
import { isSection, type WatchItem } from "../state/watchlist";
import { previewWatchlist } from "./api";
import type { ReadFile } from "./files";
import { Fact, Part, plural, Skipped } from "./parts";
import { addEntries, newSymbols, toItems } from "./watchlist";

export default function WatchlistFileImport(props: {
  file: ReadFile;
  onClose: () => void;
}) {
  const group = createUniqueId();
  const [data, { refetch }] = createResource(() => previewWatchlist(props.file.text));
  const [mode, setMode] = createSignal<"add" | "replace">("add");
  const [done, setDone] = createSignal<{ text: string; before: WatchItem[] }>();
  const ready = () => (data.state === "ready" ? data() : undefined);
  const entries = () => ready()?.entries ?? [];
  const symbols = createMemo(() => entries().filter((e) => e.type === "symbol"));
  const fresh = createMemo(() => newSymbols(watchlist(), entries()));
  const current = () => watchlist().filter((i) => !isSection(i)).length;
  const substitutes = createMemo(() =>
    entries().flatMap((e) => (e.type === "symbol" && e.substitute ? [e] : [])),
  );
  const amount = () => (mode() === "add" ? fresh().length : symbols().length);

  const confirm = () => {
    const before = watchlist();
    const n = amount();
    if (mode() === "add") {
      setWatchlist(addEntries(before, entries()));
      setDone({ text: `Added ${plural(n, "symbol")} to your watchlist.`, before });
    } else {
      setWatchlist(toItems(entries()));
      setDone({
        text: `Your watchlist now has the ${plural(n, "symbol")} of this file.`,
        before,
      });
    }
  };

  return (
    <Part title="Watchlist" file={props.file.name}>
      <Show
        when={!done()}
        fallback={
          <>
            <p class="im-done" role="status">
              {done()!.text}
            </p>
            <Skipped
              title="Not imported"
              lines={ready()?.skipped ?? []}
              total={ready()?.skipped.length ?? 0}
            />
            <div class="st-group st-actions im-actions">
              <button type="button" class="pd-btn" onClick={props.onClose}>
                Done
              </button>
              <button
                type="button"
                class="pd-btn"
                onClick={() => {
                  setWatchlist(done()!.before);
                  setDone(undefined);
                }}
              >
                Undo
              </button>
            </div>
          </>
        }
      >
        <Show when={data.loading}>
          <p class="muted">Reading…</p>
        </Show>
        <Show when={data.error as unknown}>
          {(err) => (
            <p class="st-error" role="alert">
              {errorText(err())}{" "}
              <button type="button" class="pd-btn" onClick={() => void refetch()}>
                Try again
              </button>
            </p>
          )}
        </Show>
        <Show when={ready()}>
          {(r) => (
            <>
              <div class="st-group" role="radiogroup" aria-label="What to do">
                <label class="st-row im-choice">
                  <input
                    type="radio"
                    name={group}
                    checked={mode() === "add"}
                    onChange={() => setMode("add")}
                  />
                  <span class="st-row-main">
                    <span>Add to my watchlist</span>
                    <span class="muted">
                      {plural(fresh().length, "new symbol")}
                      {symbols().length > fresh().length
                        ? `, ${symbols().length - fresh().length} already in the list`
                        : ""}
                    </span>
                  </span>
                </label>
                <label class="st-row im-choice">
                  <input
                    type="radio"
                    name={group}
                    checked={mode() === "replace"}
                    onChange={() => setMode("replace")}
                  />
                  <span class="st-row-main">
                    <span>Replace my watchlist</span>
                    <span class="muted">
                      Removes the {plural(current(), "symbol")} in it now
                    </span>
                  </span>
                </label>
              </div>
              <Show when={r().duplicates > 0}>
                <div class="st-group">
                  <Fact label="Listed more than once">
                    {plural(r().duplicates, "entry", "entries")} skipped
                  </Fact>
                </div>
              </Show>
              <Show when={symbols().length}>
                <details class="im-details">
                  <summary>Symbols ({symbols().length.toLocaleString("en-US")})</summary>
                  <table class="im-table">
                    <thead>
                      <tr>
                        <th>In the file</th>
                        <th>Here</th>
                      </tr>
                    </thead>
                    <tbody>
                      <For each={entries()}>
                        {(e) =>
                          e.type === "section" ? (
                            <tr class="im-head">
                              <td colspan="2">{e.title}</td>
                            </tr>
                          ) : (
                            <tr>
                              <td class="im-wrap">{e.source}</td>
                              <td class="im-wrap">{e.symbol}</td>
                            </tr>
                          )
                        }
                      </For>
                    </tbody>
                  </table>
                </details>
              </Show>
              <Show when={substitutes().length}>
                <p class="im-warn">
                  {plural(substitutes().length, "symbol")} from an exchange without a data
                  source here will use another source of the same pair, for example{" "}
                  {substitutes()[0]!.symbol} for {substitutes()[0]!.source}. Prices can
                  differ a little.
                </p>
              </Show>
              <Skipped
                title="Cannot be added"
                lines={r().skipped}
                total={r().skipped.length}
              />
              <p class="muted im-hint">
                Symbols are matched by name. Whether the data source has them shows once
                they are in the list.
              </p>
              <div class="st-group st-actions im-actions">
                <button
                  type="button"
                  class="pd-btn primary"
                  disabled={amount() === 0}
                  onClick={confirm}
                >
                  {amount() === 0
                    ? "Nothing to add"
                    : mode() === "add"
                      ? `Add ${plural(amount(), "symbol")}`
                      : `Replace with ${plural(amount(), "symbol")}`}
                </button>
                <button type="button" class="pd-btn" onClick={props.onClose}>
                  Cancel
                </button>
              </div>
            </>
          )}
        </Show>
        <Show when={data.error as unknown}>
          <div class="st-group st-actions im-actions">
            <button type="button" class="pd-btn" onClick={props.onClose}>
              Close
            </button>
          </div>
        </Show>
      </Show>
    </Part>
  );
}
