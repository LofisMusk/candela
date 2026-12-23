import { useMatch, useSearchParams } from "@solidjs/router";
import { Show, createEffect, untrack, type ParentProps } from "solid-js";
import AlertsHost from "../alerts/AlertsHost";
import { showAlertsPanel } from "../alerts/store";
import { parseTimeframe } from "../market/format";
import { setSymbol, setTimeframe } from "../state/workspace";
import DesktopShell from "./DesktopShell";
import LayoutChoice from "./LayoutChoice";
import MobileShell from "./MobileShell";
import { useIsMobile } from "./useIsMobile";

/** Chooses the shell by component, not by hiding things with CSS. */
export default function LayoutSwitch(props: ParentProps) {
  const isMobile = useIsMobile();
  // While Settings cover the shell, keep focus and screen readers out of it.
  const covered = useMatch(() => "/settings/*");
  document.title = "Candela";
  // Notification links (docs/api-alerts.md): /?symbol=…&interval=…&alert=<id>.
  const [params, setParams] = useSearchParams();
  createEffect(() => {
    const sym = params.symbol;
    const interval = params.interval;
    const alertId = params.alert;
    if (!sym && !interval && !alertId) return;
    untrack(() => {
      if (typeof sym === "string" && /^[A-Z0-9_.-]+:[^\s]+$/i.test(sym)) setSymbol(sym);
      if (typeof interval === "string") {
        const tf = parseTimeframe(interval) ?? interval;
        if (/^\d*[SDWM]?$/.test(tf)) setTimeframe(tf);
      }
      if (typeof alertId === "string") showAlertsPanel(alertId);
    });
    setParams(
      { symbol: undefined, interval: undefined, alert: undefined },
      { replace: true },
    );
  });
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
      <AlertsHost sheet={isMobile()} />
      <LayoutChoice />
      {/* Child routes (Settings) draw over the shell. */}
      {props.children}
    </>
  );
}
