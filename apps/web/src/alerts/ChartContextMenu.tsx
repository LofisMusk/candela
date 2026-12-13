// Desktop chart context menu (right click on the chart). For now it holds the
// alert entry; the price is the one under the pointer when the engine reports
// it, else the last price.
import { Show, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { formatPrice, splitSymbol } from "../market/format";
import { quotes } from "../market/quotes";
import { symbol } from "../state/workspace";
import Icon from "../ui/Icon";
import { lastPrice, openCreateAlert } from "./store";
import "./alerts.css";

export default function ChartContextMenu(props: {
  x: number;
  y: number;
  /** Price under the pointer, if known. */
  price?: number;
  onClose: () => void;
}) {
  let menu!: HTMLDivElement;
  const price = () => props.price ?? lastPrice();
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
      <div class="al-ctx" ref={menu} role="menu" aria-label="Chart">
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            openCreateAlert({ price: price() });
            props.onClose();
          }}
        >
          <Icon name="bell" />
          <span>
            Add alert on {splitSymbol(symbol()).ticker}
            <Show when={price() !== undefined}>
              {" "}
              at {formatPrice(price()!, quotes[symbol()]?.decimals)}
            </Show>
            …
          </span>
          <kbd>Alt+A</kbd>
        </button>
      </div>
    </Portal>
  );
}
