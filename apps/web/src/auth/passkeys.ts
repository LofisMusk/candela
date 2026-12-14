// Passkey ceremonies against /api/v1/auth/passkeys (docs/api-auth.md#passkeys).
// Each is two calls: `…/options` → navigator.credentials → finish.
import { createSignal } from "solid-js";
import { api, isApiError, type Accepted, type Passkey, type User } from "../api";
import type { ApiClient } from "../api/client";
import { apiBase } from "../api/server";
import type { TokenResponse } from "../api/types";
import { errorMessage } from "./form";
import {
  ceremonyFailure,
  credentialToJson,
  creationOptions,
  requestOptions,
  webAuthnSupported,
  type CredentialLike,
} from "./webauthn";

const BASE = "/api/v1/auth/passkeys";
const noAuth = { auth: false } as const;

interface Challenge {
  challenge_id: string;
  options: { publicKey: unknown; mediation?: string };
}

/** Plain REST wrappers; the ceremonies below combine them with the browser. */
export function passkeysApi(client: ApiClient) {
  // The OpenAPI document types WebAuthn JSON as an opaque object, so these go
  // through the untyped `request`.
  const post = <T>(path: string, body: unknown, auth = true) =>
    client.request<T>("post", `${BASE}${path}`, body, auth ? {} : noAuth);
  return {
    list: () => client.request<Passkey[]>("get", BASE),
    rename: (id: string, name: string) =>
      client.request<Passkey>("patch", `${BASE}/${encodeURIComponent(id)}`, { name }),
    remove: (id: string) =>
      client.request<void>("delete", `${BASE}/${encodeURIComponent(id)}`),
    registerOptions: () => post<Challenge>("/register/options", undefined),
    register: (challenge_id: string, credential: unknown, name?: string) =>
      post<Passkey>("/register", { challenge_id, credential, ...(name ? { name } : {}) }),
    loginOptions: (identifier?: string) =>
      post<Challenge>("/login/options", identifier ? { identifier } : {}, false),
    login: (challenge_id: string, credential: unknown) =>
      post<TokenResponse>("/login", { challenge_id, credential }, false),
    signupOptions: (email: string, username: string) =>
      post<Challenge>("/signup/options", { email, username }, false),
    signup: (challenge_id: string, credential: unknown, name?: string) =>
      post<Accepted>(
        "/signup",
        { challenge_id, credential, ...(name ? { name } : {}) },
        false,
      ),
  };
}

export const passkeys = passkeysApi(api);

/**
 * `false` once the server said `503 passkeys_unavailable` (served on an IP
 * address, so there is no relying party ID) or the browser cannot do WebAuthn.
 * Passkey UI hides while this is false.
 */
const [refusedBy, setRefusedBy] = createSignal<string | null>(null);
/** Per server: switching to another server offers passkeys again. */
export const passkeysAvailable = () => refusedBy() !== apiBase() && webAuthnSupported();

/** Remembers `passkeys_unavailable`; returns the error for rethrowing. */
function note(err: unknown): unknown {
  if (isApiError(err, "passkeys_unavailable")) setRefusedBy(apiBase());
  return err;
}

async function create(options: unknown, signal?: AbortSignal) {
  const publicKey = creationOptions((options as Challenge["options"]).publicKey);
  const cred = await navigator.credentials.create({
    publicKey,
    ...(signal ? { signal } : {}),
  });
  if (!cred) throw new DOMException("No credential", "NotAllowedError");
  return credentialToJson(cred as unknown as CredentialLike);
}

/**
 * Signs in with a passkey and adopts the session.
 * - `conditional`: passkey autofill on the identifier field (usernameless);
 *   stays pending until the user picks a passkey there or `signal` aborts.
 * - otherwise a modal prompt: usernameless without `identifier`, or limited to
 *   that account's passkeys with it.
 */
export async function signInWithPasskey(opts: {
  identifier?: string;
  conditional?: boolean;
  signal?: AbortSignal;
}): Promise<User> {
  try {
    const challenge = await passkeys.loginOptions(
      opts.conditional ? undefined : opts.identifier,
    );
    opts.signal?.throwIfAborted();
    const publicKey = requestOptions(challenge.options.publicKey);
    const cred = await navigator.credentials.get({
      publicKey,
      ...(opts.conditional
        ? { mediation: "conditional" as CredentialMediationRequirement }
        : {}),
      ...(opts.signal ? { signal: opts.signal } : {}),
    });
    if (!cred) throw new DOMException("No credential", "NotAllowedError");
    const tokens = await passkeys.login(
      challenge.challenge_id,
      credentialToJson(cred as unknown as CredentialLike),
    );
    api.setSession(tokens);
    return tokens.user;
  } catch (err) {
    throw note(err);
  }
}

/** Passwordless sign-up: creates the account with a passkey (then verify email). */
export async function signUpWithPasskey(
  email: string,
  username: string,
  name: string,
): Promise<Accepted> {
  try {
    const challenge = await passkeys.signupOptions(email, username);
    const credential = await create(challenge.options);
    return await passkeys.signup(challenge.challenge_id, credential, name);
  } catch (err) {
    throw note(err);
  }
}

/** Adds a passkey to the signed-in account. */
export async function addPasskey(name: string): Promise<Passkey> {
  try {
    const challenge = await passkeys.registerOptions();
    const credential = await create(challenge.options);
    return await passkeys.register(challenge.challenge_id, credential, name);
  } catch (err) {
    throw note(err);
  }
}

/** Lists the account's passkeys (and learns whether the server supports them). */
export async function listPasskeys(): Promise<Passkey[]> {
  try {
    const list = await passkeys.list();
    setRefusedBy(null);
    return list;
  } catch (err) {
    throw note(err);
  }
}

/**
 * Text for a failed passkey ceremony, or `null` when there is nothing to say
 * (the user closed the browser's sheet, or the request was aborted).
 */
export function passkeyErrorMessage(
  err: unknown,
  during: "sign-in" | "create",
): string | null {
  const failure = ceremonyFailure(err);
  if (failure === "cancelled" || failure === "aborted") return null;
  if (failure === "exists") return "This device already has a passkey for this account.";
  if (failure === "unsupported")
    return "This browser cannot use passkeys on this address.";
  if (failure === "other") return "The passkey request failed. Try again.";
  if (during === "sign-in" && isApiError(err, "invalid_credentials"))
    return "This passkey was not recognised. Try another one, or sign in with your password.";
  return errorMessage(err);
}
