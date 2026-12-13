// Page side of Web Push, mounted once inside the router:
// - a notification click in the service worker asks an open window to route to
//   the notification's URL (OPEN_URL);
// - the subscription is registered again on start and when the worker saw it
//   change (the worker has no session token to do it itself).
import { useNavigate } from "@solidjs/router";
import { createEffect, on, onCleanup, onMount } from "solid-js";
import { currentUser } from "../auth/session";
import { OPEN_URL, PUSH_SUBSCRIPTION_CHANGED } from "../sw/push";
import { syncPush } from "./push";

export default function PushBridge() {
  const navigate = useNavigate();
  const sync = () => {
    const u = currentUser();
    if (u) syncPush(u.id).catch(() => undefined);
  };

  onMount(() => {
    if (!("serviceWorker" in navigator)) return;
    const onMessage = (e: MessageEvent) => {
      const data = e.data as { type?: unknown; url?: unknown } | null;
      if (
        data?.type === OPEN_URL &&
        typeof data.url === "string" &&
        data.url.startsWith("/")
      )
        navigate(data.url);
      else if (data?.type === PUSH_SUBSCRIPTION_CHANGED) sync();
    };
    navigator.serviceWorker.addEventListener("message", onMessage);
    onCleanup(() => navigator.serviceWorker.removeEventListener("message", onMessage));
  });

  // Once per signed-in user (not on every token refresh).
  createEffect(
    on(
      () => currentUser()?.id,
      (id) => id && sync(),
    ),
  );
  return null;
}
