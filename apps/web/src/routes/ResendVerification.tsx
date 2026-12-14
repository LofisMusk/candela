import { A } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { auth } from "../api";
import { AuthLayout, Field, Message, SubmitButton } from "../auth/components";
import { assertServerReachable } from "../auth/server";
import { createForm, errorMessage } from "../auth/form";
import { checkEmail } from "../auth/validate";
import CheckInbox from "./CheckInbox";

/** Requests a new email-verification link (old links stop working). */
export default function ResendVerification() {
  const form = createForm({ email: "" }, { email: checkEmail });
  const [sentTo, setSentTo] = createSignal<string | null>(null);

  const onSubmit = (e: SubmitEvent) => {
    e.preventDefault();
    void form.submit(async ({ email }) => {
      await assertServerReachable();
      await auth.resendVerification(email.trim());
      setSentTo(email.trim());
    });
  };

  return (
    <Show
      when={sentTo()}
      fallback={
        <AuthLayout
          title="Verify your email"
          server
          footer={<A href="/login">Back to sign in</A>}
        >
          <p class="auth-text">
            Enter the email address you signed up with and we will send a new verification
            link.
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
              Send link
            </SubmitButton>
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
