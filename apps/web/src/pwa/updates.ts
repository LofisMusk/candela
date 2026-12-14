// Service worker registration and the "New version available" flow.
//
// A new sw.js installs in the background and then waits. We show a prompt; on
// "Reload" we tell the waiting worker to take over and reload once it controls
// the page. Without a click nothing changes under a running session.
import { createSignal } from "solid-js";
import { APP_BASE, withBase } from "../basePath";

/** Just what we use of a ServiceWorker, so the flow can be tested with fakes. */
export interface WorkerLike extends EventTarget {
  readonly state: string;
  postMessage(message: unknown): void;
}

export interface RegistrationLike extends EventTarget {
  readonly waiting: WorkerLike | null;
  readonly installing: WorkerLike | null;
}

/**
 * Calls `onWaiting` whenever a new version is installed and waiting. Only when
 * the page is already controlled: the very first install is not an update.
 */
export function watchForUpdates(
  reg: RegistrationLike,
  hasController: () => boolean,
  onWaiting: (worker: WorkerLike) => void,
): void {
  if (reg.waiting && hasController()) onWaiting(reg.waiting);
  reg.addEventListener("updatefound", () => {
    const worker = reg.installing;
    if (!worker) return;
    worker.addEventListener("statechange", () => {
      if (worker.state === "installed" && hasController()) onWaiting(worker);
    });
  });
}

export const SKIP_WAITING = { type: "SKIP_WAITING" } as const;

const [waiting, setWaiting] = createSignal<WorkerLike | null>(null);
const [dismissed, setDismissed] = createSignal(false);

/** A new version is ready and the prompt was not dismissed. */
export const updateAvailable = () => waiting() !== null && !dismissed();

/** Hides the prompt for this page load; the update applies on the next launch. */
export const dismissUpdate = () => setDismissed(true);

/**
 * The worker that "Reload" should activate, read at click time. A worker we
 * were told about earlier may since have been replaced by a newer build (it
 * then turns `redundant` and ignores messages), so the registration's current
 * `waiting` wins. Null means there is nothing to activate: just reload.
 */
export function workerToActivate(
  reg: Pick<RegistrationLike, "waiting"> | null,
  known: WorkerLike | null,
): WorkerLike | null {
  const worker = reg?.waiting ?? known;
  return worker && worker.state === "installed" ? worker : null;
}

let registration: RegistrationLike | null = null;
let reloading = false;

export function applyUpdate(): void {
  reloading = true;
  const worker = workerToActivate(registration, waiting());
  if (!worker) {
    location.reload();
    return;
  }
  worker.postMessage(SKIP_WAITING);
  // Safety net: if the worker never takes over, reload anyway rather than leave
  // a button that does nothing.
  setTimeout(() => location.reload(), 3000);
}

const HOUR = 60 * 60 * 1000;

/** Production builds only: `pnpm dev` never runs a service worker. */
export function registerServiceWorker(): void {
  if (!("serviceWorker" in navigator)) return;
  const sw = navigator.serviceWorker;
  if (!import.meta.env.PROD) {
    // A worker left over from `pnpm preview` on the same origin would serve stale files.
    void sw.getRegistrations().then((regs) => regs.forEach((r) => void r.unregister()));
    return;
  }
  sw.addEventListener("controllerchange", () => {
    if (reloading) location.reload();
  });
  window.addEventListener("load", () => {
    // Under the app's base on GitHub Pages ("/candela/sw.js", scope "/candela/").
    sw.register(withBase("sw.js", APP_BASE), { scope: APP_BASE }).then(
      (reg) => {
        registration = reg;
        watchForUpdates(
          reg,
          () => sw.controller !== null,
          (w) => {
            setDismissed(false);
            setWaiting(w);
          },
        );
        // Installed apps stay open for days: look for a new version now and then.
        const check = () => void reg.update().catch(() => {});
        setInterval(check, HOUR);
        document.addEventListener("visibilitychange", () => {
          if (document.visibilityState === "visible") check();
        });
      },
      (err: unknown) => console.warn("service worker registration failed", err),
    );
  });
}
