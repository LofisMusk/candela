// App-wide session state on top of the API client.
import { createSignal } from "solid-js";
import { api, isApiError, type User } from "../api";
import { REFRESH_TOKEN_KEY } from "../api/client";

/**
 * - `loading`: resuming a stored session at startup.
 * - `unreachable`: a stored session exists but the server could not confirm it
 *   (offline, rate limited, 5xx). Not signed out: retrying may succeed.
 */
export type SessionStatus = "loading" | "signed-in" | "signed-out" | "unreachable";

const [user, setUser] = createSignal<User | null>(null);
const [status, setStatus] = createSignal<SessionStatus>("loading");

export { status as sessionStatus, user as currentUser };

api.onSession((u) => {
  setUser(u);
  setStatus(u ? "signed-in" : "signed-out");
});

let started = false;

/** Resumes a stored session and follows sign-in/sign-out in other tabs. Idempotent. */
export function startSession(): void {
  if (started) return;
  started = true;
  // Opened offline (e.g. the installed app): try again once the network is back.
  window.addEventListener("online", () => {
    if (status() === "unreachable") void resumeSession();
  });
  window.addEventListener("storage", (e) => {
    // key === null: storage was cleared entirely.
    if (e.key !== REFRESH_TOKEN_KEY && e.key !== null) return;
    if (e.newValue === null) {
      if (status() !== "signed-out") api.dropAccessToken();
    } else if (status() === "signed-out" || status() === "unreachable") {
      // Signed in elsewhere; rotations while signed in are none of our business.
      void resumeSession();
    }
  });
  void resumeSession();
}

/** Tries to turn the stored refresh token into a session. */
export async function resumeSession(): Promise<void> {
  if (!api.hasStoredSession()) {
    setStatus("signed-out");
    return;
  }
  setStatus("loading");
  try {
    // Success and rejection both arrive through onSession.
    await api.refresh();
  } catch (err) {
    setStatus(isApiError(err) ? "unreachable" : "signed-out");
  }
}
