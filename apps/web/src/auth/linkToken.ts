import { tokenFromHash } from "./validate";

/**
 * Reads the token from an emailed link (`/verify-email#token=…`) and removes the
 * fragment from the address bar and history, so it is not left behind.
 */
export function takeLinkToken(): string | null {
  const token = tokenFromHash(window.location.hash);
  if (window.location.hash) {
    history.replaceState(
      history.state,
      "",
      window.location.pathname + window.location.search,
    );
  }
  return token;
}
