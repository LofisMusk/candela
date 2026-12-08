import { A } from "@solidjs/router";
import "./DesktopShell.css";

/** Empty regions from docs/design.md "Desktop and web layout". */
export default function DesktopShell() {
  return (
    <div class="desktop-shell">
      <header class="ds-top" aria-label="Top toolbar">
        <span class="ds-brand">Candela</span>
        <span class="muted">Top toolbar</span>
        <A class="ds-login" href="/login">
          Sign in
        </A>
      </header>
      <nav class="ds-left" aria-label="Drawing tools">
        <span class="muted vertical">Tools</span>
      </nav>
      <main class="ds-chart" aria-label="Chart">
        <span class="muted">Chart area</span>
      </main>
      <nav class="ds-rail" aria-label="Right panel switcher" />
      <aside class="ds-panel" aria-label="Right panel">
        <span class="muted">Right panel</span>
      </aside>
      <section class="ds-bottom" aria-label="Bottom panel">
        <span class="muted">Bottom panel</span>
      </section>
    </div>
  );
}
