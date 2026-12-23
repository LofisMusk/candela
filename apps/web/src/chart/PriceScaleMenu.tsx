// Price scale options: the right-click menu of the price axis (desktop) and the
// scale sheet on phones. Both show the chart's state from `priceScale`.
import { For } from "solid-js";
import ContextMenu, { type MenuPosition } from "../ui/ContextMenu";
import type { MenuEntry } from "../ui/menu";
import { priceScale } from "../state/workspace";

interface Item {
  label: string;
  /** Shortcut shown on desktop (docs/keybindings.md). */
  keys?: string;
  checked: () => boolean;
  run: () => void;
}

export const SCALE_ITEMS: Item[] = [
  {
    label: "Auto (fit data to screen)",
    checked: () => priceScale().state().autoScale,
    run: () => priceScale().toggleAuto(),
  },
  {
    label: "Logarithmic",
    keys: "Alt+L",
    checked: () => priceScale().state().mode === "log",
    run: () => priceScale().toggleMode("log"),
  },
  {
    label: "Percent",
    keys: "Alt+P",
    checked: () => priceScale().state().mode === "percent",
    run: () => priceScale().toggleMode("percent"),
  },
  {
    label: "Invert scale",
    keys: "Alt+I",
    checked: () => priceScale().state().inverted,
    run: () => priceScale().toggleInverted(),
  },
];

/** Right click on the price axis. */
export default function PriceScaleMenu(props: MenuPosition & { onClose: () => void }) {
  const entries: MenuEntry[] = [
    ...SCALE_ITEMS.map(({ label, keys, checked, run }) => ({
      label,
      keys,
      checked: checked(),
      run,
    })),
    "separator",
    { label: "Reset chart view", keys: "Alt+R", run: () => priceScale().resetView() },
  ];
  return (
    <ContextMenu
      x={props.x}
      y={props.y}
      label="Price scale"
      entries={entries}
      onClose={() => props.onClose()}
    />
  );
}

/** The same options as a bottom sheet (phones). */
export function PriceScaleSheet(props: { onClose: () => void }) {
  return (
    <div class="ms-scrim" onClick={() => props.onClose()}>
      <div
        class="ms-sheet ps-sheet"
        role="dialog"
        aria-label="Price scale"
        onClick={(e) => e.stopPropagation()}
      >
        <span class="ms-grab" />
        <h2>Price scale</h2>
        <For each={SCALE_ITEMS}>
          {(item) => (
            <button
              type="button"
              role="switch"
              aria-checked={item.checked()}
              class="ps-row"
              onClick={() => item.run()}
            >
              <span>{item.label}</span>
              <span class="ps-switch" classList={{ on: item.checked() }} />
            </button>
          )}
        </For>
        <p class="ps-hint">
          Drag the chart up or down to move prices; double-tap the price scale to fit the
          data again.
        </p>
        <button
          type="button"
          class="ps-row ps-reset"
          onClick={() => {
            priceScale().resetView();
            props.onClose();
          }}
        >
          Reset chart view
        </button>
      </div>
    </div>
  );
}
