import { A } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { auth } from "../api";
import { AuthLayout, Field, Message, SubmitButton } from "../auth/components";
import { assertServerReachable } from "../auth/server";
import { createForm, errorMessage } from "../auth/form";
import { checkEmail } from "../auth/validate";
import CheckInbox from "./CheckInbox";

/** Asks for a password-reset link. */
export default function ForgotPassword() {
  const form = createForm({ email: "" }, { email: checkEmail });
  const [sentTo, setSentTo] = createSignal<string | null>(null);

  const onSubmit = (e: SubmitEvent) => {
    e.preventDefault();
    void form.submit(async ({ email }) => {
      await assertServerReachable();
      await auth.forgotPassword(email.trim());
      setSentTo(email.trim());
    });
  };

  return (
    <Show
      when={sentTo()}
      fallback={
        <AuthLayout
          title="Reset password"
          server
          footer={<A href="/login">Back to sign in</A>}
        >
          <p class="auth-text">
            Enter the email address of your account and we will send you a link to set a
            new password.
          </p>
          <form class="auth-form" onSubmit={onSubmit} noValidate>
            <Show when={form.formError()}>
              <Message kind="error">
                <p>{errorMessage(form.formError())}</p>
              </Message>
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
            <SubmitButton pending={form.pending()} pendingLabel="Sending">
              Send reset link
            </SubmitButton>
          </form>
        </AuthLayout>
      }
    >
      {(email) => (
        <CheckInbox
          email={email()}
          what="a link to reset your password"
          validity="The link is valid for 1 hour."
          resend={() => auth.forgotPassword(email())}
        />
      )}
    </Show>
  );
}
