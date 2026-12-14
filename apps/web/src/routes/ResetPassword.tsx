import { A } from "@solidjs/router";
import { createSignal, Match, onMount, Show, Switch } from "solid-js";
import { auth, isApiError } from "../api";
import { AuthLayout, Field, Message, SubmitButton } from "../auth/components";
import { assertServerReachable } from "../auth/server";
import { createForm, errorMessage } from "../auth/form";
import { takeLinkToken } from "../auth/linkToken";
import { checkPassword, PASSWORD_MIN } from "../auth/validate";

/** Landing page for `/reset-password#token=…` links. */
export default function ResetPassword() {
  const [token, setToken] = createSignal<string | null>(null);
  const [loaded, setLoaded] = createSignal(false);
  const [done, setDone] = createSignal(false);
  const form = createForm({ password: "" }, { password: checkPassword });

  onMount(() => {
    setToken(takeLinkToken());
    setLoaded(true);
  });

  const onSubmit = (e: SubmitEvent) => {
    e.preventDefault();
    const t = token();
    if (t === null) return;
    void form.submit(async ({ password }) => {
      await assertServerReachable();
      await auth.resetPassword(t, password);
      setDone(true);
    });
  };

  const invalid = () => token() === null || isApiError(form.formError(), "invalid_token");

  return (
    <Show when={loaded()}>
      <Switch>
        <Match when={done()}>
          <AuthLayout title="Password changed">
            <Message kind="success">
              <p>Your password is changed and every session was signed out.</p>
            </Message>
            <div class="auth-actions">
              <A href="/login" class="btn btn-primary">
                Sign in
              </A>
            </div>
          </AuthLayout>
        </Match>
        <Match when={invalid()}>
          <AuthLayout
            title="Reset link expired"
            footer={<A href="/login">Back to sign in</A>}
          >
            <Message kind="error">
              <p>
                {token() === null
                  ? "This link is incomplete. Open it straight from the email."
                  : "This link is invalid, already used or expired. Reset links are valid for 1 hour, and only the newest one works."}
              </p>
            </Message>
            <div class="auth-actions">
              <A href="/forgot-password" class="btn btn-primary">
                Request a new link
              </A>
            </div>
          </AuthLayout>
        </Match>
        <Match when={true}>
          <AuthLayout
            title="Set a new password"
            server
            footer={<A href="/login">Back to sign in</A>}
          >
            <form class="auth-form" onSubmit={onSubmit} noValidate>
              <Show when={form.formError()}>
                <Message kind="error">
                  <p>{errorMessage(form.formError())}</p>
                </Message>
              </Show>
              <Field
                label="New password"
                name="password"
                type="password"
                value={form.values().password}
                onInput={form.set("password")}
                autocomplete="new-password"
                error={form.errors().password}
                hint={`At least ${PASSWORD_MIN} characters`}
                autofocus
              />
              <SubmitButton pending={form.pending()} pendingLabel="Saving">
                Set password
              </SubmitButton>
            </form>
          </AuthLayout>
        </Match>
      </Switch>
    </Show>
  );
}
