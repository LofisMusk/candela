// Buttons next to a status line on the chart while the mouse is over it: hide or show,
// settings, remove. Phones use the indicator sheet instead (tap on the line).
import { Show } from "solid-js";
import {
  VOLUME_UID,
  chartIndicators,
  removeChartIndicator,
  setChartIndicatorVisible,
} from "../pine/store";
import Icon from "../ui/Icon";
import type { StatusRow } from "./engine";

export default function LegendButtons(props: {
  row: StatusRow;
  uid: string;
  onSettings?: (uid: string) => void;
  onClose: () => void;
}) {
  const visible = () =>
    props.uid === VOLUME_UID
      ? props.row.visible
      : (chartIndicators().find((i) => i.uid === props.uid)?.visible ?? true);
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
        aria-label={visible() ? "Hide" : "Show"}
        title={visible() ? "Hide" : "Show"}
        onClick={() => {
          setChartIndicatorVisible(props.uid, !visible());
          props.onClose();
        }}
      >
        <Icon name={visible() ? "eye" : "eye-off"} size={14} />
      </button>
      <Show when={props.uid !== VOLUME_UID && props.onSettings}>
        <button
          type="button"
          aria-label="Settings"
          title="Settings"
          onClick={() => {
            props.onSettings?.(props.uid);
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
          removeChartIndicator(props.uid);
          props.onClose();
        }}
      >
        <Icon name="close" size={14} />
      </button>
    </div>
  );
}
