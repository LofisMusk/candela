// PWA wiring: service worker and updates, install prompt, theme colour.
import { initInstall } from "./install";
import { syncThemeColor } from "./themeColor";
import { registerServiceWorker } from "./updates";

export { default as PwaToasts } from "./PwaToasts";
export { canInstall, iosCanAddToHomeScreen, promptInstall } from "./install";
export { online } from "./network";

/** Call once before the first render. */
export function initPwa(): void {
  initInstall();
  syncThemeColor();
  registerServiceWorker();
}
