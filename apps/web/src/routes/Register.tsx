import { A, useNavigate } from "@solidjs/router";
import { createEffect, createSignal, Show } from "solid-js";
import { auth, isApiError } from "../api";
import { AuthLayout, Field, Message, SubmitButton } from "../auth/components";
import { assertServerReachable } from "../auth/server";
import { createForm, errorMessage } from "../auth/form";
import {
  passkeyErrorMessage,
  passkeysAvailable,
  signUpWithPasskey,
} from "../auth/passkeys";
import { suggestPasskeyName } from "../auth/webauthn";
import { sessionStatus } from "../auth/session";
import {
  checkEmail,
  checkPassword,
  checkUsername,
  PASSWORD_MIN,
  USERNAME_MAX,
  USERNAME_MIN,
} from "../auth/validate";
import CheckInbox from "./CheckInbox";

export default function Register() {
  const navigate = useNavigate();
  const form = createForm(
    { email: "", username: "", password: "" },
    { email: checkEmail, username: checkUsername, password: checkPassword },
  );
  const [sentTo, setSentTo] = createSignal<string | null>(null);

  createEffect(() => {
    if (sessionStatus() === "signed-in") navigate("/", { replace: true });
  });

  const onSubmit = (e: SubmitEvent) => {
    e.preventDefault();
    setWithPasskey(false);
    void form.submit(async ({ email, username, password }) => {
      await assertServerReachable();
      await auth.register(email.trim(), username, password);
      setSentTo(email.trim());
    });
  };

  const [withPasskey, setWithPasskey] = createSignal(false);

  /** Passwordless sign-up: email + username + a passkey on this device. */
  const onPasskey = () => {
    setWithPasskey(true);
    void form.submit(
      async ({ email, username }) => {
        await assertServerReachable();
        await signUpWithPasskey(
          email.trim(),
          username,
          suggestPasskeyName(navigator.userAgent, navigator.platform),
        );
        setSentTo(email.trim());
      },
      ["email", "username"],
    );
  };

  const usernameTaken = () => isApiError(form.formError(), "username_taken");
  const formErrorText = () =>
    withPasskey()
      ? passkeyErrorMessage(form.formError(), "create")
      : errorMessage(form.formError());

  return (
    <Show
      when={sentTo()}
      fallback={
        <AuthLayout
          title="Create account"
          server
          footer={
            <>
              Already have an account? <A href="/login">Sign in</A>
            </>
          }
        >
          <form class="auth-form" onSubmit={onSubmit} noValidate>
            <Show when={form.formError() && !usernameTaken() ? formErrorText() : null}>
              {(text) => (
                <Message kind="error">
                  <p>{text()}</p>
                </Message>
              )}
            </Show>
            <Field
              label="Email"
              name="email"
              type="email"
              value={form.values().email}
              onInput={form.set("email")}
              autocomplete="email"
              error={form.errors().email}
              autofocus
              plain
            />
            <Field
              label="Username"
              name="username"
              value={form.values().username}
              onInput={(v) => {
                form.set("username")(v);
                if (usernameTaken()) form.setFormError(null);
              }}
              autocomplete="username"
              error={
                form.errors().username ??
                (usernameTaken() ? errorMessage(form.formError()) : undefined)
              }
              hint={`${USERNAME_MIN}–${USERNAME_MAX} characters: letters, digits, _ . -`}
              plain
            />
            <Field
              label="Password"
              name="password"
              type="password"
              value={form.values().password}
              onInput={form.set("password")}
              autocomplete="new-password"
              error={form.errors().password}
              hint={`At least ${PASSWORD_MIN} characters`}
            />
            <SubmitButton
              pending={form.pending() && !withPasskey()}
              pendingLabel="Creating account"
            >
              Create account
            </SubmitButton>
            <Show when={passkeysAvailable()}>
              <div class="auth-or">or</div>
              <button
                type="button"
                class="btn"
                disabled={form.pending()}
                onClick={onPasskey}
              >
                {form.pending() && withPasskey()
                  ? "Waiting for passkey"
                  : "Create account with a passkey"}
              </button>
              <p class="field-hint">
                No password: you sign in with this device's fingerprint, face or PIN. You
                can add a password later.
              </p>
            </Show>
          </form>
        </AuthLayout>
      }
    >
      {(email) => (
        <CheckInbox
          email={email()}
          what="a link to verify your address"
          validity="The link is valid for 24 hours."
          resend={() => auth.resendVerification(email())}
        />
      )}
    </Show>
  );
}
