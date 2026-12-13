// WebAuthn glue for the passkey endpoints (docs/api-auth.md#passkeys).
//
// The server sends `options.publicKey` as WebAuthn JSON (binary fields in
// base64url) and expects `PublicKeyCredential.toJSON()` back. Browsers with
// `parseCreationOptionsFromJSON` / `parseRequestOptionsFromJSON` / `toJSON`
// (Chrome 129+, Firefox 119+, Safari 18.4+) do it natively; older ones (iOS 17
// and early 18) use the decoders below, which do the same for the fields the
// server sends.

/** Bytes → base64url without padding. */
export function toBase64Url(data: ArrayBuffer | ArrayBufferView): string {
  const bytes =
    data instanceof ArrayBuffer
      ? new Uint8Array(data)
      : new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** base64url (or standard base64, padded or not) → bytes. */
export function fromBase64Url(text: string): Uint8Array<ArrayBuffer> {
  const b64 = text.replace(/-/g, "+").replace(/_/g, "/").replace(/=+$/, "");
  if (/[^A-Za-z0-9+/]/.test(b64) || b64.length % 4 === 1)
    throw new TypeError("Invalid base64url");
  const binary = atob(b64 + "=".repeat((4 - (b64.length % 4)) % 4));
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

/**
 * Drops `null` members recursively. The server's WebAuthn library may send
 * `null` for unset optional fields, which WebIDL dictionaries reject (an enum
 * member cannot be `null`).
 */
export function withoutNulls<T>(value: T): T {
  if (Array.isArray(value)) return value.map((v: unknown) => withoutNulls(v)) as T;
  if (value && typeof value === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value)) {
      if (v !== null) out[k] = withoutNulls(v);
    }
    return out as T;
  }
  return value;
}

type Json = Record<string, unknown>;

interface CredentialDescriptorJson {
  type: string;
  id: string;
  transports?: string[];
}

function descriptors(list: unknown): PublicKeyCredentialDescriptor[] | undefined {
  if (!Array.isArray(list)) return undefined;
  return (list as CredentialDescriptorJson[]).map((d) => ({
    type: d.type as PublicKeyCredentialType,
    id: fromBase64Url(d.id),
    ...(d.transports ? { transports: d.transports as AuthenticatorTransport[] } : {}),
  }));
}

type ParseStatics = {
  parseCreationOptionsFromJSON?: (o: unknown) => PublicKeyCredentialCreationOptions;
  parseRequestOptionsFromJSON?: (o: unknown) => PublicKeyCredentialRequestOptions;
};

function statics(): ParseStatics | undefined {
  return typeof PublicKeyCredential === "undefined"
    ? undefined
    : (PublicKeyCredential as unknown as ParseStatics);
}

/** `options.publicKey` of a registration/sign-up challenge → `create()` options. */
export function creationOptions(json: unknown): PublicKeyCredentialCreationOptions {
  const clean = withoutNulls(json) as Json;
  const native = statics()?.parseCreationOptionsFromJSON;
  if (native) return native(clean);
  const user = clean.user as Json;
  const out = {
    ...clean,
    challenge: fromBase64Url(clean.challenge as string),
    user: { ...user, id: fromBase64Url(user.id as string) },
  } as unknown as PublicKeyCredentialCreationOptions;
  const exclude = descriptors(clean.excludeCredentials);
  if (exclude) out.excludeCredentials = exclude;
  return out;
}

/** `options.publicKey` of a sign-in challenge → `get()` options. */
export function requestOptions(json: unknown): PublicKeyCredentialRequestOptions {
  const clean = withoutNulls(json) as Json;
  const native = statics()?.parseRequestOptionsFromJSON;
  if (native) return native(clean);
  const out = {
    ...clean,
    challenge: fromBase64Url(clean.challenge as string),
  } as unknown as PublicKeyCredentialRequestOptions;
  const allow = descriptors(clean.allowCredentials);
  if (allow) out.allowCredentials = allow;
  return out;
}

/** The shape of `PublicKeyCredential.toJSON()` the server reads. */
export interface CredentialJson {
  id: string;
  rawId: string;
  type: string;
  authenticatorAttachment?: string | null;
  clientExtensionResults: Record<string, unknown>;
  response: Record<string, unknown>;
}

