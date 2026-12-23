// When the app may change under the user's hands: changes made elsewhere wait while the user
// drags something, has a menu or a dialog open, or has just used the page.
const OPEN =
  '[role="dialog"], [role="menu"], [role="listbox"], .wl-drag.active, .wl-section-input';
const INPUT = ["pointerdown", "pointermove", "wheel", "keydown"] as const;
const POLL_MS = 300;

let pressed = false;
let lastInput = -Infinity;

if (typeof document !== "undefined" && typeof document.addEventListener === "function") {
  const options = { capture: true, passive: true };
  for (const type of INPUT)
    document.addEventListener(type, () => (lastInput = performance.now()), options);
  document.addEventListener("pointerdown", () => (pressed = true), options);
  for (const type of ["pointerup", "pointercancel"])
    document.addEventListener(type, () => (pressed = false), options);
  window.addEventListener("blur", () => (pressed = false));
}

/** Whether the user is in the middle of something, or used the page within `quietMs`. */
export function pageBusy(quietMs: number): boolean {
  if (pressed || document.querySelector(OPEN)) return true;
  return (
    document.visibilityState === "visible" && performance.now() - lastInput < quietMs
  );
}

/** Resolves once `busy` says no; at once if it does so now. */
export async function whenIdle(busy: () => boolean): Promise<void> {
  while (busy()) await new Promise((done) => setTimeout(done, POLL_MS));
}
