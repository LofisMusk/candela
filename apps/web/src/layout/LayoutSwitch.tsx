import { useMatch } from "@solidjs/router";
import { Show, type ParentProps } from "solid-js";
import DesktopShell from "./DesktopShell";
import MobileShell from "./MobileShell";
import { useIsMobile } from "./useIsMobile";

/** Chooses the shell by component, not by hiding things with CSS. */
export default function LayoutSwitch(props: ParentProps) {
  const isMobile = useIsMobile();
  // While Settings cover the shell, keep focus and screen readers out of it.
  const covered = useMatch(() => "/settings/*");
  document.title = "Candela";
  return (
    <>
      <div
        class="ls-shell"
        inert={Boolean(covered())}
        aria-hidden={covered() ? "true" : undefined}
      >
        <Show when={isMobile()} fallback={<DesktopShell />}>
          <MobileShell />
        </Show>
      </div>
      {/* Child routes (Settings) draw over the shell. */}
      {props.children}
    </>
  );
}
