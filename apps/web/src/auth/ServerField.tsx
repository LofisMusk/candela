// "Server" row of the sign-in screens: shows which Candela server this device
// talks to, and lets the user change it. Collapsed to one line once a server
// answers; opens by itself when the current one does not (e.g. the GitHub Pages
// build without a default server, where the page's own origin is no server).
import { createSignal, createUniqueId, onMount, Show } from "solid-js";
import { apiBase, currentServerLabel } from "../api/server";
import { checkCurrentServer, switchServer } from "./server";

export function ServerField() {
  const id = createUniqueId();
  const [editing, setEditing] = createSignal(false);
  const [value, setValue] = createSignal(apiBase());
  const [error, setError] = createSignal<string | null>(null);
  /** No server answers yet on a fresh device: ask for one (not an error). */
  const [asking, setAsking] = createSignal(false);
  const [pending, setPending] = createSignal(false);
  let input: HTMLInputElement | undefined;

  const open = () => {
    setValue(apiBase());
    setEditing(true);
    queueMicrotask(() => input?.focus());
  };

  onMount(async () => {
    const problem = await checkCurrentServer();
    if (!problem) return;
    // Same origin with nothing there (GitHub Pages): ask rather than blame.
    if (apiBase()) setError(problem);
    else setAsking(true);
    setValue(apiBase());
    setEditing(true);
  });

  const connect = async (e: SubmitEvent) => {
    e.preventDefault();
    if (pending()) return;
    setPending(true);
    setError(null);
    try {
      const problem = await switchServer(value());
      if (problem) setError(problem);
      else {
        setEditing(false);
        setAsking(false);
      }
    } finally {
      setPending(false);
    }
  };

  return (
    <Show
      when={editing()}
      fallback={
        <div class="auth-server">
          <span class="auth-server-label">Server</span>
          <span class="auth-server-host" title={apiBase() || undefined}>
            {currentServerLabel()}
          </span>
          <button type="button" class="btn-link" onClick={open}>
            Change
          </button>
        </div>
      }
    >
      {/* A form of its own (not nested in the sign-in form): Enter connects. */}
      <form class="auth-server-form" onSubmit={(e) => void connect(e)} noValidate>
        <div class="field">
          <div class="field-label-row">
            <label for={id}>Server</label>
          </div>
          <div class="field-control">
            <input
              ref={input}
              id={id}
              name="server"
              type="url"
              inputmode="url"
              autocomplete="url"
              autocapitalize="none"
              autocorrect="off"
              spellcheck={false}
              placeholder="https://candela.example.org"
              value={value()}
              onInput={(e) => {
                setValue(e.currentTarget.value);
                setError(null);
              }}
              aria-invalid={error() ? "true" : undefined}
              aria-describedby={`${id}-note`}
            />
          </div>
          <Show
            when={error()}
            fallback={
              <span id={`${id}-note`} class="field-hint">
                {asking()
                  ? "Enter the address of your Candela server."
                  : "Your Candela server's address. Leave empty to use this site."}
              </span>
            }
          >
            <span id={`${id}-note`} class="field-error" role="alert">
              {error()}
            </span>
          </Show>
        </div>
        <div class="auth-server-actions">
          <button type="submit" class="btn" disabled={pending()}>
            {pending() ? "Connecting" : "Connect"}
          </button>
          <button
            type="button"
            class="btn-link"
            onClick={() => {
              setEditing(false);
              setError(null);
            }}
          >
            Cancel
          </button>
        </div>
      </form>
    </Show>
  );
}
