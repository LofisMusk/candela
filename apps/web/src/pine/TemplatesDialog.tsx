// Indicator templates: save the chart's indicators under a name, put them back, rename,
// overwrite, delete. The list lives on the server and is read whenever this opens.
import { For, Show, createResource, createSignal } from "solid-js";
import { errorText, isApiError } from "../api/errors";
import type { IndicatorTemplateSummary } from "../api/types";
import { showNotice } from "../chart/notice";
import { volumePref } from "../state/workspace";
import Icon from "../ui/Icon";
import Modal, { Confirm } from "../ui/Modal";
import { newId } from "./storage";
import { applyTemplateToChart, chartIndicators, chartIndicatorsSnapshot } from "./store";
import {
  freeName,
  parseTemplate,
  templateDocument,
  type ApplyMode,
  type TemplateContent,
} from "./templates";
import { deleteTemplate, getTemplate, listTemplates, putTemplate } from "./templatesApi";
import "./templates.css";

type Ask =
  | { kind: "apply"; template: IndicatorTemplateSummary; content: TemplateContent }
  | { kind: "overwrite" | "delete"; template: IndicatorTemplateSummary };

const count = (n: number) => `${n} indicator${n === 1 ? "" : "s"}`;

export default function TemplatesDialog(props: { sheet?: boolean; onClose: () => void }) {
  const [list, { refetch }] = createResource(listTemplates);
  const templates = () => (list.error ? [] : (list() ?? []));
  const [name, setName] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [ask, setAsk] = createSignal<Ask>();
  const [renaming, setRenaming] = createSignal<string>();
  const onChart = () => chartIndicators().length + (volumePref() === "removed" ? 0 : 1);
  const mode = () => (props.sheet ? "sheet" : "dialog");

  /**
   * Runs one request, then asks the question it returns (if any). The list shows the
   * result; a conflict shows the newer state.
   */
  const change = async (run: () => Promise<Ask | null>) => {
    if (busy()) return;
    setBusy(true);
    setError(undefined);
    try {
      setAsk((await run()) ?? undefined);
      setRenaming(undefined);
    } catch (e) {
      const gone = isApiError(e) && (e.status === 412 || e.status === 404);
      setAsk(undefined);
      setError(
        gone
          ? "This template was changed on another device. The list is up to date now, try again."
          : errorText(e),
      );
    }
    await Promise.resolve(refetch()).catch(() => undefined);
    setBusy(false);
  };

  const documentNow = () => templateDocument(chartIndicatorsSnapshot(), volumePref());

  const save = () => {
    const wanted = name().trim();
    if (!wanted || !onChart()) return;
    const same = templates().find((t) => t.name.toLowerCase() === wanted.toLowerCase());
    if (same) return void setAsk({ kind: "overwrite", template: same });
    void change(async () => {
      await putTemplate(newId(), 0, { name: wanted, indicators: documentNow() });
      setName("");
      return null;
    });
  };

  const apply = (content: TemplateContent, how: ApplyMode) => {
    applyTemplateToChart(content, how);
    if (content.skipped)
      showNotice(
        `${count(content.skipped)} of this template need a newer version of the app.`,
      );
    props.onClose();
  };

  const open = (template: IndicatorTemplateSummary) =>
    void change(async () => {
      const content = parseTemplate((await getTemplate(template.id)).indicators, newId);
      // Only volume on the chart: nothing worth asking about.
      if (chartIndicators().length > 0) return { kind: "apply", template, content };
      apply(content, "replace");
      return null;
    });

  const rename = (t: IndicatorTemplateSummary, to: string) => {
    const wanted = to.trim();
    if (!wanted || wanted === t.name) return void setRenaming(undefined);
    const others = templates().filter((o) => o.id !== t.id);
    const free = freeName(
      wanted,
      others.map((o) => o.name),
    );
    void change(async () => {
      await putTemplate(t.id, t.version, { name: free });
      return null;
    });
  };

  return (
    <>
      <Modal
        title="Indicator templates"
        mode={mode()}
        width={460}
        class="tp-dialog"
        onClose={() => (ask() ? setAsk(undefined) : props.onClose())}
      >
        <form
          class="fm tp-save"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}
        >
          <input
            type="text"
            maxLength={100}
            placeholder="Name for the indicators on the chart"
            aria-label="Template name"
            value={name()}
            onInput={(e) => setName(e.currentTarget.value)}
          />
          <button
            type="submit"
            class="pd-btn primary"
            disabled={busy() || !name().trim() || !onChart()}
          >
            Save
          </button>
        </form>
        <p class="fm-hint tp-hint">
          {onChart()
            ? `Saves ${count(onChart())} with inputs and script sources, on your account.`
            : "Add an indicator to the chart to save a template."}
        </p>
        <Show when={error() ?? (list.error ? errorText(list.error) : undefined)}>
          {(text) => (
            <p class="md-error" role="alert">
              {text()}
            </p>
          )}
        </Show>
        <For
          each={templates()}
          fallback={
            <p class="tp-empty">
              {list.loading ? "Loading…" : list.error ? "" : "No templates yet."}
            </p>
          }
        >
          {(t) => (
            <div class="tp-row">
              <Show
                when={renaming() === t.id}
                fallback={
                  <button
                    type="button"
                    class="tp-name"
                    title="Apply to the chart"
                    disabled={busy()}
                    onClick={() => open(t)}
                  >
                    <span>{t.name}</span>
                    <small>{count(t.count)}</small>
                  </button>
                }
              >
                <form
                  class="fm tp-rename"
                  onSubmit={(e) => {
                    e.preventDefault();
                    rename(t, new FormData(e.currentTarget).get("name") as string);
                  }}
                >
                  <input
                    ref={(el) => queueMicrotask(() => (el.focus(), el.select()))}
                    type="text"
                    name="name"
                    maxLength={100}
                    value={t.name}
                    aria-label="New name"
                    onBlur={(e) => rename(t, e.currentTarget.value)}
                  />
                </form>
              </Show>
              <button
                type="button"
                class="pd-icon"
                aria-label={`Overwrite ${t.name}`}
                title="Overwrite with the chart's indicators"
                disabled={busy() || !onChart()}
                onClick={() => setAsk({ kind: "overwrite", template: t })}
              >
                <Icon name="refresh" size={16} />
              </button>
              <button
                type="button"
                class="pd-icon"
                aria-label={`Rename ${t.name}`}
                title="Rename"
                disabled={busy()}
                onClick={() => setRenaming(t.id)}
              >
                <Icon name="pencil" size={16} />
              </button>
              <button
                type="button"
                class="pd-icon"
                aria-label={`Delete ${t.name}`}
                title="Delete"
                disabled={busy()}
                onClick={() => setAsk({ kind: "delete", template: t })}
              >
                <Icon name="trash" size={16} />
              </button>
            </div>
          )}
        </For>
      </Modal>
      <Show when={ask()} keyed>
        {(a) =>
          a.kind === "apply" ? (
            <Modal
              title={`Apply "${a.template.name}"`}
              mode={mode()}
              width={380}
              onClose={() => setAsk(undefined)}
              footer={
                <>
                  <button
                    type="button"
                    class="pd-btn"
                    onClick={() => apply(a.content, "add")}
                  >
                    Add
                  </button>
                  <button
                    type="button"
                    class="pd-btn primary"
                    onClick={() => apply(a.content, "replace")}
                  >
                    Replace
                  </button>
                </>
              }
            >
              <div class="md-text">
                <p>
                  The chart already has indicators. Replace them with the template, or add
                  the template to them?
                </p>
              </div>
            </Modal>
          ) : (
            <Confirm
              title={a.kind === "delete" ? "Delete template" : "Overwrite template"}
              message={
                <p>
                  {a.kind === "delete"
                    ? `Delete "${a.template.name}" from your account? Indicators on the chart stay.`
                    : `Replace the contents of "${a.template.name}" with the indicators on the chart?`}
                </p>
              }
              confirm={a.kind === "delete" ? "Delete" : "Overwrite"}
              danger={a.kind === "delete"}
              mode={mode()}
              busy={busy()}
              onConfirm={() =>
                void change(async () => {
                  const { id, version, name: old } = a.template;
                  if (a.kind === "delete") await deleteTemplate(id, version);
                  else {
                    await putTemplate(id, version, {
                      name: old,
                      indicators: documentNow(),
                    });
                    setName("");
                  }
                  return null;
                })
              }
              onClose={() => setAsk(undefined)}
            />
          )
        }
      </Show>
    </>
  );
}
