import { A, useNavigate, useSearchParams } from "@solidjs/router";
import { createEffect, createSignal, onCleanup, onMount, Show } from "solid-js";
import { auth, isApiError } from "../api";
import { AuthLayout, Field, Message, SubmitButton } from "../auth/components";
import { createForm, errorMessage } from "../auth/form";
import {
  passkeyErrorMessage,
  passkeysAvailable,
  signInWithPasskey,
} from "../auth/passkeys";
import { ceremonyFailure, conditionalMediationAvailable } from "../auth/webauthn";
import { sessionStatus } from "../auth/session";
import { assertServerReachable } from "../auth/server";
import { checkEmail, safeNext } from "../auth/validate";

const required = (what: string) => (v: string) =>
  v.trim() ? undefined : `Enter ${what}`;

/** Challenges live 5 minutes; renew the autofill request before that. */
const CONDITIONAL_RENEW_MS = 270_000;

/** Failures after which passkey autofill is offered again. */
function retryAutofill(err: unknown): boolean {
  if (ceremonyFailure(err) === "cancelled") return true;
  return (
    isApiError(err, "invalid_credentials") ||
    isApiError(err, "challenge_expired") ||
    isApiError(err, "passkey_rejected") ||
    isApiError(err, "email_not_verified")
  );
}

/**
 * Autofill runs in the background; only report what follows a passkey the
 * user picked (not a server without passkeys, the network or an expiry).
 */
function reportAutofill(err: unknown): boolean {
  return (
    isApiError(err, "invalid_credentials") ||
    isApiError(err, "passkey_rejected") ||
    isApiError(err, "email_not_verified") ||
    isApiError(err, "rate_limited")
  );
}

export default function Login() {
  const navigate = useNavigate();
  const [params] = useSearchParams<{ next: string }>();
  const form = createForm(
    { identifier: "", password: "" },
    {
      identifier: required("your email or username"),
      password: (v) => (v ? undefined : "Enter your password"),
    },
  );
  const [resent, setResent] = createSignal(false);
  const [passkeyPending, setPasskeyPending] = createSignal(false);
  const [passkeyError, setPasskeyError] = createSignal<string | null>(null);
  const [autofill, setAutofill] = createSignal(false);

  // Passkey autofill: a pending usernameless request that the browser answers
  // when the user picks a passkey in the identifier field's suggestions.
  let conditional: AbortController | null = null;
  let renew: ReturnType<typeof setTimeout> | undefined;
  const stopAutofill = () => {
    conditional?.abort();
    conditional = null;
    clearTimeout(renew);
  };
  const startAutofill = () => {
    stopAutofill();
    if (!passkeysAvailable()) return;
    const ctrl = new AbortController();
    conditional = ctrl;
    renew = setTimeout(startAutofill, CONDITIONAL_RENEW_MS);
    signInWithPasskey({ conditional: true, signal: ctrl.signal }).catch((err) => {
      if (ctrl.signal.aborted) return;
      clearTimeout(renew);
      if (reportAutofill(err)) showPasskeyError(err);
      if (retryAutofill(err)) renew = setTimeout(startAutofill, 1000);
    });
  };
  onMount(async () => {
    if (await conditionalMediationAvailable()) {
      setAutofill(true);
      startAutofill();
    }
  });
  onCleanup(stopAutofill);

  const showPasskeyError = (err: unknown) => {
    if (isApiError(err, "email_not_verified")) {
      form.setFormError(err);
      return;
    }
    setPasskeyError(passkeyErrorMessage(err, "sign-in"));
  };

  /** "Sign in with a passkey": for the typed account, or any passkey if empty. */
  const passkeySignIn = async () => {
    if (passkeyPending()) return;
    // Only one WebAuthn request at a time: drop the autofill one first.
    stopAutofill();
    setPasskeyPending(true);
    setPasskeyError(null);
    form.setFormError(null);
    try {
      const identifier = form.values().identifier.trim();
      await signInWithPasskey(identifier ? { identifier } : {});
    } catch (err) {
      showPasskeyError(err);
      if (autofill()) startAutofill();
    } finally {
      setPasskeyPending(false);
    }
  };

  // Also covers a session resumed at startup or signed in from another tab.
  createEffect(() => {
    if (sessionStatus() === "signed-in")
      navigate(safeNext(params.next), { replace: true });
  });

  const onSubmit = (e: SubmitEvent) => {
    e.preventDefault();
    setResent(false);
    setPasskeyError(null);
    void form.submit(async ({ identifier, password }) => {
      await assertServerReachable();
      await auth.login(identifier.trim(), password);
    });
  };

  const unverified = () => isApiError(form.formError(), "email_not_verified");
  const identifierIsEmail = () => checkEmail(form.values().identifier) === undefined;

  const resend = async () => {
    try {
      await auth.resendVerification(form.values().identifier.trim());
      setResent(true);
    } catch (err) {
      form.setFormError(err);
    }
  };

  return (
    <AuthLayout
      title="Sign in"
      server
      footer={
        <>
          New to Candela? <A href="/register">Create an account</A>
        </>
      }
    >
      <form class="auth-form" onSubmit={onSubmit} noValidate>
        <Show when={form.formError() && !unverified()}>
          <Message kind="error">
            <p>{errorMessage(form.formError())}</p>
          </Message>
        </Show>
        <Show when={passkeyError()}>
          {(text) => (
            <Message kind="error">
              <p>{text()}</p>
            </Message>
          )}
        </Show>
        <Show when={unverified()}>
          <Message kind="error">
            <p>{errorMessage(form.formError())}</p>
            <Show
              when={resent()}
              fallback={
                <Show
                  when={identifierIsEmail()}
                  fallback={
                    <A href="/resend-verification" class="btn-link">
                      Send a new verification link
                    </A>
                  }
                >
                  <button type="button" class="btn-link" onClick={() => void resend()}>
                    Send a new verification link
                  </button>
                </Show>
              }
            >
              <p>If the address can receive email, a new link is on its way.</p>
            </Show>
          </Message>
        </Show>
        <Field
          label="Email or username"
          name="identifier"
          value={form.values().identifier}
          onInput={form.set("identifier")}
          autocomplete={
            autofill() && passkeysAvailable() ? "username webauthn" : "username"
          }
          error={form.errors().identifier}
          autofocus
          plain
        />
        <Field
          label="Password"
          name="password"
          type="password"
          value={form.values().password}
          onInput={form.set("password")}
          autocomplete="current-password"
          error={form.errors().password}
          aside={
            <A href="/forgot-password" class="btn-link">
              Forgot password?
            </A>
          }
        />
        <SubmitButton pending={form.pending()} pendingLabel="Signing in">
          Sign in
        </SubmitButton>
        <Show when={passkeysAvailable()}>
          <div class="auth-or">or</div>
          <button
            type="button"
            class="btn"
            disabled={passkeyPending() || form.pending()}
            onClick={() => void passkeySignIn()}
          >
            {passkeyPending() ? "Waiting for passkey" : "Sign in with a passkey"}
          </button>
        </Show>
      </form>
    </AuthLayout>
  );
}
