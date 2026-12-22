// The right-click menu used everywhere on desktop: chart, drawings, watchlist, price
// axis. Closes on a choice, Escape, Tab, a press outside, window blur and resize. While
// it is open it owns the keyboard: arrows move, and the shortcuts it lists run its items.
import { For, Show, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { shortcutLabel } from "../drawings/tools";
import Icon from "./Icon";
import {
  clampToViewport,
  matchesKeys,
  nextIndex,
  type MenuEntry,
  type MenuItem,
} from "./menu";
import "./context-menu.css";

const isApple =
  /Mac|iPhone|iPad/.test(navigator.platform) || /Mac OS X/.test(navigator.userAgent);

export interface MenuPosition {
  /** Client coordinates of the pointer. */
  x: number;
  y: number;
}

export default function ContextMenu(
  props: MenuPosition & {
    /** Accessible name. */
    label: string;
    /** What the menu is about, shown on top (e.g. a drawing's name). */
    title?: string;
    entries: MenuEntry[];
    /** The button that toggles the menu: a press on it is left to its own click. */
    anchor?: Element;
    onClose: () => void;
  },
) {
  let menu!: HTMLDivElement;
  const items = () => props.entries.filter((e): e is MenuItem => e !== "separator");
  const buttons = () => [
    ...menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"),
  ];
  const choose = (item: MenuItem) => {
    if (item.disabled) return;
    item.run();
    props.onClose();
  };

  onMount(() => {
    const before = document.activeElement;
    const r = menu.getBoundingClientRect();
    menu.style.left = `${clampToViewport(props.x, r.width, innerWidth)}px`;
    menu.style.top = `${clampToViewport(props.y, r.height, innerHeight)}px`;
    menu.focus({ preventScroll: true });

    const onDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (!menu.contains(target) && !props.anchor?.contains(target)) props.onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      const { key } = e;
      // Nothing behind the menu may react (typing opens the symbol search, ...).
      e.stopPropagation();
      if (key === "Escape" || key === "Tab") {
        e.preventDefault();
        props.onClose();
      } else if (
        key === "ArrowDown" ||
        key === "ArrowUp" ||
        key === "Home" ||
        key === "End"
      ) {
        e.preventDefault();
        const list = buttons();
        const at = list.indexOf(document.activeElement as HTMLButtonElement);
        list[nextIndex(key, at, list.length)]?.focus();
      } else {
        const item = items().find((i) => i.keys && matchesKeys(i.keys, e, isApple));
        if (item) {
          e.preventDefault();
          choose(item);
        }
      }
    };
    const close = () => props.onClose();
    document.addEventListener("pointerdown", onDown, true);
    addEventListener("keydown", onKey, true);
    addEventListener("blur", close);
    addEventListener("resize", close);
    onCleanup(() => {
      document.removeEventListener("pointerdown", onDown, true);
      removeEventListener("keydown", onKey, true);
      removeEventListener("blur", close);
      removeEventListener("resize", close);
      // Give the focus back, unless the chosen action moved it (a dialog's field).
      const now = document.activeElement;
      if ((!now || now === document.body || menu.contains(now)) && before?.isConnected)
        (before as HTMLElement).focus?.({ preventScroll: true });
    });
  });

  return (
    <Portal>
      <div
        class="cm"
        ref={menu}
        role="menu"
        aria-label={props.label}
        tabIndex={-1}
        onContextMenu={(e) => e.preventDefault()}
        onPointerLeave={() => menu.focus({ preventScroll: true })}
      >
        <Show when={props.title}>
          <div class="cm-title">{props.title}</div>
        </Show>
        <For each={props.entries}>
          {(entry) =>
            entry === "separator" ? (
              <hr />
            ) : (
              <button
                type="button"
                role={entry.checked === undefined ? "menuitem" : "menuitemcheckbox"}
                aria-checked={entry.checked}
                class="cm-item"
                classList={{ danger: entry.danger }}
                disabled={entry.disabled}
                tabIndex={-1}
                onPointerMove={(e) => {
                  if (document.activeElement !== e.currentTarget)
                    e.currentTarget.focus({ preventScroll: true });
                }}
                onClick={() => choose(entry)}
              >
                <span class="cm-icon">
                  <Show when={entry.checked ? "check" : entry.icon} keyed>
                    {(name) => <Icon name={name} />}
                  </Show>
                </span>
                <span class="cm-label">{entry.label}</span>
                <Show when={entry.keys} keyed>
                  {(keys) => <kbd>{shortcutLabel(keys, isApple)}</kbd>}
                </Show>
              </button>
            )
          }
        </For>
      </div>
    </Portal>
  );
}
