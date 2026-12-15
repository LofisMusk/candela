import {
  createEffect,
  createSignal,
  createUniqueId,
  Show,
  type JSX,
  type ParentProps,
} from "solid-js";
import { showServerField } from "../api/server";
import { useIsMobile } from "../layout/useIsMobile";
import { ServerField } from "./ServerField";
import "./auth.css";

/**
 * Page frame for every auth screen; independent of the app shells. `server`
 * shows the server row (sign-in, register and the password screens) in builds
 * with the server picker (`showServerField`, the GitHub Pages copy) only.
 */
export function AuthLayout(
  props: ParentProps<{ title: string; footer?: JSX.Element; server?: boolean }>,
) {
  const isMobile = useIsMobile();
  createEffect(() => {
    document.title = `${props.title} · Candela`;
  });
  return (
    <div class="auth-page" classList={{ "auth-mobile": isMobile() }}>
      <main class="auth-panel" aria-labelledby="auth-title">
        <div class="auth-brand">Candela</div>
        <h1 id="auth-title">{props.title}</h1>
        <Show when={showServerField(props.server)}>
          <ServerField />
        </Show>
        {props.children}
      </main>
      <Show when={props.footer}>
        <div class="auth-footer">{props.footer}</div>
      </Show>
    </div>
  );
}

interface FieldProps {
  label: string;
  name: string;
  type?: "text" | "email" | "password";
  value: string;
  onInput: (value: string) => void;
  autocomplete: string;
  error?: string | undefined;
  hint?: string;
  autofocus?: boolean;
  /** Extra element on the label row (e.g. "Forgot password?"). */
  aside?: JSX.Element;
  /** Turn off autocapitalise/autocorrect (usernames, emails). */
  plain?: boolean;
}

export function Field(props: FieldProps) {
  const id = createUniqueId();
  const [revealed, setRevealed] = createSignal(false);
  const isPassword = () => props.type === "password";
  const describedBy = () =>
    props.error ? `${id}-error` : props.hint ? `${id}-hint` : undefined;
  let input: HTMLInputElement | undefined;
  createEffect(() => {
    // Not on touch screens: focusing pops the keyboard over the form.
    if (props.autofocus && !matchMedia("(pointer: coarse)").matches) input?.focus();
  });
  return (
    <div class="field">
      <div class="field-label-row">
        <label for={id}>{props.label}</label>
        {props.aside}
      </div>
      <div class="field-control" classList={{ "has-toggle": isPassword() }}>
        <input
          ref={input}
          id={id}
          name={props.name}
          type={isPassword() && revealed() ? "text" : (props.type ?? "text")}
          value={props.value}
          onInput={(e) => props.onInput(e.currentTarget.value)}
          autocomplete={props.autocomplete}
          autocapitalize={props.plain || isPassword() ? "none" : undefined}
          autocorrect={props.plain || isPassword() ? "off" : undefined}
          spellcheck={props.plain || isPassword() ? false : undefined}
          inputmode={props.type === "email" ? "email" : undefined}
          aria-invalid={props.error ? "true" : undefined}
          aria-describedby={describedBy()}
        />
        <Show when={isPassword()}>
          <button
            type="button"
            class="field-toggle"
            aria-controls={id}
            aria-pressed={revealed()}
            onClick={() => setRevealed((v) => !v)}
          >
            {revealed() ? "Hide" : "Show"}
          </button>
        </Show>
      </div>
      <Show when={props.error}>
        <span id={`${id}-error`} class="field-error">
          {props.error}
        </span>
      </Show>
      <Show when={props.hint && !props.error}>
        <span id={`${id}-hint`} class="field-hint">
          {props.hint}
        </span>
      </Show>
    </div>
  );
}

export function SubmitButton(
  props: ParentProps<{ pending: boolean; pendingLabel: string }>,
) {
  return (
    <button type="submit" class="btn btn-primary" disabled={props.pending}>
      {props.pending ? props.pendingLabel : props.children}
    </button>
  );
}

/** Inline status box; `role` makes screen readers announce it. */
export function Message(
  props: ParentProps<{ kind?: "error" | "success" | "info" }>,
): JSX.Element {
  return (
    <div
      class="auth-message"
      classList={{
        error: props.kind === "error",
        success: props.kind === "success",
      }}
      role={props.kind === "error" ? "alert" : "status"}
    >
      {props.children}
    </div>
  );
}
