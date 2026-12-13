import { createSignal } from "solid-js";
import { isApiError } from "../api";
import type { Check } from "./validate";

/** Human text for an API failure; branches on the stable `code` only. */
export function errorMessage(err: unknown): string {
  if (!isApiError(err)) return "Something went wrong. Try again.";
  switch (err.code) {
    case "network":
      return "Cannot reach the server. Check your connection and try again.";
    case "rate_limited":
      return err.retryAfter
        ? `Too many attempts. Try again in ${formatSeconds(err.retryAfter)}.`
        : "Too many attempts. Try again in a minute.";
    case "invalid_credentials":
      return "Wrong email, username or password.";
    case "email_not_verified":
      return "Verify your email address before signing in.";
    case "registration_closed":
      return "Registration is closed on this server.";
    case "username_taken":
      return "This username is taken.";
    case "invalid_token":
      return "This link is invalid or has expired.";
    case "validation_failed":
      return "Check the highlighted fields.";
    case "internal":
      return "The server had a problem. Try again.";
    case "challenge_expired":
      return "The passkey request expired. Try again.";
    case "passkey_rejected":
      return "The passkey could not be verified. Try again.";
    case "passkey_exists":
      return "This passkey is already registered.";
    case "last_credential":
      return "This is your only way to sign in. Add another passkey or set a password first.";
    case "passkeys_unavailable":
      return "Passkeys are not available on this server.";
    case "limit_reached":
      return "You have reached the limit.";
    default:
      return err.message || "Something went wrong. Try again.";
  }
}

export function formatSeconds(s: number): string {
  if (s < 60) return `${s} s`;
  const m = Math.ceil(s / 60);
  return m === 1 ? "1 minute" : `${m} minutes`;
}

/**
 * Field values, client-side checks, server field errors and a pending flag for
 * one form. Checks run on submit; a field's error clears as soon as it is edited.
 */
export function createForm<K extends string>(
  initial: Record<K, string>,
  checks: Partial<Record<K, Check>> = {},
) {
  const [values, setValues] = createSignal<Record<K, string>>({ ...initial });
  const [errors, setErrors] = createSignal<Partial<Record<K, string>>>({});
  const [formError, setFormError] = createSignal<unknown>(null);
  const [pending, setPending] = createSignal(false);

  const set = (key: K) => (value: string) => {
    setValues((v) => ({ ...v, [key]: value }));
    setErrors((e) => ({ ...e, [key]: undefined }));
  };

  const validate = (only?: readonly K[]): boolean => {
    const found: Partial<Record<K, string>> = {};
    for (const key of (only ?? Object.keys(checks)) as K[]) {
      const message = checks[key]?.(values()[key]);
      if (message) found[key] = message;
    }
    setErrors(() => found);
    return Object.keys(found).length === 0;
  };

  /**
   * Runs `action` unless a submit is pending; maps server field errors onto
   * fields. `only` limits the client-side checks to those fields.
   */
  const submit = async (
    action: (values: Record<K, string>) => Promise<void>,
    only?: readonly K[],
  ) => {
    if (pending()) return;
    setFormError(null);
    if (!validate(only)) return;
    setPending(true);
    try {
      await action(values());
    } catch (err) {
      if (isApiError(err, "validation_failed") && err.fieldErrors.length) {
        const found: Partial<Record<K, string>> = {};
        for (const fe of err.fieldErrors) {
          if (fe.field in initial) found[fe.field as K] = capitalize(fe.message);
        }
        setErrors(() => found);
      }
      setFormError(err);
    } finally {
      setPending(false);
    }
  };

  return {
    values,
    errors,
    formError,
    setFormError,
    pending,
    set,
    submit,
  };
}

function capitalize(s: string): string {
  return s.charAt(0).toUpperCase() + s.slice(1);
}
