import { Match, Show, Switch, createResource, createSignal, onMount } from "solid-js";
import { errorText } from "../api/errors";
import type { CommunityScript, CommunityScriptSummary } from "../api/types";
import Modal from "../ui/Modal";
import { copyToMyScripts, unpublish } from "./community";
import { getCommunityScript } from "./scriptsApi";
import { scriptById } from "./store";

/** A published script: its description and source, to add, copy or (author) unpublish. */
export default function CommunityDetail(props: {
  script: CommunityScriptSummary;
  /** Full screen (phones). */
  full?: boolean;
  /** The primary button: "Add to chart" or "Update to vN". */
  action: string;
  onAction: () => Promise<void>;
  onClose: () => void;
}) {
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal<{ text: string; error?: boolean }>();
  const [loaded] = createResource(
    () => props.script.id,
    async (id): Promise<{ script?: CommunityScript; error?: string }> => {
      try {
        return { script: await getCommunityScript(id) };
      } catch (e) {
        return { error: errorText(e) };
      }
    },
  );

  // Keys belong to this dialog now, not to the list behind it.
  let intro!: HTMLParagraphElement;
  onMount(() => intro.focus());

  const run = async (job: () => Promise<void>) => {
    setBusy(true);
    setMessage(undefined);
    try {
      await job();
    } catch (e) {
      setMessage({ text: errorText(e), error: true });
    } finally {
      setBusy(false);
    }
  };

  const withdraw = () => {
    const id = props.script.script_id;
    if (
      !id ||
      !window.confirm(
        `Unpublish “${props.script.title}”? It leaves the Community list; charts that already use it keep working.`,
      )
    )
      return;
    void run(async () => {
      await unpublish(id);
      props.onClose();
    });
  };

  /** The author already has the script itself. */
  const hasOriginal = () => !!scriptById(props.script.script_id ?? undefined);

  return (
    <Modal
      title={props.script.title}
      mode={props.full ? "full" : "dialog"}
      width={680}
      class="pc-detail"
      onClose={props.onClose}
      footer={
        <>
          <Show when={props.script.mine}>
            <button type="button" class="pd-btn" disabled={busy()} onClick={withdraw}>
              Unpublish
            </button>
            <span class="pd-spacer pc-wide" />
          </Show>
          <Show when={!hasOriginal()}>
            <button
              type="button"
              class="pd-btn"
              disabled={busy() || !loaded()?.script}
              onClick={() => {
                const s = loaded()?.script;
                if (s)
                  setMessage({
                    text: `Copied to My scripts as “${copyToMyScripts(s)}”.`,
                  });
              }}
            >
              {props.full && props.script.mine ? "Copy" : "Copy to my scripts"}
            </button>
          </Show>
          <button
            type="button"
            class="pd-btn primary"
            disabled={busy() || !loaded()?.script}
            onClick={() => void run(props.onAction)}
          >
            {props.action}
          </button>
        </>
      }
    >
      <p class="pc-meta" tabindex="-1" ref={intro}>
        by {props.script.author}
        {props.script.kind === "strategy" ? " · Strategy" : ""} · version{" "}
        {props.script.version} ·{" "}
        {new Date(props.script.updated_at).toLocaleDateString(undefined, {
          dateStyle: "medium",
        })}
      </p>
      <Show when={props.script.description}>
        <p class="pc-desc">{props.script.description}</p>
      </Show>
      <Show when={message()}>
        {(m) => (
          <p class={m().error ? "md-error" : "pc-done"} role="status">
            {m().text}
          </p>
        )}
      </Show>
      <Switch fallback={<p class="muted">Loading the source…</p>}>
        <Match when={loaded()?.script}>
          {(s) => (
            <pre class="pc-code" tabindex="0" aria-label="Source">
              {s().source}
            </pre>
          )}
        </Match>
        <Match when={loaded()?.error}>{(e) => <p class="md-error">{e()}</p>}</Match>
      </Switch>
    </Modal>
  );
}
