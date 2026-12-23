// Edits the text of a drawing (opens when a text, callout or note is created, or
// from the style bar).
import { createSignal } from "solid-js";
import Modal from "../ui/Modal";
import { closeTextEdit, drawingById, patchDrawing } from "./store";
import { WRITES_TEXT } from "./tools";

export default function TextEditor(props: { id: string; sheet?: boolean }) {
  const drawing = drawingById(props.id);
  const initial = drawing?.style.text ?? "";
  // Arrows and price labels are complete without text; the others are not.
  const empty = drawing && !WRITES_TEXT.has(drawing.kind) ? "" : "Text";
  const [text, setText] = createSignal(initial === "Text" ? "" : initial);
  const save = () => {
    const t = text().trim() ? text() : empty;
    patchDrawing(props.id, { style: { text: t } });
    closeTextEdit();
  };
  return (
    <Modal
      title="Text"
      mode={props.sheet ? "sheet" : "dialog"}
      width={360}
      onClose={closeTextEdit}
      footer={
        <>
          <button type="button" class="pd-btn" onClick={closeTextEdit}>
            Cancel
          </button>
          <button type="button" class="pd-btn primary" onClick={save}>
            OK
          </button>
        </>
      }
    >
      <div class="fm">
        <textarea
          aria-label="Text"
          value={text()}
          rows={4}
          placeholder="Text"
          onInput={(e) => setText(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
              e.preventDefault();
              save();
            }
          }}
        />
        <span class="fm-hint">
          Shift+Enter or Enter for a new line; Ctrl/⌘+Enter saves.
        </span>
      </div>
    </Modal>
  );
}
