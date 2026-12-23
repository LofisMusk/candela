// Undo and redo side by side, for the sheets on phones. The sheet stays open, so
// several steps can be taken back in a row.
import { Show } from "solid-js";
import Icon from "../ui/Icon";
import { redo, redoLabel, undo, undoLabel } from "./store";
import "./history.css";

export default function HistoryButtons() {
  return (
    <div class="hs-pair" role="group" aria-label="Undo and redo">
      <button type="button" disabled={!undoLabel()} onClick={undo}>
        <Icon name="undo" />
        <span>
          Undo
          <Show when={undoLabel()}>{(step) => <small>{step()}</small>}</Show>
        </span>
      </button>
      <button type="button" disabled={!redoLabel()} onClick={redo}>
        <Icon name="redo" />
        <span>
          Redo
          <Show when={redoLabel()}>{(step) => <small>{step()}</small>}</Show>
        </span>
      </button>
    </div>
  );
}
