// Settings → Security: password (via the reset email) and passkeys.
import { createSignal, For, onMount, Show } from "solid-js";
import { auth, isApiError, type Passkey } from "../api";
import { errorMessage } from "../auth/form";
import {
  addPasskey,
  listPasskeys,
  passkeyErrorMessage,
  passkeys,
  passkeysAvailable,
} from "../auth/passkeys";
import { currentUser } from "../auth/session";
import { suggestPasskeyName, webAuthnSupported } from "../auth/webauthn";
import { Confirm } from "../ui/Modal";
import {
  checkPasskeyName,
  formatAgo,
  formatDate,
  PASSKEY_NAME_MAX,
  upsertById,
  withoutId,
} from "./model";

export default function SecuritySection(props: { touch: boolean }) {
  return (
    <>
      <PasswordGroup touch={props.touch} />
      <PasskeysGroup touch={props.touch} />
    </>
  );
}

function PasswordGroup(props: { touch: boolean }) {
  const hasPassword = () => currentUser()?.has_password ?? true;
  const [state, setState] = createSignal<"idle" | "sending" | "sent">("idle");
  const [error, setError] = createSignal<string | null>(null);

  const send = async () => {
    const email = currentUser()?.email;
    if (!email || state() === "sending") return;
    setState("sending");
    setError(null);
    try {
      await auth.forgotPassword(email);
      setState("sent");
    } catch (err) {
      setError(errorMessage(err));
      setState("idle");
    }
  };

  return (
    <section class="st-section" aria-labelledby="st-password">
      <h3 id="st-password">Password</h3>
      <div class="st-group">
        <div class="st-row">
          <span class="st-row-main">
            <span>{hasPassword() ? "Password is set" : "No password"}</span>
            <span class="muted">
              {hasPassword()
                ? "We email you a link to choose a new one."
                : "You sign in with passkeys only. Add a password as a fallback."}
            </span>
          </span>
          <Show when={!props.touch}>
            <button
              type="button"
              class="pd-btn"
              disabled={state() !== "idle"}
              onClick={() => void send()}
            >
              {buttonLabel(hasPassword(), state())}
            </button>
          </Show>
        </div>
        <Show when={props.touch}>
          <button
            type="button"
            class="st-row st-link st-accent"
            disabled={state() !== "idle"}
            onClick={() => void send()}
          >
            {buttonLabel(hasPassword(), state())}
          </button>
        </Show>
      </div>
      <Show when={state() === "sent"}>
        <p class="st-note" role="status">
          We sent a link to <b>{currentUser()?.email}</b>. It is valid for 1 hour.
          Choosing a password signs you out on every device; your passkeys stay.
        </p>
      </Show>
      <Show when={error()}>
        <p class="st-note st-error" role="alert">
          {error()}
        </p>
      </Show>
    </section>
  );
}

function buttonLabel(hasPassword: boolean, state: "idle" | "sending" | "sent"): string {
  if (state === "sending") return "Sending link";
  if (state === "sent") return "Link sent";
  return hasPassword ? "Change password" : "Set a password";
}

