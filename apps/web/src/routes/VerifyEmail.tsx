import { A } from "@solidjs/router";
import { createSignal, Match, onMount, Switch } from "solid-js";
import { auth, isApiError } from "../api";
import { AuthLayout, Message } from "../auth/components";
import { errorMessage } from "../auth/form";
import { takeLinkToken } from "../auth/linkToken";
import { sessionStatus } from "../auth/session";

type State = "verifying" | "done" | "invalid" | "failed" | "missing";

/** Landing page for `/verify-email#token=…` links. */
export default function VerifyEmail() {
  const [state, setState] = createSignal<State>("verifying");
  const [error, setError] = createSignal<unknown>(null);
  let token: string | null = null;

  const verify = async () => {
    if (token === null) {
      setState("missing");
      return;
    }
    setState("verifying");
    try {
      await auth.verifyEmail(token);
      setState("done");
    } catch (err) {
      setError(err);
      setState(isApiError(err, "invalid_token") ? "invalid" : "failed");
    }
  };

  onMount(() => {
    token = takeLinkToken();
    void verify();
  });

  const title = () =>
    state() === "done"
      ? "Email verified"
      : state() === "verifying"
        ? "Verifying email"
        : "Cannot verify email";

  return (
    <AuthLayout title={title()}>
      <Switch>
        <Match when={state() === "verifying"}>
          <p class="auth-text" aria-busy="true">
            Checking your link.
          </p>
        </Match>
        <Match when={state() === "done"}>
          <Message kind="success">
            <p>Your email address is verified.</p>
          </Message>
          <div class="auth-actions">
            <A
              href={sessionStatus() === "signed-in" ? "/" : "/login"}
              class="btn btn-primary"
            >
              {sessionStatus() === "signed-in" ? "Continue" : "Sign in"}
            </A>
          </div>
        </Match>
        <Match when={state() === "invalid" || state() === "missing"}>
          <Message kind="error">
            <p>
              {state() === "missing"
                ? "This link is incomplete. Open it straight from the email."
                : "This link is invalid, already used or expired. Verification links are valid for 24 hours, and only the newest one works."}
            </p>
          </Message>
          <div class="auth-actions">
            <A href="/resend-verification" class="btn btn-primary">
              Send a new link
            </A>
            <A href="/login" class="btn">
              Back to sign in
            </A>
          </div>
        </Match>
        <Match when={state() === "failed"}>
          <Message kind="error">
            <p>{errorMessage(error())}</p>
          </Message>
          <div class="auth-actions">
            <button type="button" class="btn btn-primary" onClick={() => void verify()}>
              Try again
            </button>
          </div>
        </Match>
      </Switch>
    </AuthLayout>
  );
}
