// How many charts are on screen and what they share: the menu under the toolbar's layout
// button (desktop; phones show the active chart only).
import { copyChartIndicators } from "../pine/store";
import { LAYOUT_KINDS, type LayoutKind, type LayoutSync } from "../state/layout";
import { chartList } from "../state/workspace";
import ContextMenu from "../ui/ContextMenu";
import type { MenuEntry } from "../ui/menu";
import { replay, replayChart } from "./replay";

const SYNC: { id: keyof LayoutSync; label: string }[] = [
  { id: "symbol", label: "Symbol" },
  { id: "interval", label: "Interval" },
  { id: "crosshair", label: "Crosshair" },
  { id: "time", label: "Time" },
];

/** Another split. The chart that leads a replay stays: the practice account needs it. */
export const setLayout = (kind: LayoutKind): void =>
  chartList.setKind(kind, {
    keep: replay.time() === undefined ? [] : [replayChart()],
    copy: copyChartIndicators,
  });

export default function LayoutMenu(props: { anchor: HTMLElement; onClose: () => void }) {
  const at = props.anchor.getBoundingClientRect();
  const entries: MenuEntry[] = [
    ...LAYOUT_KINDS.map((k) => ({
      label: k.label,
      icon: k.icon,
      checked: chartList.kind() === k.id,
      run: () => setLayout(k.id),
    })),
    "separator",
    {
      heading: "Sync",
      checks: SYNC.map(({ id, label }) => ({
        label,
        get checked() {
          return chartList.sync()[id];
        },
        disabled: chartList.shown().length < 2,
        toggle: (on: boolean) => chartList.setSync(id, on),
      })),
    },
  ];
  return (
    <ContextMenu
      x={at.left}
      y={at.bottom + 4}
      anchor={props.anchor}
      label="Layout"
      entries={entries}
      onClose={() => props.onClose()}
    />
  );
}
