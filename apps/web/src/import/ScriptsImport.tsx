import { createMemo, createResource, createSignal, For, Show } from "solid-js";
import { ensureLibraries } from "../pine/libraries";
import {
  createScripts,
  flushScripts,
  pineEngine,
  scriptsProblem,
  scriptSyncState,
  userScripts,
} from "../pine/store";
import { loadPine } from "../chart/engine";
import type { ReadFile } from "./files";
import { Part, plural } from "./parts";
import { isSaved, planScripts, type ScriptPlan } from "./scripts";

const LABEL: Record<ScriptPlan["status"], string> = {
  ok: "Compiles",
  error: "Does not compile",
  unchecked: "Not checked",
  copy: "Skipped",
  limit: "No room",
};

export default function ScriptsImport(props: { files: ReadFile[]; onClose: () => void }) {
  // Libraries the scripts import are fetched first, so a script is not reported
  // as broken only because the engine does not know them yet.
  const [engine] = createResource(async () => {
    const e = pineEngine() ?? (await loadPine().catch(() => undefined));
    if (e)
      await ensureLibraries(
        e,
        props.files.map((f) => f.text),
      );
    return { engine: e };
  });
  const [saved, setSaved] = createSignal<{ plan: ScriptPlan[]; ids: string[] }>();
  const [saving, setSaving] = createSignal(false);
  const plan = createMemo(() => {
    if (saved()) return saved()!.plan;
    const e = engine();
    if (!e) return [];
    const compile = e.engine;
    return planScripts(
      props.files,
      userScripts(),
      compile && ((source) => compile.compilePine(source)),
    );
  });
  const toSave = createMemo(() => plan().filter(isSaved));
  const count = (s: ScriptPlan["status"]) => plan().filter((p) => p.status === s).length;
  /** Saved here, but not on the server (yet). */
  const unsent = () =>
    saved()?.ids.filter((id) => !scriptSyncState(id)?.synced).length ?? 0;

  const confirm = async () => {
    const now = plan();
    const items = toSave();
    setSaving(true);
    const ids = createScripts(items.map((p) => ({ name: p.name, source: p.source })));
    setSaved({ plan: now, ids });
    await flushScripts();
    setSaving(false);
  };

  const summary = () => {
    const parts = [
      count("ok") && `${count("ok")} compile`,
      count("error") && `${count("error")} do not compile`,
      count("unchecked") && `${count("unchecked")} not checked`,
      count("copy") && `${count("copy")} skipped, same as another script`,
      count("limit") && `${count("limit")} over the limit of 500 scripts`,
    ];
    return parts.filter(Boolean).join(" · ");
  };

  return (
    <Part title="Pine scripts" file={plural(props.files.length, "file")}>
      <Show when={!engine.loading} fallback={<p class="muted">Compiling…</p>}>
        <Show when={saved()}>
          <p class="im-done" role="status">
            Saved {plural(saved()!.ids.length, "script")}. They are in My scripts, in the
            indicators dialog and the Pine editor.
          </p>
        </Show>
        <Show when={saved() && !saving() && unsent() > 0}>
          <p class="st-error" role="alert">
            {plural(unsent(), "script")} not on the server yet
            {scriptsProblem() ? `: ${scriptsProblem()!.message}` : "."}
          </p>
        </Show>
        <p class="muted im-hint">{summary()}</p>
        <div class="st-group im-list">
          <For each={plan()}>
            {(p) => (
              <div class="st-row">
                <span class="st-row-main">
                  <span>{p.name || p.file}</span>
                  <Show when={p.name}>
                    <span class="muted">{p.file}</span>
                  </Show>
                  <Show when={p.status === "error"}>
                    <span class="im-code">{p.detail}</span>
                  </Show>
                  <Show when={p.status === "copy"}>
                    <span class="muted">Same text as {p.detail}</span>
                  </Show>
                </span>
                <span
                  class="im-status"
                  classList={{
                    "st-ok": p.status === "ok",
                    "st-error": p.status === "error" || p.status === "limit",
                    muted: p.status === "copy" || p.status === "unchecked",
                  }}
                >
                  {LABEL[p.status]}
                </span>
              </div>
            )}
          </For>
        </div>
        <Show when={!saved() && count("error") > 0}>
          <p class="muted im-hint">
            Scripts that do not compile are saved too, so you can fix them in the editor.
          </p>
        </Show>
        <div class="st-group st-actions im-actions">
          <Show
            when={!saved()}
            fallback={
              <button
                type="button"
                class="pd-btn"
                disabled={saving()}
                onClick={props.onClose}
              >
                {saving() ? "Saving…" : "Done"}
              </button>
            }
          >
            <button
              type="button"
              class="pd-btn primary"
              disabled={toSave().length === 0}
              onClick={() => void confirm()}
            >
              {toSave().length
                ? `Save ${plural(toSave().length, "script")}`
                : "Nothing to save"}
            </button>
            <button type="button" class="pd-btn" onClick={props.onClose}>
              Cancel
            </button>
          </Show>
        </div>
      </Show>
    </Part>
  );
}
