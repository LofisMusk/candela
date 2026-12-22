// Settings → Data providers: the user's own keys (docs/api-market.md). A key
// goes to the server once and never comes back; only its masked end is shown.
import { createSignal, For, onMount, Show } from "solid-js";
import { api, isApiError } from "../api";
import type { ProviderCredentials, ProviderEntry, SaveCredentials } from "../api/types";
import { errorMessage } from "../auth/form";
import { dropEarnings } from "../calendar/store";
import { Confirm } from "../ui/Modal";
import { formatAgo, providerHint, splitProviders } from "./model";

const base = "/api/v1/providers";
const keysOf = (id: string) => `${base}/${encodeURIComponent(id)}/credentials`;

export default function ProvidersSection(props: { touch: boolean }) {
  const [list, setList] = createSignal<ProviderEntry[]>();
  const [error, setError] = createSignal<string>();
  /** The provider whose form is open. */
  const [editing, setEditing] = createSignal<string>();
  const [removing, setRemoving] = createSignal<ProviderEntry>();
  const [busy, setBusy] = createSignal(false);
  const [removeError, setRemoveError] = createSignal<string>();

  const load = async () => {
    setError(undefined);
    try {
      setList(await api.request<ProviderEntry[]>("get", base));
    } catch (err) {
      setError(errorMessage(err));
    }
  };
  onMount(() => void load());

  const changed = (id: string, credentials: ProviderCredentials | null) => {
    setList((l) => l?.map((p) => (p.id === id ? { ...p, credentials } : p)));
    setEditing(undefined);
    if (id === "FINNHUB") dropEarnings();
  };

  const remove = async (p: ProviderEntry) => {
    setBusy(true);
    setRemoveError(undefined);
    try {
      await api.request<void>("delete", keysOf(p.id));
      changed(p.id, null);
      setRemoving(undefined);
    } catch (err) {
      setRemoveError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Show
      when={list()}
      fallback={
        <Show when={error()} fallback={<p class="st-note">Loading…</p>}>
          <p class="st-note st-error" role="alert">
            {error()}{" "}
            <button type="button" class="btn-link" onClick={() => void load()}>
              Retry
            </button>
          </p>
        </Show>
      }
    >
      {(all) => (
        <>
          <section class="st-section" aria-labelledby="st-keys">
            <h3 id="st-keys">Your keys</h3>
            <p class="st-note">
              Used only for your account. The server stores them encrypted and never shows
              them again.
            </p>
            <div class="st-group">
              <For each={splitProviders(all()).keyed}>
                {(p) => (
                  <div class="st-row st-provider">
                    <span class="st-row-main">
                      <span>{p.name}</span>
                      <span class="muted">{providerHint(p)}</span>
                      <span class="muted">{keyState(p)}</span>
                    </span>
                    <Show when={editing() !== p.id}>
                      <span class="st-row-actions">
                        <button
                          type="button"
                          class="pd-btn"
                          aria-label={`${p.credentials ? "Replace" : "Add"} the ${p.name} key`}
                          onClick={() => setEditing(p.id)}
                        >
                          {p.credentials ? "Replace" : "Add key"}
                        </button>
                        <Show when={p.credentials}>
                          <button
                            type="button"
                            class="pd-btn"
                            aria-label={`Remove the ${p.name} key`}
                            onClick={() => {
                              setRemoveError(undefined);
                              setRemoving(p);
                            }}
                          >
                            Remove
                          </button>
                        </Show>
                      </span>
                    </Show>
                    <Show when={editing() === p.id}>
                      <KeyForm
                        provider={p}
                        onSaved={(c) => changed(p.id, c)}
                        onCancel={() => setEditing(undefined)}
                      />
                    </Show>
                  </div>
                )}
              </For>
            </div>
          </section>
          <section class="st-section" aria-labelledby="st-keyless">
            <h3 id="st-keyless">No key needed</h3>
            <div class="st-group">
              <For each={splitProviders(all()).keyless}>
                {(p) => (
                  <div class="st-row">
                    <span>{p.name}</span>
                  </div>
                )}
              </For>
            </div>
          </section>
          <Show when={removing()}>
            {(p) => (
              <Confirm
                title={`Remove the ${p().name} key`}
                mode={props.touch ? "sheet" : "dialog"}
                message={
                  <p>
                    {p().purpose === "earnings"
                      ? "The calendar will show no company earnings until you add a key again."
                      : `Data from ${p().name} stops until you add a key again.`}
                  </p>
                }
                confirm="Remove"
                danger
                busy={busy()}
                error={removeError()}
                onClose={() => setRemoving(undefined)}
                onConfirm={() => void remove(p())}
              />
            )}
          </Show>
        </>
      )}
    </Show>
  );
}

function keyState(p: ProviderEntry): string {
  const c = p.credentials;
  if (!c) return "No key";
  const paper = c.environment === "paper" ? ", paper account" : "";
  return `Key ${c.key_hint}${paper}, saved ${formatAgo(c.updated_at, Date.now())}`;
}

function KeyForm(props: {
  provider: ProviderEntry;
  onSaved: (c: ProviderCredentials) => void;
  onCancel: () => void;
}) {
  const p = () => props.provider;
  const pair = () => p().key_kind === "pair";
  const [keyId, setKeyId] = createSignal("");
  const [secret, setSecret] = createSignal("");
  const [paper, setPaper] = createSignal(p().credentials?.environment === "paper");
  const [busy, setBusy] = createSignal(false);
  const [errors, setErrors] = createSignal<Record<string, string>>({});
  const ready = () => secret().trim() !== "" && (!pair() || keyId().trim() !== "");

  const save = async (e: SubmitEvent) => {
    e.preventDefault();
    if (busy() || !ready()) return;
    setBusy(true);
    setErrors({});
    const body: SaveCredentials = {
      key_id: pair() ? keyId().trim() : "",
      secret: secret().trim(),
      environment: p().id === "ALPACA" && paper() ? "paper" : "live",
    };
    try {
      props.onSaved(await api.request<ProviderCredentials>("put", keysOf(p().id), body));
    } catch (err) {
      const fields =
        isApiError(err, "validation_failed") && err.fieldErrors.length
          ? Object.fromEntries(err.fieldErrors.map((f) => [f.field, f.message]))
          : undefined;
      const detail = isApiError(err, "provider_error") ? err.detail : undefined;
      setErrors(fields ?? { form: detail ?? errorMessage(err) });
    } finally {
      setBusy(false);
    }
  };

  const field = (
    name: "key_id" | "secret",
    label: string,
    value: () => string,
    set: (v: string) => void,
  ) => (
    <label class="st-key-field">
      <span>{label}</span>
      <input
        // Not a password of this site: managers must not save or fill it.
        type={name === "secret" ? "password" : "text"}
        name={`provider-${name}`}
        class="st-input"
        autocomplete="off"
        data-1p-ignore
        data-lpignore="true"
        autocapitalize="off"
        spellcheck={false}
        value={value()}
        aria-invalid={errors()[name] ? "true" : undefined}
        onInput={(e) => set(e.currentTarget.value)}
      />
      <Show when={errors()[name]}>
        <span class="field-error" role="alert">
          {errors()[name]}
        </span>
      </Show>
    </label>
  );

  let form!: HTMLFormElement;
  onMount(() => form.querySelector("input")?.focus());

  return (
    <form
      ref={form}
      class="st-key-form"
      aria-label={`${p().name} key`}
      onSubmit={(e) => void save(e)}
    >
      <Show when={pair()}>{field("key_id", "Key ID", keyId, setKeyId)}</Show>
      {field("secret", pair() ? "Secret key" : "API key", secret, setSecret)}
      <Show when={p().id === "ALPACA"}>
        <label class="st-key-check">
          <input
            type="checkbox"
            checked={paper()}
            onChange={(e) => setPaper(e.currentTarget.checked)}
          />
          These are keys of an Alpaca paper account
        </label>
      </Show>
      <Show when={errors().form}>
        <p class="field-error" role="alert">
          {errors().form}
        </p>
      </Show>
      <div class="st-actions">
        <button type="submit" class="pd-btn primary" disabled={busy() || !ready()}>
          {busy() ? (pair() ? "Saving…" : "Checking…") : "Save"}
        </button>
        <button type="button" class="pd-btn" onClick={() => props.onCancel()}>
          Cancel
        </button>
        <Show when={p().key_url}>
          {(url) => (
            <a class="st-key-link" href={url()} target="_blank" rel="noopener noreferrer">
              Get a free key from {p().name}
            </a>
          )}
        </Show>
      </div>
    </form>
  );
}
