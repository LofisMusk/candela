import { A, useNavigate, useSearchParams } from "@solidjs/router";
import { createEffect, createSignal, Show } from "solid-js";
import { auth, isApiError } from "../api";
import { AuthLayout, Field, Message, SubmitButton } from "../auth/components";
import { createForm, errorMessage } from "../auth/form";
import { sessionStatus } from "../auth/session";
import { checkEmail, safeNext } from "../auth/validate";

const required = (what: string) => (v: string) =>
  v.trim() ? undefined : `Enter ${what}`;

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

  // Also covers a session resumed at startup or signed in from another tab.
  createEffect(() => {
    if (sessionStatus() === "signed-in")
      navigate(safeNext(params.next), { replace: true });
  });

  const onSubmit = (e: SubmitEvent) => {
    e.preventDefault();
    setResent(false);
    void form.submit(async ({ identifier, password }) => {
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
          autocomplete="username"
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
      </form>
    </AuthLayout>
  );
}
