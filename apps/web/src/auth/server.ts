// Choosing the server on the sign-in screens (see api/server.ts for storage).
import { api, ApiError } from "../api";
import { apiBase, setApiBase } from "../api/server";
import { normalizeServerUrl, probeServer } from "../api/serverUrl";
import { marketStream } from "../market/stream";
import { signOut } from "./signOut";

const pageOrigin = () => location.origin;

/** Servers that answered `/healthz` in this tab (no second probe before sign-in). */
const reachable = new Set<string>();

/**
 * Validates `input`, checks the server answers like Candela, then makes it the
 * server of this device. A session on the previous server is signed out first
 * (push unsubscribed, refresh token revoked), and the WebSocket is closed. Data
 * kept per server (drawings cache, push record, selected paper account) stays
 * under the old server's keys, so switching back finds it again.
 * Resolves to an error message, or null on success.
 */
export async function switchServer(input: string): Promise<string | null> {
  const n = normalizeServerUrl(input);
  if (!n.ok) return n.error;
  if (n.url === apiBase()) return null;
  const probe = await probeServer(n.url, pageOrigin());
  if (!probe.ok) return probe.error;
  reachable.add(n.url);
  if (api.hasStoredSession()) await signOut().catch(() => api.clearSession());
  marketStream.reset();
  setApiBase(n.url);
  return null;
}

/**
 * Before signing in or registering: a clear message when the current server
 * cannot be reached (instead of the generic network error). Null when fine.
 */
export async function checkCurrentServer(): Promise<string | null> {
  const base = apiBase();
  if (reachable.has(base)) return null;
  const probe = await probeServer(base, pageOrigin());
  if (!probe.ok) return probe.error;
  reachable.add(base);
  return null;
}

/** `checkCurrentServer` for form actions: throws the message as an `ApiError`. */
export async function assertServerReachable(): Promise<void> {
  const problem = await checkCurrentServer();
  if (problem) throw new ApiError(0, "server_unreachable", problem);
}
