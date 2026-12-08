// "Install app": Chrome/Edge (Android and desktop) fire `beforeinstallprompt`,
// which we keep and replay from the account menu / More. iOS has no such event,
// so it gets a one-time "Add to Home Screen" hint instead.
import { createSignal } from "solid-js";
import { readPlatform, shouldShowIosHint, isIosSafari, isStandalone } from "./platform";

interface BeforeInstallPromptEvent extends Event {
  prompt(): Promise<void>;
  readonly userChoice: Promise<{ outcome: "accepted" | "dismissed" }>;
}

export const IOS_HINT_KEY = "candela.ios-install-hint.dismissed";

const [deferred, setDeferred] = createSignal<BeforeInstallPromptEvent | null>(null);
const [iosHint, setIosHint] = createSignal(false);
const [iosManual, setIosManual] = createSignal(false);

/** The browser offers installation right now. */
export const canInstall = () => deferred() !== null;
/** Show the one-time iOS hint. */
export const showIosHint = iosHint;
/** iOS Safari outside the installed app: More shows the manual steps. */
export const iosCanAddToHomeScreen = iosManual;

function readDismissed(): boolean {
  try {
    return localStorage.getItem(IOS_HINT_KEY) === "1";
  } catch {
    return false;
  }
}

let started = false;

/** Call before the first render: Chrome fires the event early. */
export function initInstall(): void {
  if (started) return;
  started = true;
  window.addEventListener("beforeinstallprompt", (e) => {
    // Keep Chrome's own mini-infobar away; we offer it in our menus.
    e.preventDefault();
    setDeferred(e as BeforeInstallPromptEvent);
  });
  window.addEventListener("appinstalled", () => setDeferred(null));
  const p = readPlatform();
  setIosManual(isIosSafari(p) && !isStandalone(p));
  setIosHint(shouldShowIosHint(p, readDismissed()));
}

export async function promptInstall(): Promise<void> {
  const e = deferred();
  if (!e) return;
  // The event can be used once.
  setDeferred(null);
  await e.prompt();
  await e.userChoice;
}

export function dismissIosHint(): void {
  setIosHint(false);
  try {
    localStorage.setItem(IOS_HINT_KEY, "1");
  } catch {
    // Private mode: it comes back next time, which is acceptable.
  }
}
