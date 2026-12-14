import { Navigate, useLocation } from "@solidjs/router";
import { Match, Show, Switch, type ParentProps } from "solid-js";
import { APP_BASE, stripBase } from "../basePath";
import { online } from "../pwa/network";
import { resumeSession, sessionStatus } from "./session";
import "./auth.css";

/** Route guard: signed-out users go to /login?next=<where they were>. */
export default function RequireAuth(props: ParentProps) {
  const location = useLocation();
  const loginHref = () => {
    // location.pathname includes the base ("/candela/…"); navigate() adds it again.
    const here = stripBase(location.pathname, APP_BASE) + location.search + location.hash;
    return here === "/" ? "/login" : `/login?next=${encodeURIComponent(here)}`;
  };
  return (
    <Switch>
      <Match when={sessionStatus() === "signed-in"}>{props.children}</Match>
      <Match when={sessionStatus() === "signed-out"}>
        <Navigate href={loginHref()} />
      </Match>
      <Match when={sessionStatus() === "unreachable"}>
        <div class="page-center offline-state" role="alert">
          <Show
            when={online()}
            fallback={
              <>
                <b>You are offline</b>
                <p class="muted">
                  Candela needs a connection to sign in and load market data. It
                  reconnects by itself when you are back online.
                </p>
              </>
            }
          >
            <b>Cannot reach the server</b>
            <p class="muted">Check the connection or try again in a moment.</p>
          </Show>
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
