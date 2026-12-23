// The parts of a template list: the "save as" form, the rows, and the question before
// something is overwritten or deleted. Used for indicator and drawing templates.
import { For, Show, type JSX } from "solid-js";
import Icon from "../ui/Icon";
import { Confirm } from "../ui/Modal";
import type { TemplateItem, Templates } from "./controller";
import "../pine/pine.css";
import "../ui/modal.css";
import "./templates.css";

export function SaveTemplate<T extends TemplateItem>(props: {
  templates: Templates<T>;
  placeholder: string;
  disabled?: boolean;
  focus?: boolean;
  onSaved?: () => void;
}) {
  const t = () => props.templates;
  return (
    <form
      class="fm tp-save"
      onSubmit={(e) => {
        e.preventDefault();
        if (!props.disabled)
          void t()
            .save()
            .then((ok) => ok && props.onSaved?.());
      }}
    >
      <input
        ref={(el) => props.focus && queueMicrotask(() => el.focus())}
        type="text"
        maxLength={100}
        placeholder={props.placeholder}
        aria-label="Template name"
        value={t().name()}
        onInput={(e) => t().setName(e.currentTarget.value)}
      />
      <button
        type="submit"
        class="pd-btn primary"
        disabled={t().busy() || !t().name().trim() || props.disabled}
      >
        Save
      </button>
    </form>
  );
}

export function TemplateRows<T extends TemplateItem>(props: {
  templates: Templates<T>;
  detail: (template: T) => JSX.Element;
  applyTitle: string;
  overwriteTitle: string;
  /** There is nothing to overwrite a template with. */
  empty?: boolean;
  onApply: (template: T) => void;
}) {
  const m = () => props.templates;
  return (
    <>
      <Show when={m().error()}>
        {(text) => (
          <p class="md-error" role="alert">
            {text()}
          </p>
        )}
      </Show>
      <For
        each={m().items()}
        fallback={
          <p class="tp-empty">
            {m().loading() ? "Loading…" : m().error() ? "" : "No templates yet."}
          </p>
        }
      >
        {(t) => (
          <div class="tp-row">
            <Show
              when={m().renaming() === t.id}
              fallback={
                <button
                  type="button"
                  class="tp-name"
                  title={props.applyTitle}
                  disabled={m().busy()}
                  onClick={() => props.onApply(t)}
                >
                  <span>{t.name}</span>
                  {props.detail(t)}
                </button>
              }
            >
              <form
                class="fm tp-rename"
                onSubmit={(e) => {
                  e.preventDefault();
                  m().rename(t, new FormData(e.currentTarget).get("name") as string);
                }}
              >
                <input
                  ref={(el) => queueMicrotask(() => (el.focus(), el.select()))}
                  type="text"
                  name="name"
                  maxLength={100}
                  value={t.name}
                  aria-label="New name"
                  onKeyDown={(e) => {
                    if (e.key !== "Escape") return;
                    e.stopPropagation();
                    // Leaving the field keeps what is in it.
                    e.currentTarget.value = t.name;
                    m().setRenaming(undefined);
                  }}
                  onBlur={(e) => m().rename(t, e.currentTarget.value)}
                />
              </form>
            </Show>
            <button
              type="button"
              class="pd-icon"
              aria-label={`Overwrite ${t.name}`}
              title={props.overwriteTitle}
              disabled={m().busy() || props.empty}
              onClick={() => m().setAsk({ kind: "overwrite", template: t })}
            >
              <Icon name="refresh" size={16} />
            </button>
            <button
              type="button"
              class="pd-icon"
              aria-label={`Rename ${t.name}`}
              title="Rename"
              disabled={m().busy()}
              onClick={() => m().setRenaming(t.id)}
            >
              <Icon name="pencil" size={16} />
            </button>
            <button
              type="button"
              class="pd-icon"
              aria-label={`Delete ${t.name}`}
              title="Delete"
              disabled={m().busy()}
              onClick={() => m().setAsk({ kind: "delete", template: t })}
            >
              <Icon name="trash" size={16} />
            </button>
          </div>
        )}
      </For>
    </>
  );
}

/** Asks before a template is overwritten or deleted. */
export function ConfirmTemplate<T extends TemplateItem>(props: {
  templates: Templates<T>;
  mode: "dialog" | "sheet";
  /** What overwriting puts into the template, e.g. "the indicators on the chart". */
  content: string;
  /** What deleting does not touch, e.g. "Indicators on the chart stay." */
  stays: string;
  onDone?: () => void;
}) {
  return (
    <Show when={props.templates.ask()} keyed>
      {(a) => (
        <Confirm
          title={a.kind === "delete" ? "Delete template" : "Overwrite template"}
          message={
            <p>
              {a.kind === "delete"
                ? `Delete "${a.template.name}" from your account? ${props.stays}`
                : `Replace the contents of "${a.template.name}" with ${props.content}?`}
            </p>
          }
          confirm={a.kind === "delete" ? "Delete" : "Overwrite"}
          danger={a.kind === "delete"}
          mode={props.mode}
          busy={props.templates.busy()}
          onConfirm={() =>
            void props.templates.confirm().then((ok) => ok && props.onDone?.())
          }
          onClose={() => props.templates.dismiss()}
        />
      )}
    </Show>
  );
}
