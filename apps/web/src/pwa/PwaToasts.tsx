import { Show } from "solid-js";
import { sessionStatus } from "../auth/session";
import Icon from "../ui/Icon";
import { dismissIosHint, showIosHint } from "./install";
import { online } from "./network";
import { applyUpdate, dismissUpdate, updateAvailable } from "./updates";
import "./pwa.css";

/**
 * Small non-blocking notices at the bottom: offline, new version, and the
 * one-time iOS "Add to Home Screen" hint. On phones they sit above the tab bar.
 */
export default function PwaToasts() {
  return (
    <div class="pwa-toasts" aria-live="polite">
      <Show when={!online()}>
        <div class="pwa-toast" role="status">
          <Icon name="offline" />
          <span class="pwa-text">
            Offline. Live data resumes when you are back online.
          </span>
        </div>
      </Show>
      <Show when={updateAvailable()}>
        <div class="pwa-toast" role="status">
          <span class="pwa-text">New version available</span>
          <button type="button" class="pwa-action" onClick={applyUpdate}>
            Reload
          </button>
          <button
            type="button"
            class="pwa-close"
            aria-label="Later"
            title="Later"
            onClick={dismissUpdate}
          >
            <Icon name="close" />
          </button>
        </div>
      </Show>
      <Show when={showIosHint() && sessionStatus() === "signed-in"}>
        <div class="pwa-toast" role="note">
          <span class="pwa-text">
            Install Candela: tap <Icon name="share" size={16} class="pwa-inline" /> Share,
            then <b>Add to Home Screen</b>.
          </span>
          <button
            type="button"
            class="pwa-close"
            aria-label="Dismiss"
            title="Dismiss"
            onClick={dismissIosHint}
          >
            <Icon name="close" />
          </button>
        </div>
      </Show>
    </div>
  );
}
