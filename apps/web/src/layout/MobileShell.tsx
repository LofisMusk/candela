import { For, Show, createSignal } from "solid-js";
import { auth } from "../api";
import { currentUser } from "../auth/session";
import "./MobileShell.css";

const TABS = ["Watchlist", "Chart", "Trade", "Alerts", "More"] as const;
type Tab = (typeof TABS)[number];

/** Content area + bottom tab bar from docs/design.md "Mobile layout". */
export default function MobileShell() {
  const [tab, setTab] = createSignal<Tab>("Chart");
  return (
    <div class="mobile-shell">
      <main class="ms-content" aria-label={tab()}>
        <Show when={tab() === "More"} fallback={<span class="muted">{tab()}</span>}>
          <div class="ms-account">
            <span class="muted">Signed in as {currentUser()?.username}</span>
            <button type="button" onClick={() => void auth.logout()}>
              Sign out
            </button>
          </div>
        </Show>
      </main>
      <nav class="ms-tabs" aria-label="Main">
        <For each={TABS}>
          {(t) => (
            <button
              type="button"
              classList={{ active: tab() === t }}
              aria-current={tab() === t ? "page" : undefined}
              onClick={() => setTab(t)}
            >
              {t}
            </button>
          )}
        </For>
      </nav>
    </div>
  );
}
