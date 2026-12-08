// Client-side checks mirroring server/src/auth/validate.rs, so forms can point at
// the field before a round trip. The server stays authoritative.

export const USERNAME_MIN = 3;
export const USERNAME_MAX = 32;
export const PASSWORD_MIN = 8;
export const PASSWORD_MAX = 256;
const EMAIL_MAX = 254;

/** Returns an error message, or undefined when the value is acceptable. */
export type Check = (value: string) => string | undefined;

export const checkEmail: Check = (raw) => {
  const email = raw.trim();
  if (!email) return "Enter your email address";
  const at = email.indexOf("@");
  const local = email.slice(0, at);
  const domain = email.slice(at + 1);
  const valid =
    email.length <= EMAIL_MAX &&
    !/[\s\p{Cc}]/u.test(email) &&
    at > 0 &&
    local.length > 0 &&
    !domain.includes("@") &&
    domain.includes(".") &&
    !domain.startsWith(".") &&
    !domain.endsWith(".");
  return valid ? undefined : "Enter a valid email address";
};

export const checkUsername: Check = (username) => {
  const len = [...username].length;
  if (len < USERNAME_MIN || len > USERNAME_MAX) {
    return `Use ${USERNAME_MIN}–${USERNAME_MAX} characters`;
  }
  if (!/^[A-Za-z0-9][A-Za-z0-9_.-]*$/.test(username)) {
    return "Use letters, digits, _ . or -, starting with a letter or digit";
  }
  return undefined;
};

export const checkPassword: Check = (password) => {
  const len = [...password].length;
  if (len < PASSWORD_MIN) return `Use at least ${PASSWORD_MIN} characters`;
  if (len > PASSWORD_MAX) return `Use at most ${PASSWORD_MAX} characters`;
  return undefined;
};

/** Reads `token` from a URL fragment such as `#token=abc` (emailed links). */
export function tokenFromHash(hash: string): string | null {
  const params = new URLSearchParams(hash.startsWith("#") ? hash.slice(1) : hash);
  const token = params.get("token");
  return token ? token : null;
}

/**
 * Where to go after signing in. Only same-origin absolute paths are accepted, so
 * `?next=` cannot send the user to another site.
 */
export function safeNext(next: string | null | undefined): string {
  if (!next || !next.startsWith("/") || next.startsWith("//") || next.includes("\\")) {
    return "/";
  }
  if (/^\/(login|register)(?:[/?#]|$)/.test(next)) return "/";
  return next;
}
