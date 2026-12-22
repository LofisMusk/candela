import { For, Match, Show, Switch, createSignal } from "solid-js";
import { Portal } from "solid-js/web";
import Icon from "../ui/Icon";
import {
  addNewScriptToChart,
  declaredTitle,
  exportScript,
  pickScriptFile,
  readScriptFile,
} from "./actions";
import PublishDialog from "./PublishDialog";
import { usePublication } from "./community";
import { ImportError, fetchScript } from "./importUrl";
import { ensureLibraries } from "./libraries";
import {
  addChartIndicator,
  deleteScript,
  pineEngine,
  saveScript,
  scriptById,
  scriptOnChart,
  scriptsProblem,
  uniqueScriptName,
  updateScriptOnChart,
  userScripts,
} from "./store";
import "./pine.css";
import "./scripts-screen.css";

type Mode =
  { kind: "list" } | { kind: "view"; id: string } | { kind: "paste" } | { kind: "link" };

/**
 * Pine scripts on phones (More → Pine scripts): the library with read-only
 * source, add to chart, paste, file and link import. The full editor is
 * desktop-only in M1.
 */
export default function ScriptsScreen(props: {
  onClose: () => void;
  onAdded?: () => void;
}) {
  const [mode, setMode] = createSignal<Mode>({ kind: "list" });
  const [text, setText] = createSignal("");
  const [link, setLink] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal<{ text: string; error?: boolean }>();

  const back = () => {
    setMessage(undefined);
    if (mode().kind === "list") props.onClose();
    else setMode({ kind: "list" });
  };

  const sorted = () =>
    userScripts()
      .slice()
      .sort((a, b) => b.updated - a.updated);
  const current = () => {
    const m = mode();
    return m.kind === "view" ? scriptById(m.id) : undefined;
  };

  const [publishing, setPublishing] = createSignal<string>();
  /** Libraries are published as versions, from the desktop editor. */
  const publishable = () => {
    const s = current();
    return !!s && pineEngine()?.compilePine(s.source).kind !== "library";
  };
  const publication = usePublication(() => (publishable() ? current()?.id : undefined));

  const openPublish = async (id: string) => {
    const source = scriptById(id)?.source ?? "";
    const engine = pineEngine();
    if (engine) await ensureLibraries(engine, [source]);
    const err = compileError(source);
    if (err) setMessage({ text: `Line ${err.line}: ${err.message}`, error: true });
    else setPublishing(id);
  };

  const store = (s: { name: string; source: string }) => {
    const created = saveScript({
      name: uniqueScriptName(declaredTitle(s.source) ?? s.name),
      source: s.source,
    });
    setMode({ kind: "view", id: created.id });
    setMessage({ text: "Imported" });
  };

  const fail = (err: unknown, fallback: string) =>
    setMessage({
      text: err instanceof ImportError ? err.message : fallback,
      error: true,
    });

  const importFile = async () => {
    const f = await pickScriptFile();
    if (!f) return;
    try {
      store(await readScriptFile(f));
    } catch (err) {
      fail(err, "Could not read the file");
    }
  };

  const importLink = async (e: Event) => {
    e.preventDefault();
    setBusy(true);
    setMessage(undefined);
    try {
      store(await fetchScript(link()));
      setLink("");
    } catch (err) {
      fail(err, "Import failed");
    } finally {
      setBusy(false);
    }
  };

  const savePasted = () => {
    if (!text().trim()) return;
    store({ name: "Pasted script", source: text() });
    setText("");
  };

  const compileError = (source: string) => {
    const r = pineEngine()?.compilePine(source);
    return r && !r.ok ? r.diagnostics[0] : undefined;
  };

  const addToChart = (id: string) => {
    const s = scriptById(id);
    if (!s) return;
    const err = compileError(s.source);
    if (err) {
      setMessage({ text: `Line ${err.line}: ${err.message}`, error: true });
      return;
    }
    if (scriptOnChart(id)) updateScriptOnChart(id, s.source);
    else addChartIndicator({ kind: "script", scriptId: id, source: s.source });
    props.onAdded?.();
  };

  const remove = (id: string) => {
    const s = scriptById(id);
    const stays = publication()?.published
      ? " It stays published; unpublish it first to withdraw it."
      : "";
    if (!s || !window.confirm(`Delete “${s.name}”?${stays}`)) return;
    deleteScript(id);
    setMode({ kind: "list" });
  };

  const title = () => {
    const m = mode();
    if (m.kind === "view") return current()?.name ?? "Script";
    if (m.kind === "paste") return "Paste a script";
    if (m.kind === "link") return "Import from a link";
    return "Pine scripts";
  };

  return (
    <Portal>
      <div class="pd-scrim full">
        <div
          class="pd-dialog full sc"
          role="dialog"
          aria-modal="true"
          aria-label={title()}
        >
          <div class="pd-head">
            <button type="button" class="sc-icon" aria-label="Back" onClick={back}>
              <Icon name="back" />
            </button>
            <h2>{title()}</h2>
            <span class="pd-spacer" />
            <Show when={mode().kind === "paste"}>
              <button
                type="button"
                class="pd-text-btn strong"
                disabled={!text().trim()}
                onClick={savePasted}
              >
                Save
              </button>
            </Show>
          </div>
          <Show when={message()}>
            {(m) => <p class={`sc-msg ${m().error ? "error" : ""}`}>{m().text}</p>}
          </Show>
          <Show when={scriptsProblem()}>
            {(p) => <p class="sc-msg error">Scripts not synced: {p().message}</p>}
          </Show>
          <Switch>
            <Match when={mode().kind === "list"}>
              <div class="sc-body">
                <div class="sc-actions">
                  <button type="button" onClick={() => setMode({ kind: "paste" })}>
                    <Icon name="text" />
                    Paste
                  </button>
                  <button type="button" onClick={() => void importFile()}>
                    <Icon name="install" />
                    File
                  </button>
                  <button type="button" onClick={() => setMode({ kind: "link" })}>
                    <Icon name="share" />
                    Link
                  </button>
                </div>
                <ul class="sc-list">
                  <For each={sorted()}>
                    {(s) => (
                      <li>
                        <button
                          type="button"
                          onClick={() => setMode({ kind: "view", id: s.id })}
                        >
                          <span class="sc-name">{s.name}</span>
                          <span class="muted">
                            {scriptOnChart(s.id) ? "On chart · " : ""}
                            {new Date(s.updated).toLocaleDateString()}
                          </span>
                          <Icon name="chev" class="sc-chev" />
                        </button>
                      </li>
                    )}
                  </For>
                </ul>
                <Show when={sorted().length === 0}>
                  <p class="muted sc-empty">
                    No scripts yet. Paste one, pick a .pine file or import it from a
                    GitHub or Gist link. The full editor is on the desktop layout.
                  </p>
                </Show>
              </div>
            </Match>
            <Match when={current()}>
              {(s) => (
                <>
                  <Show when={publishable()}>
                    <div class="sc-publish">
                      <span class="muted">
                        {publication()?.published
                          ? `In Community, version ${publication()!.version}`
                          : publication() === null || publication()
                            ? "Not published"
                            : ""}
                      </span>
                      <button
                        type="button"
                        class="pd-btn"
                        disabled={!pineEngine()}
                        onClick={() => void openPublish(s().id)}
                      >
                        {publication()?.published ? "Update or unpublish…" : "Publish…"}
                      </button>
                    </div>
                  </Show>
                  <pre class="sc-code">{s().source}</pre>
                  <div class="sc-foot">
                    <button type="button" class="pd-btn" onClick={() => remove(s().id)}>
                      Delete
                    </button>
                    <button
                      type="button"
                      class="pd-btn"
                      onClick={() => exportScript(s().name, s().source)}
                    >
                      Export
                    </button>
                    <span class="pd-spacer" />
                    <button
                      type="button"
                      class="pd-btn primary"
                      disabled={!pineEngine()}
                      onClick={() => addToChart(s().id)}
                    >
                      {scriptOnChart(s().id) ? "Update on chart" : "Add to chart"}
                    </button>
                  </div>
                </>
              )}
            </Match>
            <Match when={mode().kind === "paste"}>
              <textarea
                class="sc-paste"
                placeholder={'//@version=6\nindicator("My script")\nplot(close)'}
                spellcheck={false}
                autocapitalize="off"
                autocomplete="off"
                value={text()}
                onInput={(e) => setText(e.currentTarget.value)}
              />
              <Show when={text().trim()}>
                <div class="sc-foot">
                  <span class="pd-spacer" />
                  <button
                    type="button"
                    class="pd-btn primary"
                    disabled={!pineEngine()}
                    onClick={() => {
                      const r = addNewScriptToChart("Pasted script", text());
                      if (r.ok) {
                        setText("");
                        props.onAdded?.();
                      } else
                        setMessage({
                          text: `Line ${r.diagnostics[0]?.line}: ${r.diagnostics[0]?.message}`,
                          error: true,
                        });
                    }}
                  >
                    Save and add to chart
                  </button>
                </div>
              </Show>
            </Match>
            <Match when={mode().kind === "link"}>
              <form class="sc-body sc-link" onSubmit={importLink}>
                <input
                  type="url"
                  inputmode="url"
                  autocapitalize="off"
                  placeholder="https://github.com/…/script.pine"
                  value={link()}
                  onInput={(e) => setLink(e.currentTarget.value)}
                />
                <button
                  type="submit"
                  class="pd-btn primary"
                  disabled={busy() || !link().trim()}
                >
                  {busy() ? "Importing…" : "Import"}
                </button>
                <p class="muted">
                  GitHub files, Gists and raw links work. Scripts can't be imported from
                  tradingview.com; paste the source instead.
                </p>
              </form>
            </Match>
          </Switch>
        </div>
      </div>
      <Show when={publishing()} keyed>
        {(id) => (
          <PublishDialog
            scriptId={id}
            full
            onClose={(text) => {
              setPublishing(undefined);
              if (text) setMessage({ text });
            }}
          />
        )}
      </Show>
    </Portal>
  );
}
