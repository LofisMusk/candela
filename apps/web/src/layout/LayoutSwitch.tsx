import { Show } from "solid-js";
import DesktopShell from "./DesktopShell";
import MobileShell from "./MobileShell";
import { useIsMobile } from "./useIsMobile";

/** Chooses the shell by component, not by hiding things with CSS. */
export default function LayoutSwitch() {
  const isMobile = useIsMobile();
  document.title = "Candela";
  return (
    <Show when={isMobile()} fallback={<DesktopShell />}>
      <MobileShell />
    </Show>
  );
}
