// Undo and redo side by side, for the sheets on phones. The sheet stays open, so
// several steps can be taken back in a row.
import Icon from "../ui/Icon";
import { redo, redoLabel, undo, undoLabel } from "./store";
import "./history.css";

export default function HistoryButtons() {
  return (
    <div class="hs-pair" role="group" aria-label="Undo and redo">
      <button type="button" disabled={!undoLabel()} onClick={undo}>
        <Icon name="undo" />
        <span>Undo</span>
        <small>{undoLabel()}</small>
      </button>
      <button type="button" disabled={!redoLabel()} onClick={redo}>
        <Icon name="redo" />
        <span>Redo</span>
        <small>{redoLabel()}</small>
      </button>
    </div>
  );
}
