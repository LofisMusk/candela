// Desktop left toolbar: cursor, tool groups with flyouts (last-used tool
// remembered), magnet, stay in drawing mode, lock all, hide all, remove all.
import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import { isApple } from "../shortcuts/keymap";
import Icon, { type IconName } from "../ui/Icon";
import { Confirm } from "../ui/Modal";
import { favoritesFixed, isFavorite, toggleFavorite } from "./favoritesStore";
import {
  activeTool,
  askRemoveAll,
  canZoomBack,
  confirmingRemoveAll,
  drawingCount,
  drawingPrefs,
  pickTool,
  removeAllDrawings,
  setMagnetMode,
  toggleHideAll,
  toggleLockAll,
  toggleMagnet,
  toggleStay,
  zoomBack,
} from "./store";
import {
  TOOL_GROUPS,
  shortcutLabel,
  toolsOf,
  withShortcut,
  type ToolGroup,
  type ToolInfo,
} from "./tools";
import type { MagnetMode } from "./types";
import "../ui/tooltip.css";
import "./drawings.css";

function Btn(props: {
  icon: IconName;
  label: string;
  active?: boolean;
  disabled?: boolean;
  pressed?: boolean;
  onClick?: () => void;
}) {
  return (
    <button
      type="button"
      class="ds-btn tip"
      classList={{ active: props.active }}
      aria-label={props.label}
      aria-pressed={props.pressed}
      data-tip={props.label}
      disabled={props.disabled}
      onClick={() => props.onClick?.()}
    >
      <Icon name={props.icon} size={24} />
    </button>
  );
}

/** Adds a tool of a flyout to the favorites bar or takes it off; the flyout stays open. */
function Star(props: { tool: ToolInfo }) {
  const on = () => isFavorite(props.tool.tool);
  return (
    <button
      type="button"
      class="dt-star"
      classList={{ on: on() }}
      role="menuitemcheckbox"
      aria-checked={on()}
      aria-label={`${props.tool.label}: favorite`}
      title={
        favoritesFixed()
          ? "Saved by a newer version of Candela"
          : on()
            ? "Remove from favorites"
            : "Add to favorites"
      }
      disabled={favoritesFixed()}
      onClick={() => toggleFavorite(props.tool.tool)}
    >
      <Icon name="star" size={16} />
    </button>
  );
}

const MAGNETS: { mode: MagnetMode; label: string }[] = [
  { mode: "weak", label: "Weak magnet" },
  { mode: "strong", label: "Strong magnet" },
];

/** Keeps a flyout inside the window: moves it up when it would leave at the bottom. */
const fitFlyout = (el: HTMLElement) =>
  queueMicrotask(() => {
    const over = el.getBoundingClientRect().bottom - (innerHeight - 8);
    if (over > 0) el.style.top = `${-over}px`;
  });

