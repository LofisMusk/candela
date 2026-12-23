// Settings (route /settings/:section). It renders inside the shell's route, so
// the chart stays mounted underneath and closing returns to it unchanged (and,
// on phones, to the More tab).
// - Desktop: a page over the whole window with a section list on the left.
// - Phones: a grouped list of sections; each opens as its own screen.
import { A, useLocation, useNavigate, useParams } from "@solidjs/router";
import {
  createEffect,
  For,
  lazy,
  Match,
  onCleanup,
  onMount,
  Show,
  Switch,
} from "solid-js";
import { useIsMobile } from "../layout/useIsMobile";
import Icon from "../ui/Icon";
import VersionLabel from "../version/VersionLabel";
import AccountSection from "./AccountSection";
import { SECTIONS, sectionId, type SectionId } from "./model";
import SecuritySection from "./SecuritySection";
import "./settings.css";

const NotificationsSection = lazy(() => import("./NotificationsSection"));
const ProvidersSection = lazy(() => import("./ProvidersSection"));
const ImportSection = lazy(() => import("../import/ImportSection"));

export default function Settings() {
  const params = useParams<{ section?: string }>();
  const location = useLocation<{ inApp?: boolean } | undefined>();
  const navigate = useNavigate();
  const isMobile = useIsMobile();
  const section = () => sectionId(params.section);
  const label = (id: SectionId | undefined) => SECTIONS.find((s) => s.id === id)?.label;
  const close = () => navigate("/");

  createEffect(() => {
    document.title = `${label(section()) ?? "Settings"} · Candela`;
  });
  onCleanup(() => {
    document.title = "Candela";
  });

  onMount(() => {
    // Dialogs inside handle Escape first (capture phase) and stop it there.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || isMobile()) return;
      const t = e.target as HTMLElement | null;
      if (t?.closest("input, textarea, select")) return;
      close();
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => window.removeEventListener("keydown", onKey));
  });

  const body = (id: SectionId) => (
    <Switch>
      <Match when={id === "account"}>
        <AccountSection touch={isMobile()} />
      </Match>
      <Match when={id === "security"}>
        <SecuritySection touch={isMobile()} />
      </Match>
      <Match when={id === "notifications"}>
        <NotificationsSection touch={isMobile()} />
      </Match>
      <Match when={id === "providers"}>
        <ProvidersSection touch={isMobile()} />
      </Match>
      <Match when={id === "import"}>
        <ImportSection touch={isMobile()} />
      </Match>
    </Switch>
  );

  return (
    <Show
      when={isMobile()}
      fallback={
        <div class="st-page st-desktop">
          <header class="st-top">
            <button type="button" class="st-back" onClick={close}>
              <Icon name="back" size={16} />
              Chart
            </button>
            <h1>Settings</h1>
          </header>
          <div class="st-body">
            <nav class="st-nav" aria-label="Settings sections">
              <For each={SECTIONS}>
                {(s) => (
                  <A
                    href={`/settings/${s.id}`}
                    classList={{ active: (section() ?? "account") === s.id }}
                    aria-current={(section() ?? "account") === s.id ? "page" : undefined}
                  >
                    {s.label}
                  </A>
                )}
              </For>
            </nav>
            <main class="st-content">
              <h2>{label(section() ?? "account")}</h2>
              {body(section() ?? "account")}
            </main>
          </div>
        </div>
      }
    >
      <div class="st-page st-mobile">
        <header class="st-top">
          <button
            type="button"
            class="st-back"
            aria-label="Back"
            onClick={() => {
              // Opened from inside the app (More, or the list): go back there.
              // A deep link has no such entry: go to the parent instead.
              if (location.state?.inApp) navigate(-1);
              else if (section()) navigate("/settings");
              else close();
            }}
          >
            <Icon name="back" size={22} />
          </button>
          <h1>{label(section()) ?? "Settings"}</h1>
        </header>
        <main class="st-content">
          <Show
            when={section()}
            fallback={
              <>
                <div class="st-group">
                  <For each={SECTIONS}>
                    {(s) => (
                      <A
                        href={`/settings/${s.id}`}
                        state={{ inApp: true }}
                        class="st-row st-link"
                      >
                        <span class="st-row-main">
                          <span>{s.label}</span>
                          <span class="muted">{s.hint}</span>
                        </span>
                        <Icon name="next" />
                      </A>
                    )}
                  </For>
                </div>
                <p class="st-version">
                  Version <VersionLabel />
                </p>
              </>
            }
          >
            {(id) => body(id())}
          </Show>
        </main>
      </div>
    </Show>
  );
}
