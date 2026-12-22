// A dialog shell shared by the trading, journal and drawing screens: a centred
// dialog on desktop, a bottom sheet or a full-screen page on phones. Styles are
// the dialog classes from pine/pine.css (6 px radius, 1 px elevation).
import { Show, onCleanup, onMount, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import Icon from "./Icon";
import "../pine/pine.css";
import "./modal.css";

export interface ModalProps {
  title: string;
  /** "dialog" (desktop), "sheet" (phones, bottom) or "full" (phones, full screen). */
  mode?: "dialog" | "sheet" | "full";
  /** Width of the desktop dialog in px. */
  width?: number;
  onClose: () => void;
  /** Footer buttons. */
  footer?: JSX.Element;
  /** Extra header content (right side). */
  actions?: JSX.Element;
  children: JSX.Element;
  class?: string;
  /** Does not darken the page: for settings that change what is behind the dialog. */
  clear?: boolean;
}

export default function Modal(props: ModalProps) {
  let dialog!: HTMLDivElement;
  const mode = () => props.mode ?? "dialog";
  onMount(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        props.onClose();
      }
    };
    document.addEventListener("keydown", onKey, true);
    onCleanup(() => document.removeEventListener("keydown", onKey, true));
    if (mode() === "dialog")
      (dialog.querySelector("input, select, textarea") as HTMLElement | null)?.focus();
  });
  return (
    <Portal>
      <div
        class="pd-scrim"
        classList={{
          sheet: mode() === "sheet",
          full: mode() === "full",
          clear: props.clear,
        }}
        onPointerDown={(e) => {
          if (e.target === e.currentTarget) props.onClose();
        }}
      >
        <div
          ref={dialog}
          class={`pd-dialog md-dialog ${props.class ?? ""}`}
          classList={{ sheet: mode() === "sheet", full: mode() === "full" }}
          style={
            mode() === "dialog"
              ? { width: `min(${props.width ?? 420}px, calc(100vw - 32px))` }
              : undefined
          }
          role="dialog"
          aria-modal="true"
          aria-label={props.title}
        >
          <Show when={mode() === "sheet"}>
            <span class="pd-grab" />
          </Show>
          <div class="pd-head">
            <Show when={mode() === "full"}>
              <button
                type="button"
                class="pd-icon md-back"
                aria-label="Back"
                onClick={() => props.onClose()}
              >
                <Icon name="back" size={22} />
              </button>
            </Show>
            <h2>{props.title}</h2>
            <span class="pd-spacer" />
            {props.actions}
            <Show when={mode() !== "full"}>
              <button
                type="button"
                class="pd-icon"
                aria-label="Close"
                onClick={() => props.onClose()}
              >
                <Icon name="close" />
              </button>
            </Show>
          </div>
          <div class="md-body">{props.children}</div>
          <Show when={props.footer}>
            <div class="md-foot">{props.footer}</div>
          </Show>
        </div>
      </div>
    </Portal>
  );
}

/** A yes/no question. */
export function Confirm(props: {
  title: string;
  message: JSX.Element;
  confirm: string;
  danger?: boolean;
  mode?: "dialog" | "sheet";
  busy?: boolean;
  error?: string;
  onConfirm: () => void;
  onClose: () => void;
}) {
  return (
    <Modal
      title={props.title}
      mode={props.mode}
      onClose={props.onClose}
      width={380}
      footer={
        <>
          <button type="button" class="pd-btn" onClick={() => props.onClose()}>
            Cancel
          </button>
          <button
            type="button"
            class="pd-btn primary"
            classList={{ danger: props.danger }}
            disabled={props.busy}
            onClick={() => props.onConfirm()}
          >
            {props.confirm}
          </button>
        </>
      }
    >
      <div class="md-text">{props.message}</div>
      <Show when={props.error}>
        <p class="md-error" role="alert">
          {props.error}
        </p>
      </Show>
    </Modal>
  );
}