function PasskeysGroup(props: { touch: boolean }) {
  const [list, setList] = createSignal<Passkey[] | null>(null);
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [adding, setAdding] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const [renaming, setRenaming] = createSignal<{ id: string; draft: string } | null>(
    null,
  );
  const [renameError, setRenameError] = createSignal<string | null>(null);
  const [deleting, setDeleting] = createSignal<Passkey | null>(null);
  const [deleteBusy, setDeleteBusy] = createSignal(false);
  const [deleteError, setDeleteError] = createSignal<unknown>(null);
  const now = Date.now();

  const load = async () => {
    setLoadError(null);
    try {
      setList(await listPasskeys());
    } catch (err) {
      if (!isApiError(err, "passkeys_unavailable")) setLoadError(errorMessage(err));
    }
  };
  onMount(() => void load());

  const add = async () => {
    if (adding()) return;
    setAdding(true);
    setError(null);
    try {
      const created = await addPasskey(
        suggestPasskeyName(navigator.userAgent, navigator.platform),
      );
      setList((l) => upsertById(l ?? [], created));
      // Offer a better name right away.
      setRenaming({ id: created.id, draft: created.name });
    } catch (err) {
      setError(passkeyErrorMessage(err, "create"));
    } finally {
      setAdding(false);
    }
  };

  const saveRename = async () => {
    const r = renaming();
    if (!r) return;
    const problem = checkPasskeyName(r.draft);
    if (problem) {
      setRenameError(problem);
      return;
    }
    setRenameError(null);
    try {
      const updated = await passkeys.rename(r.id, r.draft.trim());
      setList((l) => upsertById(l ?? [], updated));
      setRenaming(null);
    } catch (err) {
      setRenameError(errorMessage(err));
    }
  };

  const remove = async () => {
    const p = deleting();
    if (!p) return;
    setDeleteBusy(true);
    setDeleteError(null);
    try {
      await passkeys.remove(p.id);
      setList((l) => withoutId(l ?? [], p.id));
      setDeleting(null);
    } catch (err) {
      if (isApiError(err, "not_found")) {
        // Deleted elsewhere already.
        setList((l) => withoutId(l ?? [], p.id));
        setDeleting(null);
      } else setDeleteError(err);
    } finally {
      setDeleteBusy(false);
    }
  };

  const isLast = () => deleting() !== null && list()?.length === 1;

  return (
    <section class="st-section" aria-labelledby="st-passkeys">
      <h3 id="st-passkeys">Passkeys</h3>
      <Show
        when={passkeysAvailable()}
        fallback={
          <p class="st-note">
            {webAuthnSupported()
              ? "Passkeys are not available on this server. They need the app to be opened at a domain name over HTTPS (or localhost)."
              : "This browser cannot use passkeys here."}
          </p>
        }
      >
        <p class="st-note">
          Sign in with your fingerprint, face or device PIN instead of a password. A
          passkey lives on this device or in your password manager.
        </p>
        <Show when={loadError()}>
          <p class="st-note st-error" role="alert">
            {loadError()}{" "}
            <button type="button" class="btn-link" onClick={() => void load()}>
              Retry
            </button>
          </p>
        </Show>
        <div class="st-group">
          <Show when={list() === null && !loadError()}>
            <div class="st-row muted">Loading…</div>
          </Show>
          <Show when={list()?.length === 0}>
            <div class="st-row muted">No passkeys yet.</div>
          </Show>
          <For each={list() ?? []}>
            {(p) => (
              <div class="st-row st-passkey">
                <Show
                  when={renaming()?.id === p.id}
                  fallback={
                    <>
                      <span class="st-row-main">
                        <span>{p.name}</span>
                        <span class="muted">
                          Added {formatDate(p.created_at)} ·{" "}
                          {p.last_used_at
                            ? `last used ${formatAgo(p.last_used_at, now)}`
                            : "never used"}
                        </span>
                      </span>
                      <span class="st-row-actions">
                        <button
                          type="button"
                          class="pd-btn"
                          onClick={() => {
                            setRenameError(null);
                            setRenaming({ id: p.id, draft: p.name });
                          }}
                        >
                          Rename
                        </button>
                        <button
                          type="button"
                          class="pd-btn"
                          onClick={() => {
                            setDeleteError(null);
                            setDeleting(p);
                          }}
                        >
                          Delete
                        </button>
                      </span>
                    </>
                  }
                >
                  <form
                    class="st-rename"
                    onSubmit={(e) => {
                      e.preventDefault();
                      void saveRename();
                    }}
                  >
                    <input
                      class="st-input"
                      value={renaming()?.draft ?? ""}
                      maxLength={PASSKEY_NAME_MAX}
                      aria-label="Passkey name"
                      aria-invalid={renameError() ? "true" : undefined}
                      ref={(el) => queueMicrotask(() => el.select())}
                      onInput={(e) =>
                        setRenaming({ id: p.id, draft: e.currentTarget.value })
                      }
                      onKeyDown={(e) => {
                        if (e.key === "Escape") {
                          e.preventDefault();
                          setRenaming(null);
                        }
                      }}
                    />
                    <span class="st-row-actions">
                      <button type="submit" class="pd-btn primary">
                        Save
                      </button>
                      <button
                        type="button"
                        class="pd-btn"
                        onClick={() => setRenaming(null)}
                      >
                        Cancel
                      </button>
                    </span>
                    <Show when={renameError()}>
                      <span class="field-error">{renameError()}</span>
                    </Show>
                  </form>
                </Show>
              </div>
            )}
          </For>
          <Show when={props.touch}>
            <button
              type="button"
              class="st-row st-link st-accent"
              disabled={adding() || list() === null}
              onClick={() => void add()}
            >
              {adding() ? "Waiting for passkey" : "Add a passkey"}
            </button>
          </Show>
        </div>
        <Show when={!props.touch}>
          <div class="st-actions">
            <button
              type="button"
              class="pd-btn primary"
              disabled={adding() || list() === null}
              onClick={() => void add()}
            >
              {adding() ? "Waiting for passkey" : "Add a passkey"}
            </button>
          </div>
        </Show>
        <Show when={error()}>
          <p class="st-note st-error" role="alert">
            {error()}
          </p>
        </Show>
      </Show>
      <Show when={deleting()}>
        {(p) => (
          <Confirm
            title="Delete passkey"
            message={
              <>
                <p>
                  Delete “{p().name}”? You can no longer sign in with it. Remove it from
                  the device or password manager too.
                </p>
                <Show when={isLast() && !(currentUser()?.has_password ?? true)}>
                  <p class="muted">
                    This is your only passkey and the account has no password.
                  </p>
                </Show>
              </>
            }
            confirm="Delete"
            danger
            mode={props.touch ? "sheet" : "dialog"}
            busy={deleteBusy()}
            error={
              deleteError()
                ? isApiError(deleteError(), "last_credential")
                  ? "This is your only way to sign in. Add another passkey or set a password first (Password above)."
                  : errorMessage(deleteError())
                : undefined
            }
            onConfirm={() => void remove()}
            onClose={() => setDeleting(null)}
          />
        )}
      </Show>
    </section>
  );
}
