import { createSignal, onCleanup } from "solid-js";

// Design rule (apps/web/AGENTS.md): mobile layout below 768 px, or on a coarse
// pointer below 1024 px. Tablets (>= 768 px) pick by width, so a coarse-pointer
// tablet at >= 1024 px gets the desktop layout.
const MOBILE_QUERY =
  "(max-width: 767.98px), (pointer: coarse) and (max-width: 1023.98px)";

export function useIsMobile() {
  const mql = window.matchMedia(MOBILE_QUERY);
  const [isMobile, setIsMobile] = createSignal(mql.matches);
  const onChange = (e: MediaQueryListEvent) => setIsMobile(e.matches);
  mql.addEventListener("change", onChange);
  onCleanup(() => mql.removeEventListener("change", onChange));
  return isMobile;
}
