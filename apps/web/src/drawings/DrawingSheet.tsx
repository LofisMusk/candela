// Drawing tools on phones: a bottom sheet with every tool and the toggles.
import { For, Show, createSignal } from "solid-js";
import Icon from "../ui/Icon";
import { Confirm } from "../ui/Modal";
import Modal from "../ui/Modal";
import {
  activeTool,
  drawingCount,
  drawingPrefs,
  pickTool,
  removeAllDrawings,
  setMagnetMode,
  toggleHideAll,
  toggleLockAll,
  toggleStay,
} from "./store";
import { TOOL_GROUPS } from "./tools";
import type { MagnetMode } from "./types";
import "./drawings.css";

const MAGNETS: { mode: MagnetMode; label: string }[] = [
  { mode: "off", label: "Off" },
  { mode: "weak", label: "Weak" },
  { mode: "strong", label: "Strong" },
];

export default function DrawingSheet(props: { onClose: () => void }) {
  const [confirm, setConfirm] = createSignal(false);
  const tools = TOOL_GROUPS.flatMap((g) => g.tools);
  return (
    <>
      <Modal title="Drawing tools" mode="sheet" onClose={props.onClose}>
        <div class="dsh">
          <div class="dsh-grid" role="radiogroup" aria-label="Tool">
            <button
              type="button"
              role="radio"
              aria-checked={activeTool() === null}
              classList={{ on: activeTool() === null }}
              onClick={() => {
                pickTool(null);
                props.onClose();
              }}
            >
              <Icon name="cursor" size={22} />
              <span>Cursor</span>
            </button>
            <For each={tools}>
              {(t) => (
                <button
                  type="button"
                  role="radio"
                  aria-checked={activeTool() === t.tool}
                  classList={{ on: activeTool() === t.tool }}
                  onClick={() => {
                    pickTool(t.tool);
                    props.onClose();
                  }}
                >
                  <Icon name={t.icon} size={22} />
                  <span>{t.label}</span>
                </button>
              )}
            </For>
          </div>
          <p class="fm-hint">
            Tap twice or drag to draw. Tap a drawing to select it; drag it to move.
          </p>
          <div class="dsh-row">
            <span>Magnet</span>
            <div class="seg" role="radiogroup" aria-label="Magnet">
              <For each={MAGNETS}>
                {(m) => (
                  <button
                    type="button"
                    role="radio"
                    aria-checked={drawingPrefs().magnet === m.mode}
                    classList={{ on: drawingPrefs().magnet === m.mode }}
                    onClick={() => setMagnetMode(m.mode)}
                  >
                    {m.label}
                  </button>
                )}
              </For>
            </div>
          </div>
          <label class="dsh-row">
            <span>Stay in drawing mode</span>
            <input type="checkbox" checked={drawingPrefs().stay} onChange={toggleStay} />
          </label>
          <label class="dsh-row">
            <span>Lock all drawings</span>
            <input
              type="checkbox"
              checked={drawingPrefs().locked}
              onChange={toggleLockAll}
            />
          </label>
          <label class="dsh-row">
            <span>Hide all drawings</span>
            <input
              type="checkbox"
              checked={drawingPrefs().hidden}
              onChange={toggleHideAll}
            />
          </label>
          <button
            type="button"
            class="dsh-danger"
            disabled={drawingCount() === 0}
            onClick={() => setConfirm(true)}
          >
            <Icon name="trash" />
            Remove all drawings
          </button>
        </div>
      </Modal>
      <Show when={confirm()}>
        <Confirm
          mode="sheet"
          title="Remove drawings"
          message={<p>Remove all {drawingCount()} drawings on this symbol?</p>}
          confirm="Remove"
          danger
          onConfirm={() => {
            removeAllDrawings();
            setConfirm(false);
            props.onClose();
          }}
          onClose={() => setConfirm(false)}
        />
      </Show>
    </>
  );
}
