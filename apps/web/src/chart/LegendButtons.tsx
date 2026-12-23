// Buttons next to a status line on the chart while the mouse is over it: hide or show,
// settings, remove. Phones use the indicator sheet instead (tap on the line).
import { Show } from "solid-js";
import Icon from "../ui/Icon";
import type { StatusRow } from "./engine";

export default function LegendButtons(props: {
  row: StatusRow;
  visible: boolean;
  onVisible: (visible: boolean) => void;
  onSettings?: () => void;
  onRemove: () => void;
  onClose: () => void;
}) {
  return (
    <div
      class="lg-buttons"
      style={{
        left: `${props.row.rect.x + props.row.rect.w + 4}px`,
        top: `${props.row.rect.y}px`,
        height: `${props.row.rect.h}px`,
      }}
      onPointerLeave={() => props.onClose()}
    >
      <button
        type="button"
        aria-label={props.visible ? "Hide" : "Show"}
        title={props.visible ? "Hide" : "Show"}
        onClick={() => {
          props.onVisible(!props.visible);
          props.onClose();
        }}
      >
        <Icon name={props.visible ? "eye" : "eye-off"} size={14} />
      </button>
      <Show when={props.onSettings}>
        <button
          type="button"
          aria-label="Settings"
          title="Settings"
          onClick={() => {
            props.onSettings?.();
            props.onClose();
          }}
        >
          <Icon name="gear" size={14} />
        </button>
      </Show>
      <button
        type="button"
        aria-label="Remove"
        title="Remove"
        onClick={() => {
          props.onRemove();
          props.onClose();
        }}
      >
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
