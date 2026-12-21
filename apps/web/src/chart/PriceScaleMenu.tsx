// Price scale options: the right-click menu of the price axis (desktop) and the
// scale sheet on phones. Both show the chart's state from `priceScale`.
import { For, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { priceScale } from "./priceScale";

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
    checked: () => priceScale.state().autoScale,
    run: () => priceScale.toggleAuto(),
  },
  {
    label: "Logarithmic",
    keys: "Alt+L",
    checked: () => priceScale.state().mode === "log",
    run: () => priceScale.toggleMode("log"),
  },
  {
    label: "Percent",
    keys: "Alt+P",
    checked: () => priceScale.state().mode === "percent",
    run: () => priceScale.toggleMode("percent"),
  },
  {
    label: "Invert scale",
    keys: "Alt+I",
    checked: () => priceScale.state().inverted,
    run: () => priceScale.toggleInverted(),
  },
];

/** Right click on the price axis. Client coordinates. */
export default function PriceScaleMenu(props: {
  x: number;
  y: number;
  onClose: () => void;
}) {
  let menu!: HTMLDivElement;
  onMount(() => {
    const r = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(props.x, innerWidth - r.width - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(props.y, innerHeight - r.height - 4))}px`;
    (menu.querySelector("button") as HTMLButtonElement | null)?.focus();
    const onDown = (e: PointerEvent) => {
      if (!menu.contains(e.target as Node)) props.onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") props.onClose();
    };
    setTimeout(() => document.addEventListener("pointerdown", onDown), 0);
    document.addEventListener("keydown", onKey);
    addEventListener("blur", props.onClose);
    onCleanup(() => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey);
      removeEventListener("blur", props.onClose);
    });
  });
  return (
    <Portal>
      <div class="ps-menu" ref={menu} role="menu" aria-label="Price scale">
        <For each={SCALE_ITEMS}>
          {(item) => (
            <button
              type="button"
              role="menuitemcheckbox"
              aria-checked={item.checked()}
              onClick={() => {
                item.run();
                props.onClose();
              }}
            >
              <span class="ps-check" classList={{ on: item.checked() }} />
              <span>{item.label}</span>
              {item.keys && <kbd>{item.keys}</kbd>}
            </button>
          )}
        </For>
        <hr />
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            priceScale.resetView();
            props.onClose();
          }}
        >
          <span class="ps-check" />
          <span>Reset chart view</span>
          <kbd>Alt+R</kbd>
        </button>
      </div>
    </Portal>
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
            priceScale.resetView();
            props.onClose();
          }}
        >
          Reset chart view
        </button>
      </div>
    </div>
  );
}
