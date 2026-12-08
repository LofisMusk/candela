import { A } from "@solidjs/router";
import { createSignal, Show } from "solid-js";
import { AuthLayout, Message } from "../auth/components";
import { errorMessage } from "../auth/form";

/**
 * Shown after register, resend and forgot-password. The server answers the same
 * way whether or not the address has an account, and so does this screen.
 */
export default function CheckInbox(props: {
  email: string;
  /** e.g. "a link to reset your password" */
  what: string;
  validity: string;
  resend: () => Promise<unknown>;
}) {
  const [state, setState] = createSignal<"idle" | "sending" | "sent">("idle");
  const [error, setError] = createSignal<unknown>(null);

  const resend = async () => {
    setState("sending");
    setError(null);
    try {
      await props.resend();
      setState("sent");
    } catch (err) {
      setError(err);
      setState("idle");
    }
  };

  return (
    <AuthLayout title="Check your inbox" footer={<A href="/login">Back to sign in</A>}>
      <p class="auth-text">
        If <strong>{props.email}</strong> can receive email, we sent {props.what}.{" "}
        {props.validity}
      </p>
      <Show when={error()}>
        <Message kind="error">
          <p>{errorMessage(error())}</p>
        </Message>
      </Show>
      <Show when={state() === "sent"}>
        <Message kind="success">
          <p>Sent again. Only the newest link works.</p>
        </Message>
      </Show>
      <div class="auth-actions">
        <button
          type="button"
          class="btn"
          disabled={state() === "sending"}
          onClick={() => void resend()}
        >
          {state() === "sending" ? "Sending" : "Send again"}
        </button>
      </div>
    </AuthLayout>
  );
}
