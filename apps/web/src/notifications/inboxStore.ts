// The signed-in user's notifications: the alert log (GET /alerts/log), kept current by
// the WebSocket's alert notices, and what this device has read of it.
import { createEffect, createRoot, createSignal, on, onCleanup } from "solid-js";
import { alertLog } from "../alerts/api";
import type { AlertsMessage } from "../alerts/model";
import { errorText } from "../api";
import type { AlertTrigger } from "../api/types";
import { serverKey } from "../api/server";
import { currentUser } from "../auth/session";
import { marketStream } from "../market/stream";
import {
  emptyInbox,
  formatRead,
  markRead,
  parseRead,
  unreadCount,
  withLatest,
  withLive,
  withOlder,
  withoutAlert,
  type Inbox,
} from "./inbox";

const PAGE = 30;
const readKey = (userId: string) => serverKey(`candela.notifications.v1.${userId}`);

const [inbox, setInbox] = createSignal<Inbox>(emptyInbox());
const [status, setStatus] = createSignal<"idle" | "loading" | "ready">("idle");
const [error, setError] = createSignal<string>();
export { inbox, error as inboxError, status as inboxStatus };

export const unread = (): number => unreadCount(inbox());

let userId: string | undefined;
/** Requests of an earlier user or an older reload are ignored. */
let loads = 0;
let lastLoad = 0;
/** Fired while a page was on its way, which may not have them yet. */
let arrived: AlertTrigger[] = [];

/** Changes the inbox and stores what counts as read. */
function update(fn: (i: Inbox) => Inbox): void {
  const before = inbox().read;
  const next = setInbox(fn);
  if (!userId || next.read === undefined || next.read === before) return;
  try {
    localStorage.setItem(readKey(userId), formatRead(next.read));
  } catch {
    // Private mode or full storage: read for this visit only.
  }
}

async function load(before?: number): Promise<void> {
  const n = ++loads;
  if (before === undefined) lastLoad = Date.now();
  arrived = [];
  setStatus("loading");
  setError(undefined);
  try {
    const page = await alertLog(before, PAGE);
    if (n !== loads) return;
    update((i) =>
      before === undefined
        ? arrived.reduce(withLive, withLatest(i, page))
        : withOlder(i, page),
    );
  } catch (err) {
    if (n === loads) setError(errorText(err));
  } finally {
    if (n === loads) setStatus("ready");
  }
}

export const reloadInbox = (): Promise<void> => load();
export function loadOlder(): void {
  const { next } = inbox();
  if (next !== null) void load(next);
}

/** The panel is open and shows the newest entries. */
export const readAll = (): void => update((i) => markRead(i));

function onMessage(msg: AlertsMessage): void {
  if (msg.type === "alert_triggered") {
    arrived.push(msg.trigger);
    update((i) => withLive(i, msg.trigger));
  } else if (msg.type === "alert_deleted") update((i) => withoutAlert(i, msg.alert_id));
  else if (msg.type === "alerts_lagged") void load();
  // After a reconnect; the first one follows the initial load.
  else if (msg.type === "alerts_subscribed" && Date.now() - lastLoad > 2000) void load();
}

createRoot(() =>
  createEffect(
    on(
      () => currentUser()?.id,
      (id) => {
        userId = id;
        loads++;
        setStatus("idle");
        setError(undefined);
        let read: number | undefined;
        try {
          read = id ? parseRead(localStorage.getItem(readKey(id))) : undefined;
        } catch {
          // Blocked storage: starts fresh.
        }
        setInbox(emptyInbox(read));
        if (!id) return;
        void load();
        onCleanup(marketStream.subscribeAlerts(onMessage));
      },
    ),
  ),
);

// Read in another tab.
globalThis.addEventListener?.("storage", (e: StorageEvent) => {
  if (!userId || e.key !== readKey(userId)) return;
  const read = parseRead(e.newValue);
  if (read !== undefined) setInbox((i) => markRead(i, read));
});
