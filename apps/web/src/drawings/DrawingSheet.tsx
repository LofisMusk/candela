// Drawing tools on phones: a bottom sheet with one group of tools at a time and
// the toggles.
import { For, Show, createSignal } from "solid-js";
import HistoryButtons from "../history/HistoryButtons";
import Icon from "../ui/Icon";
import { Confirm } from "../ui/Modal";
import Modal from "../ui/Modal";
import {
  activeTool,
  canZoomBack,
  drawingCount,
  drawingPrefs,
  pickTool,
  removeAllDrawings,
  setMagnetMode,
  toggleHideAll,
  toggleLockAll,
  toggleStay,
  zoomBack,
} from "./store";
import { TOOL_GROUPS, groupOf } from "./tools";
import type { MagnetMode } from "./types";
import "./drawings.css";

const MAGNETS: { mode: MagnetMode; label: string }[] = [
  { mode: "off", label: "Off" },
  { mode: "weak", label: "Weak" },
  { mode: "strong", label: "Strong" },
];

/** The group shown last; the sheet opens on it again. */
const [group, setGroup] = createSignal(TOOL_GROUPS[0]!.id);

export default function DrawingSheet(props: { onClose: () => void }) {
  const [confirm, setConfirm] = createSignal(false);
  const active = activeTool();
  if (active) setGroup(groupOf(active)?.id ?? group());
  const sections = () => TOOL_GROUPS.find((g) => g.id === group())?.sections ?? [];
  return (
    <>
      <Modal title="Drawing tools" mode="sheet" onClose={props.onClose}>
        <div class="dsh">
          <HistoryButtons />
          <div class="dsh-tabs" role="tablist" aria-label="Tool groups">
            <For each={TOOL_GROUPS}>
              {(g) => (
                <button
                  type="button"
                  role="tab"
                  aria-selected={group() === g.id}
                  classList={{ on: group() === g.id }}
                  onClick={(e) => {
                    setGroup(g.id);
                    e.currentTarget.scrollIntoView({
                      inline: "center",
                      block: "nearest",
                    });
                  }}
                >
                  {g.label}
                </button>
              )}
            </For>
          </div>
          <For each={sections()}>
            {(sec) => (
              <section aria-label={sec.label}>
                <h3 class="dsh-head">{sec.label}</h3>
                <div class="dsh-grid" role="radiogroup" aria-label={sec.label}>
                  <For each={sec.tools}>
                    {(t) => (
                      <button
                        type="button"
                        role="radio"
                        aria-checked={activeTool() === t.tool}
                        classList={{ on: activeTool() === t.tool }}
                        onClick={() => {
                          pickTool(activeTool() === t.tool ? null : t.tool);
                          props.onClose();
                        }}
                      >
                        <Icon name={t.icon} size={22} />
                        <span>{t.label}</span>
                      </button>
                    )}
                  </For>
                </div>
              </section>
            )}
          </For>
          <p class="fm-hint">
            Tap each point, or drag from the first to the second. Tap a drawing to select
            it; drag it to move.
          </p>
          <Show when={canZoomBack()}>
            <button
              type="button"
              class="dsh-action"
              onClick={() => {
                zoomBack();
                props.onClose();
              }}
            >
              <Icon name="d-zoomout" />
              Zoom out
            </button>
          </Show>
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
            class="dsh-action danger"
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
