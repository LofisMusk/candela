// Indicator templates: save the chart's indicators under a name, put them back, rename,
// overwrite, delete. The list lives on the server and is read whenever this opens.
import { Show, createSignal } from "solid-js";
import type { IndicatorTemplateSummary } from "../api/types";
import { showNotice } from "../chart/notice";
import { volumePref } from "../state/workspace";
import { createTemplates } from "../templates/controller";
import { ConfirmTemplate, SaveTemplate, TemplateRows } from "../templates/TemplateList";
import Modal from "../ui/Modal";
import { newId } from "./storage";
import { applyTemplateToChart, chartIndicators, chartIndicatorsSnapshot } from "./store";
import {
  parseTemplate,
  templateDocument,
  type ApplyMode,
  type TemplateContent,
} from "./templates";
import { deleteTemplate, getTemplate, listTemplates, putTemplate } from "./templatesApi";

const count = (n: number) => `${n} indicator${n === 1 ? "" : "s"}`;

export default function TemplatesDialog(props: { sheet?: boolean; onClose: () => void }) {
  const templates = createTemplates<IndicatorTemplateSummary>({
    load: listTemplates,
    put: (id, version, name, content) =>
      putTemplate(id, version, {
        name,
        ...(content && {
          indicators: templateDocument(chartIndicatorsSnapshot(), volumePref()),
        }),
      }),
    remove: deleteTemplate,
    newId,
  });
  /** A template to put on a chart that has indicators: replace or add? */
  const [applying, setApplying] = createSignal<{
    name: string;
    content: TemplateContent;
  }>();
  const onChart = () => chartIndicators().length + (volumePref() === "removed" ? 0 : 1);
  const mode = () => (props.sheet ? "sheet" : "dialog");

  const apply = (content: TemplateContent, how: ApplyMode) => {
    applyTemplateToChart(content, how);
    if (content.skipped)
      showNotice(
        `${count(content.skipped)} of this template need a newer version of the app.`,
      );
    props.onClose();
  };

  const open = (t: IndicatorTemplateSummary) =>
    void templates.run(async () => {
      const content = parseTemplate((await getTemplate(t.id)).indicators, newId);
      // Only volume on the chart: nothing worth asking about.
      if (chartIndicators().length > 0) setApplying({ name: t.name, content });
      else apply(content, "replace");
    });

  return (
    <>
      <Modal
        title="Indicator templates"
        mode={mode()}
        width={460}
        class="tp-dialog"
        onClose={() => {
          if (applying()) setApplying(undefined);
          else if (!templates.dismiss()) props.onClose();
        }}
      >
        <SaveTemplate
          templates={templates}
          placeholder="Name for the indicators on the chart"
          disabled={!onChart()}
        />
        <p class="fm-hint tp-hint">
          {onChart()
            ? `Saves ${count(onChart())} with inputs and script sources, on your account.`
            : "Add an indicator to the chart to save a template."}
        </p>
        <TemplateRows
          templates={templates}
          detail={(t) => <small>{count(t.count)}</small>}
          applyTitle="Apply to the chart"
          overwriteTitle="Overwrite with the chart's indicators"
          empty={!onChart()}
          onApply={open}
        />
      </Modal>
      <Show when={applying()} keyed>
        {(a) => (
          <Modal
            title={`Apply "${a.name}"`}
            mode={mode()}
            width={380}
            onClose={() => setApplying(undefined)}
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
        )}
      </Show>
      <ConfirmTemplate
        templates={templates}
        mode={mode()}
        content="the indicators on the chart"
        stays="Indicators on the chart stay."
      />
    </>
  );
}
