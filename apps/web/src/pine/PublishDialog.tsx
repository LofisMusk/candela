import { Show, createEffect, createSignal, createUniqueId, on } from "solid-js";
import { errorText } from "../api/errors";
import Modal from "../ui/Modal";
import { publish, unpublish, usePublication } from "./community";
import { publishPlan } from "./communityModel";
import { scriptById } from "./store";

const MAX_TITLE = 100;
const MAX_DESCRIPTION = 2000;

/** Publish, update or unpublish one of the user's saved indicators or strategies. */
export default function PublishDialog(props: {
  scriptId: string;
  /** Full screen (phones). */
  full?: boolean;
  /** `message` says what happened when something did. */
  onClose: (message?: string) => void;
}) {
  const uid = createUniqueId();
  const info = usePublication(() => props.scriptId);
  const [title, setTitle] = createSignal("");
  const [description, setDescription] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();

  // Start from what is published, else from the script's name.
  createEffect(
    on(
      () => !info.loading,
      (ready) => {
        if (!ready || busy()) return;
        setTitle(info()?.title ?? scriptById(props.scriptId)?.name ?? "");
        setDescription(info()?.description ?? "");
      },
    ),
  );

  const known = () => !info.loading && info() !== undefined;
  const plan = () =>
    publishPlan(info() ?? null, scriptById(props.scriptId)?.source ?? "");

  const run = async (job: () => Promise<string>) => {
    setBusy(true);
    setError(undefined);
    try {
      props.onClose(await job());
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const submit = (e: Event) => {
    e.preventDefault();
    if (busy() || !known() || !title().trim()) return;
    void run(async () => {
      const done = await publish(props.scriptId, title(), description());
      return `Published “${done.title}”, version ${done.version}`;
    });
  };

  const withdraw = () => {
    if (
      !window.confirm(
        `Unpublish “${info()?.title}”? It leaves the Community list; charts that already use it keep working.`,
      )
    )
      return;
    void run(async () => {
      await unpublish(props.scriptId);
      return "Unpublished";
    });
  };

  return (
    <Modal
      title={info()?.published ? "Published script" : "Publish script"}
      mode={props.full ? "full" : "dialog"}
      width={480}
      onClose={() => props.onClose()}
      footer={
        <>
          <Show when={info()?.published}>
            <button type="button" class="pd-btn" disabled={busy()} onClick={withdraw}>
              Unpublish
            </button>
            <span class="pd-spacer pc-wide" />
          </Show>
          <Show when={!props.full}>
            <button type="button" class="pd-btn" onClick={() => props.onClose()}>
              Cancel
            </button>
          </Show>
          <button
            type="submit"
            form={`${uid}-form`}
            class="pd-btn primary"
            disabled={busy() || !known() || !title().trim()}
          >
            {plan().action}
          </button>
        </>
      }
    >
      <form id={`${uid}-form`} class="fm pc-form" onSubmit={submit}>
        <p class="pc-notice">
          The code will be visible to everyone on this server. They can add the script to
          their charts, read its source and make their own copy.
        </p>
        <Show when={known() && plan().note}>
          <p class="pc-meta">{plan().note}</p>
        </Show>
        <Show when={!info.loading && info() === undefined}>
          <p class="md-error">Cannot reach the server.</p>
        </Show>
        <label for={`${uid}-title`}>Title</label>
        <input
          id={`${uid}-title`}
          type="text"
          maxlength={MAX_TITLE}
          autocomplete="off"
          value={title()}
          onInput={(e) => setTitle(e.currentTarget.value)}
        />
        <label for={`${uid}-desc`}>Description</label>
        <textarea
          id={`${uid}-desc`}
          maxlength={MAX_DESCRIPTION}
          placeholder="What it shows and how to read it"
          value={description()}
          onInput={(e) => setDescription(e.currentTarget.value)}
        />
        <Show when={error()}>
          <p class="md-error" role="alert">
            {error()}
          </p>
        </Show>
      </form>
    </Modal>
  );
}
