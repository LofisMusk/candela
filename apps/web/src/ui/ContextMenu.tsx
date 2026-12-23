// The right-click menu used everywhere on desktop: chart, drawings, watchlist, price
// axis. Closes on a choice (not on a checkbox), Escape, Tab, a press outside, window blur and resize. While
// it is open it owns the keyboard: arrows move, and the shortcuts it lists run its items.
import { For, Show, createUniqueId, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import { shortcutLabel } from "../drawings/tools";
import { isApple } from "../shortcuts/keymap";
import Icon from "./Icon";
import {
  clampToViewport,
  isMenuItem,
  matchesKeys,
  nextIndex,
  type MenuChecks,
  type MenuEntry,
  type MenuItem,
} from "./menu";
import "./context-menu.css";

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
  const items = () => props.entries.filter(isMenuItem);
  const stops = () => [
    ...menu.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled)"),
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
        const list = stops();
        const at = list.indexOf(document.activeElement as HTMLElement);
        list[nextIndex(key, at, list.length)]?.focus();
      } else if (key === "Enter" && document.activeElement instanceof HTMLInputElement) {
        // Like on the other items; Space is the browser's own.
        e.preventDefault();
        document.activeElement.click();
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
            ) : !isMenuItem(entry) ? (
              <Checks {...entry} />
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

function Checks(props: MenuChecks) {
  const id = createUniqueId();
  return (
    <div role="group" aria-labelledby={id}>
      <div class="cm-heading" id={id}>
        {props.heading}
      </div>
      <For each={props.checks}>
        {(c) => (
          <label
            class="cm-item cm-check"
            onPointerMove={(e) => {
              const input = e.currentTarget.control;
              if (input && document.activeElement !== input)
                input.focus({ preventScroll: true });
            }}
          >
            <input
              type="checkbox"
              role="menuitemcheckbox"
              tabIndex={-1}
              checked={c.checked}
              disabled={c.disabled}
              onChange={(e) => c.toggle(e.currentTarget.checked)}
            />
            <span class="cm-label">{c.label}</span>
          </label>
        )}
      </For>
    </div>
  );
}
