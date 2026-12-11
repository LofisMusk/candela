// Edits the text of a text drawing (opens when one is created, or from the
// style bar). An empty text removes a drawing that was just created.
import { createSignal } from "solid-js";
import Modal from "../ui/Modal";
import { closeTextEdit, drawingById, patchDrawing } from "./store";

export default function TextEditor(props: { id: string; sheet?: boolean }) {
  const initial = drawingById(props.id)?.style.text ?? "";
  const [text, setText] = createSignal(initial === "Text" ? "" : initial);
  const save = () => {
    const t = text().trim() ? text() : "Text";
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
