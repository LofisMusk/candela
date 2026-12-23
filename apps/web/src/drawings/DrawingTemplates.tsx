// Templates of the selected drawing's kind: save its style under a name, give it a saved
// one, or go back to the default. A popover of the style bar, a sheet on phones.
import { Show, createSignal, type JSX } from "solid-js";
import { apiBase } from "../api/server";
import type { DrawingTemplate } from "../api/types";
import { currentUser } from "../auth/session";
import { createTemplates } from "../templates/controller";
import { ConfirmTemplate, SaveTemplate, TemplateRows } from "../templates/TemplateList";
import Icon from "../ui/Icon";
import Modal from "../ui/Modal";
import { applyDrawingSettings, kindInfo, selectedSettings } from "./store";
import { readSettings } from "./style";
import { swatchStyle } from "./StylePopovers";
import { deleteTemplate, listTemplates, putTemplate } from "./templatesApi";
import { toolInfo } from "./tools";
import type { DrawingKind } from "./types";

/** The lists seen last, shown while they are read again. */
const seen = new Map<string, DrawingTemplate[]>();

const newId = () =>
  globalThis.crypto?.randomUUID?.() ??
  Array.from({ length: 4 }, () => Math.random().toString(36).slice(2, 10)).join("");

export default function DrawingTemplates(props: {
  kind: DrawingKind;
  sheet?: boolean;
  onClose: () => void;
}) {
  // Another drawing closes this, so the kind stays.
  const { kind } = props;
  const listKey = [apiBase(), currentUser()?.id, kind].join("|");
  const templates = createTemplates<DrawingTemplate>({
    cached: seen.get(listKey),
    async load() {
      const list = await listTemplates(kind);
      seen.set(listKey, list);
      return list;
    },
    put: (id, version, name, content) =>
      putTemplate(id, version, {
        kind,
        name,
        ...(content && { settings: selectedSettings() }),
      }),
    remove: deleteTemplate,
    newId,
  });
  const [saving, setSaving] = createSignal(false);
  const apply = (settings: unknown) => {
    applyDrawingSettings(kind, settings);
    props.onClose();
  };
  const swatch = (t: DrawingTemplate) => {
    const info = kindInfo(kind);
    const { style } = info ? readSettings(info, t.settings) : { style: {} };
    return (
      <span
        class="dsb-swatch"
        classList={{ auto: !style.color }}
        style={swatchStyle(style.color, info)}
      />
    );
  };
  const body = (): JSX.Element => (
    <div
      class="dtp"
      onKeyDown={(e) => {
        if (e.key !== "Escape" || !saving()) return;
        e.stopPropagation();
        setSaving(false);
      }}
    >
      <Show
        when={saving()}
        fallback={
          <button type="button" class="dtp-action" onClick={() => setSaving(true)}>
            <Icon name="plus" size={16} />
            Save as…
          </button>
        }
      >
        <SaveTemplate
          templates={templates}
          placeholder="Template name"
          focus
          onSaved={() => setSaving(false)}
        />
      </Show>
      <button type="button" class="dtp-action" onClick={() => apply(undefined)}>
        <Icon name="reset" size={16} />
        Reset to default
      </button>
      <div class="dtp-list">
        <TemplateRows
          templates={templates}
          detail={swatch}
          applyTitle="Apply to the drawing"
          overwriteTitle="Overwrite with the drawing's style"
          onApply={(t) => apply(t.settings)}
        />
      </div>
    </div>
  );
  return (
    <>
      <Show when={props.sheet} fallback={body()}>
        <Modal
          title={`${toolInfo(kind)?.label ?? "Drawing"} templates`}
          mode="sheet"
          onClose={() => templates.dismiss() || props.onClose()}
        >
          {body()}
        </Modal>
      </Show>
      <ConfirmTemplate
        templates={templates}
        mode={props.sheet ? "sheet" : "dialog"}
        content="the style of the selected drawing"
        stays="Drawings that use its style stay as they are."
        onDone={() => setSaving(false)}
      />
    </>
  );
}
