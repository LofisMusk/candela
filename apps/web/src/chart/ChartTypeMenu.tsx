// The list of chart types: a menu under the toolbar button on desktop, a sheet on phones.
import { For } from "solid-js";
import { chartLook, setChartType } from "../state/workspace";
import ContextMenu from "../ui/ContextMenu";
import Icon from "../ui/Icon";
import type { MenuEntry } from "../ui/menu";
import { CHART_TYPE_GROUPS } from "./look";
import "./chart.css";

interface Props {
  onClose: () => void;
  onSettings: () => void;
}

export default function ChartTypeMenu(props: Props & { anchor: HTMLElement }) {
  const at = props.anchor.getBoundingClientRect();
  const entries: MenuEntry[] = [
    ...CHART_TYPE_GROUPS.flatMap((group): MenuEntry[] => [
      ...group.map((t) => ({
        label: t.label,
        icon: t.icon,
        checked: chartLook().type === t.id,
        run: () => setChartType(t.id),
      })),
      "separator",
    ]),
    { label: "Chart settings…", icon: "gear", run: () => props.onSettings() },
  ];
  return (
    <ContextMenu
      x={at.left}
      y={at.bottom + 4}
      anchor={props.anchor}
      label="Chart type"
      entries={entries}
      onClose={() => props.onClose()}
    />
  );
}

/** The same list as a bottom sheet (phones). */
export function ChartTypeSheet(props: Props) {
  return (
    <div class="ms-scrim" onClick={() => props.onClose()}>
      <div
        class="ms-sheet ct-sheet"
        role="dialog"
        aria-label="Chart type"
        onClick={(e) => e.stopPropagation()}
      >
        <span class="ms-grab" />
        <h2>Chart type</h2>
        <For each={CHART_TYPE_GROUPS}>
          {(group) => (
            <div class="ct-grid">
              <For each={group}>
                {(t) => (
                  <button
                    type="button"
                    classList={{ active: chartLook().type === t.id }}
                    aria-pressed={chartLook().type === t.id}
                    onClick={() => {
                      setChartType(t.id);
                      props.onClose();
                    }}
                  >
                    <Icon name={t.icon} size={20} />
                    <span>{t.label}</span>
                  </button>
                )}
              </For>
            </div>
          )}
        </For>
        <button
          type="button"
          class="ps-row"
          onClick={() => {
            props.onClose();
            props.onSettings();
          }}
        >
          Chart settings…
          <Icon name="gear" />
        </button>
      </div>
    </div>
  );
}
