// The commit the current server reports in `GET /healthz`. Asked once per start
// and again after a change of server; there is no polling, and a failure is
// silent: the version then shows the web app's commit alone.
import { createSignal } from "solid-js";
import { apiBase } from "../api/server";
import { probeServer } from "../api/serverUrl";

const [answer, setAnswer] = createSignal<{ base: string; commit: string | null }>();
let asked: string | undefined;

/** Asks the current server unless it was the last one asked. Reads `apiBase()`. */
export async function askServerCommit(probe = probeServer): Promise<void> {
  const base = apiBase();
  if (base === asked) return;
  asked = base;
  const res = await probe(base, location.origin);
  // A slow answer of a server that is no longer the current one is dropped.
  if (base === asked) setAnswer({ base, commit: res.ok ? res.commit : null });
}

/** The current server's commit; null while unknown. Reactive. */
export const serverCommit = (): string | null => {
  const a = answer();
  return a?.base === apiBase() ? a.commit : null;
};