export default function DrawingToolbar() {
  const [flyout, setFlyout] = createSignal<string>();
  let nav!: HTMLElement;

  onMount(() => {
    const down = (e: PointerEvent) => {
      if (flyout() && !nav.contains(e.target as Node)) setFlyout(undefined);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape" && flyout()) setFlyout(undefined);
    };
    document.addEventListener("pointerdown", down);
    document.addEventListener("keydown", key);
    onCleanup(() => {
      document.removeEventListener("pointerdown", down);
      document.removeEventListener("keydown", key);
    });
  });

  const current = (g: ToolGroup) => {
    const t = activeTool();
    const tools = toolsOf(g);
    const inGroup = tools.find((x) => x.tool === t);
    if (inGroup) return inGroup;
    const last = drawingPrefs().last[g.id];
    return tools.find((x) => x.tool === last) ?? tools[0]!;
  };

  return (
    <nav class="ds-left" aria-label="Drawing tools" ref={nav}>
      <Btn
        icon="cursor"
        label="Cursor"
        active={activeTool() === null}
        pressed={activeTool() === null}
        onClick={() => pickTool(null)}
      />
      <For each={TOOL_GROUPS}>
        {(g) => {
          const info = () => current(g);
          const several = toolsOf(g).length > 1;
          const on = () => toolsOf(g).some((t) => t.tool === activeTool());
          return (
            <div class="dt-group">
              <button
                type="button"
                class="ds-btn tip"
                classList={{ active: on() }}
                aria-pressed={on()}
                aria-label={info().label}
                data-tip={withShortcut(info().label, info().shortcut, isApple)}
                onClick={() => {
                  setFlyout(undefined);
                  pickTool(on() ? null : info().tool);
                }}
                onContextMenu={(e) => {
                  if (!several) return;
                  e.preventDefault();
                  setFlyout(flyout() === g.id ? undefined : g.id);
                }}
              >
                <Icon name={info().icon} size={24} />
              </button>
              <Show when={several}>
                <button
                  type="button"
                  class="dt-more"
                  aria-label={`More ${g.label.toLowerCase()}`}
                  aria-expanded={flyout() === g.id}
                  onClick={() => setFlyout(flyout() === g.id ? undefined : g.id)}
                >
                  <Icon name="corner" size={10} />
                </button>
              </Show>
              <Show when={flyout() === g.id}>
                <div class="dt-flyout" role="menu" aria-label={g.label} ref={fitFlyout}>
                  <For each={g.sections}>
                    {(sec) => (
                      <div role="group" aria-label={sec.label}>
                        <div class="dt-head" aria-hidden="true">
                          {sec.label}
                        </div>
                        <For each={sec.tools}>
                          {(t) => (
                            <div class="dt-row" role="none">
                              <button
                                type="button"
                                role="menuitemradio"
                                aria-checked={activeTool() === t.tool}
                                classList={{ active: activeTool() === t.tool }}
                                onClick={() => {
                                  setFlyout(undefined);
                                  pickTool(t.tool);
                                }}
                              >
                                <Icon name={t.icon} />
                                <span>{t.label}</span>
                                <span class="dt-key">
                                  {t.shortcut ? shortcutLabel(t.shortcut, isApple) : ""}
                                </span>
                              </button>
                              <Star tool={t} />
                            </div>
                          )}
                        </For>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </div>
          );
        }}
      </For>
      <Show when={canZoomBack()}>
        <Btn icon="d-zoomout" label="Zoom out" onClick={zoomBack} />
      </Show>
      <span class="ds-hsep" />
      <div class="dt-group">
        <Btn
          icon="magnet"
          label={
            drawingPrefs().magnet === "off"
              ? `Magnet (hold ${isApple ? "⌘" : "Ctrl"} to toggle while drawing)`
              : `${drawingPrefs().magnet === "strong" ? "Strong" : "Weak"} magnet on`
          }
          active={drawingPrefs().magnet !== "off"}
          pressed={drawingPrefs().magnet !== "off"}
          onClick={toggleMagnet}
        />
        <button
          type="button"
          class="dt-more"
          aria-label="Magnet mode"
          aria-expanded={flyout() === "magnet"}
          onClick={() => setFlyout(flyout() === "magnet" ? undefined : "magnet")}
        >
          <Icon name="corner" size={10} />
        </button>
        <Show when={flyout() === "magnet"}>
          <div class="dt-flyout" role="menu" aria-label="Magnet">
            <For each={MAGNETS}>
              {(m) => (
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={drawingPrefs().magnet === m.mode}
                  classList={{ active: drawingPrefs().magnet === m.mode }}
                  onClick={() => {
                    setFlyout(undefined);
                    setMagnetMode(m.mode);
                  }}
                >
                  <Icon name="magnet" />
                  <span>{m.label}</span>
                  <span class="dt-key" />
                </button>
              )}
            </For>
          </div>
        </Show>
      </div>
      <Btn
        icon="stay"
        label="Stay in drawing mode"
        active={drawingPrefs().stay}
        pressed={drawingPrefs().stay}
        onClick={toggleStay}
      />
      <Btn
        icon={drawingPrefs().locked ? "lock" : "unlock"}
        label={drawingPrefs().locked ? "Unlock all drawings" : "Lock all drawings"}
        active={drawingPrefs().locked}
        pressed={drawingPrefs().locked}
        onClick={toggleLockAll}
      />
      <Btn
        icon={drawingPrefs().hidden ? "eye-off" : "eye"}
        label={`${drawingPrefs().hidden ? "Show" : "Hide"} all drawings (${shortcutLabel("Mod+Alt+H", isApple)})`}
        active={drawingPrefs().hidden}
        pressed={drawingPrefs().hidden}
        onClick={toggleHideAll}
      />
      <span class="ds-hsep" />
      <Btn
        icon="trash"
        label="Remove all drawings"
        disabled={drawingCount() === 0}
        onClick={() => askRemoveAll(true)}
      />
      <Show when={confirmingRemoveAll()}>
        <Confirm
          title="Remove drawings"
          message={
            <p>
              {drawingCount() === 1
                ? "Remove the one drawing on this symbol?"
                : `Remove all ${drawingCount()} drawings on this symbol?`}
            </p>
          }
          confirm="Remove"
          danger
          onConfirm={() => {
            removeAllDrawings();
            askRemoveAll(false);
          }}
          onClose={() => askRemoveAll(false)}
        />
      </Show>
    </nav>
  );
}