/** Minimal view of a credential, so tests can pass plain objects. */
export interface CredentialLike {
  id: string;
  rawId: ArrayBuffer;
  type: string;
  authenticatorAttachment?: string | null;
  response: object;
  getClientExtensionResults?: () => unknown;
  toJSON?: () => unknown;
}

/** `credential.toJSON()`, or the same built by hand where it is missing. */
export function credentialToJson(cred: CredentialLike): CredentialJson {
  if (typeof cred.toJSON === "function") return cred.toJSON() as CredentialJson;
  const r = cred.response as Record<string, unknown>;
  const response: Record<string, unknown> = {
    clientDataJSON: toBase64Url(r.clientDataJSON as ArrayBuffer),
  };
  if (r.attestationObject) {
    // Registration (AuthenticatorAttestationResponse).
    response.attestationObject = toBase64Url(r.attestationObject as ArrayBuffer);
    const getTransports = r.getTransports as (() => string[]) | undefined;
    if (typeof getTransports === "function")
      response.transports = getTransports.call(cred.response);
  } else {
    // Sign-in (AuthenticatorAssertionResponse).
    response.authenticatorData = toBase64Url(r.authenticatorData as ArrayBuffer);
    response.signature = toBase64Url(r.signature as ArrayBuffer);
    response.userHandle = r.userHandle ? toBase64Url(r.userHandle as ArrayBuffer) : null;
  }
  return {
    id: cred.id,
    rawId: toBase64Url(cred.rawId),
    type: cred.type,
    authenticatorAttachment: cred.authenticatorAttachment ?? null,
    clientExtensionResults:
      (cred.getClientExtensionResults?.() as Record<string, unknown> | undefined) ?? {},
    response,
  };
}

/** Whether this browser can do WebAuthn at all (needs a secure context). */
export function webAuthnSupported(): boolean {
  return (
    typeof window !== "undefined" &&
    window.isSecureContext &&
    typeof window.PublicKeyCredential === "function" &&
    typeof navigator.credentials?.get === "function"
  );
}

/** Whether passkey autofill (`mediation: "conditional"`) is available. */
export async function conditionalMediationAvailable(): Promise<boolean> {
  if (!webAuthnSupported()) return false;
  const pkc = PublicKeyCredential as unknown as {
    isConditionalMediationAvailable?: () => Promise<boolean>;
  };
  try {
    return (await pkc.isConditionalMediationAvailable?.()) ?? false;
  } catch {
    return false;
  }
}

/**
 * What a failed `navigator.credentials` call means for the user. `cancelled`
 * covers the user closing the sheet and timeouts (browsers report both as
 * `NotAllowedError`), so callers show nothing for it.
 */
export type CeremonyFailure =
  "cancelled" | "exists" | "unsupported" | "aborted" | "other";

export function ceremonyFailure(err: unknown): CeremonyFailure | null {
  if (!(err instanceof Error) || err.name === "ApiError") return null;
  switch (err.name) {
    case "NotAllowedError":
      return "cancelled";
    case "AbortError":
      return "aborted";
    case "InvalidStateError":
      // create(): the authenticator already holds a credential from excludeCredentials.
      return "exists";
    case "NotSupportedError":
    case "SecurityError":
      return "unsupported";
    default:
      return "other";
  }
}

/** A default passkey name from the device, e.g. "Safari on iPhone". */
export function suggestPasskeyName(ua: string, platform = ""): string {
  const device = /iPhone/.test(ua)
    ? "iPhone"
    : /iPad/.test(ua) || (/Macintosh/.test(ua) && /Mobile/.test(ua))
      ? "iPad"
      : /Android/.test(ua)
        ? "Android"
        : /Mac OS X|Macintosh/.test(ua) || /mac/i.test(platform)
          ? "Mac"
          : /Windows/.test(ua)
            ? "Windows"
            : /CrOS/.test(ua)
              ? "ChromeOS"
              : /Linux/.test(ua)
                ? "Linux"
                : "";
  const browser = /Edg\//.test(ua)
    ? "Edge"
    : /Firefox\/|FxiOS/.test(ua)
      ? "Firefox"
      : /Chrome\/|CriOS/.test(ua)
        ? "Chrome"
        : /Safari\//.test(ua)
          ? "Safari"
          : "";
  if (device && browser) return `${browser} on ${device}`;
  return device || browser || "Passkey";
}
