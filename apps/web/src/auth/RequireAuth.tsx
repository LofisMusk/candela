import { Navigate, useLocation } from "@solidjs/router";
import { Match, Switch, type ParentProps } from "solid-js";
import { resumeSession, sessionStatus } from "./session";
import "./auth.css";

/** Route guard: signed-out users go to /login?next=<where they were>. */
export default function RequireAuth(props: ParentProps) {
  const location = useLocation();
  const loginHref = () => {
    const here = location.pathname + location.search + location.hash;
    return here === "/" ? "/login" : `/login?next=${encodeURIComponent(here)}`;
  };
  return (
    <Switch>
      <Match when={sessionStatus() === "signed-in"}>{props.children}</Match>
      <Match when={sessionStatus() === "signed-out"}>
        <Navigate href={loginHref()} />
      </Match>
      <Match when={sessionStatus() === "unreachable"}>
        <div class="page-center" role="alert">
          <p class="muted">Cannot reach the server.</p>
          <button type="button" class="btn" onClick={() => void resumeSession()}>
            Retry
          </button>
        </div>
      </Match>
      <Match when={sessionStatus() === "loading"}>
        <div class="page-center muted" aria-busy="true">
          Loading
        </div>
      </Match>
    </Switch>
  );
}
