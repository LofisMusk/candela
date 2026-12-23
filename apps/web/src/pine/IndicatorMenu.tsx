import { Show, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import Icon from "../ui/Icon";
import { hasAlertCalls } from "../alerts/model";
import { volumePref } from "../state/workspace";
import { errorText } from "../api/errors";
import { openInEditor } from "./actions";
import { availableUpdate, updateFromCommunity } from "./community";
import {
  VOLUME_UID,
  chartIndicators,
  indicatorTitle,
  indicatorViews,
  pineEngine,
  removeChartIndicator,
  scriptById,
  setChartIndicatorVisible,
} from "./store";
import "./pine.css";

export interface IndicatorMenuProps {
  uid: string;
  /** Client coordinates of the click (desktop popover). */
  x: number;
  y: number;
  /** Action sheet with 44 px rows (phones). */
  sheet?: boolean;
  onClose: () => void;
  onSettings: (uid: string) => void;
  /** Desktop only: the Pine editor exists there. */
  onEditor?: () => void;
  /** "Add alert on …": shown for scripts with alertcondition() or alert() calls. */
  onAlert?: (uid: string) => void;
}

/** Menu for an indicator on the chart, opened from its status line. */
export default function IndicatorMenu(props: IndicatorMenuProps) {
  let menu!: HTMLDivElement;
  const ind = () => chartIndicators().find((i) => i.uid === props.uid);
  const view = () => indicatorViews()[props.uid];
  const error = () => view()?.state?.error?.message ?? view()?.diagnostics?.[0]?.message;
  /** The published script this indicator was added from. */
  const community = () => {
    const r = ind()?.ref;
    return r?.kind === "script" ? r.community : undefined;
  };
  const [updating, setUpdating] = createSignal(false);
  const [updateError, setUpdateError] = createSignal<string>();
  const update = async () => {
    const c = community();
    if (!c) return;
    setUpdating(true);
    setUpdateError(undefined);
    try {
      await updateFromCommunity(c.id);
      props.onClose();
    } catch (e) {
      setUpdateError(errorText(e));
    } finally {
      setUpdating(false);
    }
  };
  const script = () => {
    const r = ind()?.ref;
    return r?.kind === "script" ? scriptById(r.scriptId) : undefined;
  };

  onMount(() => {
    if (props.sheet) return;
    // Keep the popover on screen.
    const r = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(props.x, innerWidth - r.width - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(props.y + 4, innerHeight - r.height - 4))}px`;
    (menu.querySelector("button") as HTMLButtonElement | null)?.focus();
    const onDown = (e: PointerEvent) => {
      if (!menu.contains(e.target as Node)) props.onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") props.onClose();
    };
    // Defer so the click that opened the menu does not close it.
    setTimeout(() => document.addEventListener("pointerdown", onDown), 0);
    document.addEventListener("keydown", onKey);
    onCleanup(() => {
      document.removeEventListener("pointerdown", onDown);
      document.removeEventListener("keydown", onKey);
    });
  });

  /** Whether the script can drive an alert. */
  const alertable = () => {
    const i = ind();
    if (!i) return false;
    if (view()?.state?.alertConditions?.length) return true;
    const source =
      i.ref.kind === "builtin"
        ? pineEngine()?.builtinIndicatorSource(i.ref.id)
        : i.ref.source;
    return !!source && hasAlertCalls(source);
  };

  const act = (fn: () => void) => () => {
    fn();
    props.onClose();
  };

  const openSource = () => {
    const i = ind();
    if (!i) return;
    const s = script();
    if (s) openInEditor({ kind: "script", scriptId: s.id });
    else {
      const source =
        i.ref.kind === "builtin"
          ? pineEngine()?.builtinIndicatorSource(i.ref.id)
          : i.ref.source;
      if (source)
        openInEditor({ kind: "copy", name: `${indicatorTitle(i)} (copy)`, source });
    }
    props.onEditor?.();
  };

  const volumeItems = () => (
    <>
      <div class="pm-head">
        <b>Volume</b>
      </div>
      <button
        type="button"
        role="menuitem"
        onClick={act(() =>
          setChartIndicatorVisible(VOLUME_UID, volumePref() !== "shown"),
        )}
      >
        <Icon name={volumePref() === "shown" ? "eye-off" : "eye"} />
        {volumePref() === "shown" ? "Hide" : "Show"}
      </button>
      <button
        type="button"
        role="menuitem"
        class="pm-danger"
        onClick={act(() => removeChartIndicator(VOLUME_UID))}
      >
        <Icon name="trash" />
        Remove
      </button>
    </>
  );

  const items = () => (
    <Show when={ind()} fallback={props.uid === VOLUME_UID ? volumeItems() : undefined}>
      {(i) => (
        <>
          <div class="pm-head">
            <b>{indicatorTitle(i())}</b>
            <span class="muted">{view()?.state?.inputsSummary}</span>
            <Show when={community()}>
              {(c) => (
                <span class="muted">
                  by {c().author} · version {c().version}
                </span>
              )}
            </Show>
            <Show when={error()}>
              <span class="pm-error">{error()}</span>
            </Show>
            <Show when={updateError()}>
              <span class="pm-error">{updateError()}</span>
            </Show>
          </div>
          <Show when={availableUpdate(i().ref)}>
            {(v) => (
              <button
                type="button"
                role="menuitem"
                disabled={updating()}
                onClick={() => void update()}
              >
                <Icon name="refresh" />
                {updating() ? "Updating…" : `Update to version ${v()}`}
              </button>
            )}
          </Show>
          <button
            type="button"
            role="menuitem"
            onClick={act(() => props.onSettings(props.uid))}
          >
            <Icon name="gear" />
            Settings…
          </button>
          <Show when={props.onAlert && alertable()}>
            <button
              type="button"
              role="menuitem"
              onClick={act(() => props.onAlert?.(props.uid))}
            >
              <Icon name="bell-plus" />
              Add alert on {indicatorTitle(i())}…
            </button>
          </Show>
          <button
            type="button"
            role="menuitem"
            onClick={act(() => setChartIndicatorVisible(props.uid, !i().visible))}
          >
            <Icon name={i().visible ? "eye-off" : "eye"} />
            {i().visible ? "Hide" : "Show"}
          </button>
          <Show when={props.onEditor}>
            <button type="button" role="menuitem" onClick={act(openSource)}>
              <Icon name="code" />
              {script() ? "Edit source" : "Open source as a copy"}
            </button>
          </Show>
          <button
            type="button"
            role="menuitem"
            class="pm-danger"
            onClick={act(() => removeChartIndicator(props.uid))}
          >
            <Icon name="trash" />
            Remove
          </button>
        </>
      )}
    </Show>
  );

  return (
    <Portal>
      <Show
        when={props.sheet}
        fallback={
          <div class="pm-menu" ref={menu} role="menu" aria-label="Indicator">
            {items()}
          </div>
        }
      >
        <div
          class="pd-scrim sheet"
          onPointerDown={(e) => e.target === e.currentTarget && props.onClose()}
        >
          <div class="pd-dialog sheet pm-sheet" role="menu" aria-label="Indicator">
            <span class="pd-grab" />
            {items()}
            <button type="button" class="pm-cancel" onClick={props.onClose}>
              Cancel
            </button>
          </div>
        </div>
      </Show>
    </Portal>
  );
}
