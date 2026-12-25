// The tabs of the desktop layout: one per layout of the account (state/tabs.ts). A tab
// dragged out of the strip opens in a new window (docs/architecture.md "Desktop apps").
import { For, Show, createSignal, untrack } from "solid-js";
import Icon from "../ui/Icon";
import ContextMenu from "../ui/ContextMenu";
import { Confirm } from "../ui/Modal";
import type { MenuEntry } from "../ui/menu";
import {
  DEFAULT_LAYOUT_ID,
  dropIndex,
  leavesWindow,
  otherLayouts,
  type Tab,
} from "../state/tabs";
import { layouts, tabs } from "../state/tabsStore";
import {
  closeLayoutTab,
  deleteLayout,
  moveLayoutTab,
  moveTabToNewWindow,
  newLayoutTab,
  openLayoutTab,
  renameLayout,
  selectLayoutTab,
} from "./tabActions";
import "./tabs.css";

/** A press becomes a drag after this many pixels. */
const DRAG_START = 4;

interface Drag {
  id: string;
  /** Where the pointer went down, and how far the tab has moved since. */
  startX: number;
  startY: number;
  dx: number;
  dragging: boolean;
  /** The tab would leave the window if let go here. */
  out: boolean;
  /** Where it would stand among the others. */
  index: number;
}

