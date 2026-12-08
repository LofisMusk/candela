import { For, createSignal } from "solid-js";
import "./MobileShell.css";

const TABS = ["Watchlist", "Chart", "Trade", "Alerts", "More"] as const;
type Tab = (typeof TABS)[number];

/** Content area + bottom tab bar from docs/design.md "Mobile layout". */
export default function MobileShell() {
  const [tab, setTab] = createSignal<Tab>("Chart");
  return (
    <div class="mobile-shell">
      <main class="ms-content" aria-label={tab()}>
        <span class="muted">{tab()}</span>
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
