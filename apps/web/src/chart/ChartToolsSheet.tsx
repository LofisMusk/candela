// Phones: the chart tools that have a toolbar button on desktop (the "more" button of
// the chart screen).
import { For, type JSX } from "solid-js";
import Icon, { type IconName } from "../ui/Icon";
import {
  canCopyImage,
  canShareImage,
  copyScreenshot,
  downloadScreenshot,
  shareScreenshot,
} from "./screenshot";
import "./chart.css";

export interface ChartTool {
  label: string;
  icon: IconName;
  /** Shown on the right, e.g. how many symbols are compared. */
  note?: JSX.Element;
  run: () => void;
}

export default function ChartToolsSheet(props: {
  /** Above the list; using it leaves the sheet open. */
  head?: JSX.Element;
  tools: ChartTool[];
  onClose: () => void;
}) {
  const row = (tool: ChartTool) => (
    <button
      type="button"
      class="ps-row"
      onClick={() => {
        // First: the browser opens the share sheet only during the tap.
        tool.run();
        props.onClose();
      }}
    >
      <span>{tool.label}</span>
      <span class="ct-note">
        {tool.note}
        <Icon name={tool.icon} />
      </span>
    </button>
  );
  const image: ChartTool[] = [
    ...(canShareImage()
      ? [{ label: "Share image…", icon: "share", run: shareScreenshot } as const]
      : []),
    ...(canCopyImage()
      ? [{ label: "Copy image", icon: "copy", run: copyScreenshot } as const]
      : []),
    { label: "Save image", icon: "download", run: downloadScreenshot },
  ];
  return (
    <div class="ms-scrim" onClick={() => props.onClose()}>
      <div
        class="ms-sheet ps-sheet"
        role="dialog"
        aria-label="Chart tools"
        onClick={(e) => e.stopPropagation()}
      >
        <span class="ms-grab" />
        <h2>Chart tools</h2>
        {props.head}
        <For each={props.tools}>{row}</For>
        <h3 class="ct-head">Screenshot</h3>
        <For each={image}>{row}</For>
      </div>
    </div>
  );
}