export default function TabStrip() {
  let strip!: HTMLDivElement;
  const [drag, setDrag] = createSignal<Drag>();
  const [editing, setEditing] = createSignal<string>();
  const [menu, setMenu] = createSignal<{
    x: number;
    y: number;
    tab?: Tab;
    anchor?: Element;
  }>();
  const [deleting, setDeleting] = createSignal<Tab>();
  const many = () => tabs().tabs.length > 1;

  const tabElements = () =>
    [...strip.querySelectorAll<HTMLElement>(".tb-tab")].filter((el) => el.dataset.id);

  const onPointerDown = (e: PointerEvent, tab: Tab) => {
    if (e.button !== 0 || editing() === tab.id) return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    setDrag({
      id: tab.id,
      startX: e.clientX,
      startY: e.clientY,
      dx: 0,
      dragging: false,
      out: false,
      index: 0,
    });
  };

  const onPointerMove = (e: PointerEvent) => {
    const d = drag();
    if (!d) return;
    const dx = e.clientX - d.startX;
    const dy = e.clientY - d.startY;
    if (!d.dragging && Math.hypot(dx, dy) < DRAG_START) return;
    const others = tabElements().filter((el) => el.dataset.id !== d.id);
    const middles = others.map((el) => {
      const r = el.getBoundingClientRect();
      return r.left + r.width / 2;
    });
    const out =
      many() &&
      leavesWindow({ x: e.clientX, y: e.clientY }, strip.getBoundingClientRect(), {
        width: innerWidth,
        height: innerHeight,
      });
    setDrag({ ...d, dx, dragging: true, out, index: dropIndex(middles, e.clientX) });
  };

  const onPointerUp = (tab: Tab) => {
    const d = drag();
    setDrag(undefined);
    if (!d) return;
    if (!d.dragging) return selectLayoutTab(tab.id);
    if (d.out) moveTabToNewWindow(tab.id);
    else moveLayoutTab(tab.id, d.index);
  };

  const tabMenu = (tab: Tab): MenuEntry[] => [
    { label: "Rename", icon: "edit", run: () => setEditing(tab.id) },
    {
      label: "Move to New Window",
      icon: "share",
      disabled: !many(),
      run: () => moveTabToNewWindow(tab.id),
    },
    {
      label: "Close Tab",
      icon: "close",
      disabled: !many(),
      run: () => closeLayoutTab(tab.id),
    },
    "separator",
    {
      label: "Delete Layout…",
      icon: "trash",
      danger: true,
      disabled: tab.id === DEFAULT_LAYOUT_ID,
      run: () => setDeleting(tab),
    },
  ];

  const openMenu = (): MenuEntry[] => {
    const others = otherLayouts(tabs(), layouts());
    return [
      { label: "New Tab", icon: "plus", run: () => void newLayoutTab() },
      ...(others.length ? (["separator"] as const) : []),
      ...others.map((l) => ({
        label: l.name,
        icon: "layers" as const,
        run: () => openLayoutTab(l),
      })),
    ];
  };

  return (
    <div class="tb" ref={strip} role="tablist" aria-label="Layouts">
      <For each={tabs().tabs}>
        {(tab) => {
          const active = () => tabs().active === tab.id;
          const mine = () =>
            drag()?.id === tab.id && drag()?.dragging ? drag() : undefined;
          return (
            <div
              class="tb-tab"
              classList={{ active: active(), dragging: !!mine(), out: !!mine()?.out }}
              style={{ transform: mine() ? `translateX(${mine()!.dx}px)` : undefined }}
              data-id={tab.id}
              role="tab"
              tabindex={active() ? 0 : -1}
              aria-selected={active()}
              title={tab.name}
              onPointerDown={(e) => onPointerDown(e, tab)}
              onPointerMove={onPointerMove}
              onPointerUp={() => onPointerUp(tab)}
              onPointerCancel={() => setDrag(undefined)}
              onAuxClick={(e) => {
                if (e.button === 1 && many()) closeLayoutTab(tab.id);
              }}
              onDblClick={() => setEditing(tab.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ x: e.clientX, y: e.clientY, tab });
              }}
              onKeyDown={(e) => {
                if (e.target !== e.currentTarget) return;
                const list = untrack(tabs).tabs;
                const at = list.findIndex((o) => o.id === tab.id);
                const go = (i: number) => {
                  const next = list[(i + list.length) % list.length]!;
                  selectLayoutTab(next.id);
                  queueMicrotask(() =>
                    strip.querySelector<HTMLElement>(`[data-id="${next.id}"]`)?.focus(),
                  );
                };
                if (e.key === "ArrowRight") go(at + 1);
                else if (e.key === "ArrowLeft") go(at - 1);
                else if (e.key === "F2") setEditing(tab.id);
                else return;
                e.preventDefault();
              }}
            >
              <Show
                when={editing() === tab.id}
                fallback={<span class="tb-name">{tab.name}</span>}
              >
                <input
                  class="tb-edit"
                  value={tab.name}
                  maxLength={100}
                  aria-label="Layout name"
                  ref={(el) => queueMicrotask(() => (el.focus(), el.select()))}
                  onPointerDown={(e) => e.stopPropagation()}
                  onKeyDown={(e) => {
                    e.stopPropagation();
                    if (e.key === "Enter") e.currentTarget.blur();
                    if (e.key === "Escape") {
                      e.currentTarget.value = tab.name;
                      e.currentTarget.blur();
                    }
                  }}
                  onBlur={(e) => {
                    setEditing(undefined);
                    const name = e.currentTarget.value;
                    if (name.trim() && name !== tab.name) void renameLayout(tab.id, name);
                  }}
                />
              </Show>
              <Show when={many()}>
                <button
                  type="button"
                  class="tb-close"
                  aria-label={`Close ${tab.name}`}
                  tabindex={-1}
                  onPointerDown={(e) => e.stopPropagation()}
                  onClick={() => closeLayoutTab(tab.id)}
                >
                  <Icon name="close" />
                </button>
              </Show>
            </div>
          );
        }}
      </For>
      <button
        type="button"
        class="tb-new tip"
        data-tip="New tab"
        aria-label="New tab"
        onClick={() => void newLayoutTab()}
      >
        <Icon name="plus" />
      </button>
      <button
        type="button"
        class="tb-new tip"
        data-tip="Open layout"
        aria-label="Open layout"
        aria-haspopup="menu"
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          setMenu(
            menu() ? undefined : { x: r.left, y: r.bottom, anchor: e.currentTarget },
          );
        }}
      >
        <Icon name="chev" />
      </button>
      <Show when={menu()}>
        {(m) => (
          <ContextMenu
            x={m().x}
            y={m().y}
            label={m().tab ? "Tab" : "Layouts"}
            title={m().tab?.name}
            entries={untrack(() => (m().tab ? tabMenu(m().tab!) : openMenu()))}
            anchor={m().anchor}
            onClose={() => setMenu(undefined)}
          />
        )}
      </Show>
      <Show when={deleting()}>
        {(tab) => (
          <Confirm
            title="Delete layout"
            message={
              <p>
                Delete the layout “{tab().name}” from your account, on every device? This
                cannot be undone. Drawings stay: they belong to their symbols.
              </p>
            }
            confirm="Delete"
            danger
            onConfirm={() => {
              const id = tab().id;
              setDeleting(undefined);
              void deleteLayout(id);
            }}
            onClose={() => setDeleting(undefined)}
          />
        )}
      </Show>
    </div>
  );
}
