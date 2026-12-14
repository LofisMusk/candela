// Web Push on this device (docs/api-notifications.md#web-push-from-the-pwa).
//
// - Subscribing needs an explicit user action. Safari (and iOS home-screen
//   apps, 16.4+) only allows `pushManager.subscribe()` while the click is still
//   "active", so everything asynchronous (service worker, VAPID key, dropping a
//   subscription made with an old key) happens in `preparePush()` beforehand,
//   and `enablePush()` calls `subscribe()` first. `subscribe()` itself asks for
//   the notification permission.
// - The server's id of this device's subscription is kept in localStorage
//   (`candela.push.v1`) with the user it belongs to.
// - `syncPush()` re-registers on every start (idempotent on the server) and
//   after the service worker saw `pushsubscriptionchange`.
import { isApiError, type PushSubscriptionView, type SubscriptionInput } from "../api";
import { serverKey } from "../api/server";
import { fromBase64Url } from "../auth/webauthn";
import { deviceName } from "../auth/device";
import { isIos, isStandalone, readPlatform } from "../pwa/platform";
import { deleteSubscription, registerSubscription, vapidPublicKey } from "./api";

export const PUSH_STORAGE_KEY = "candela.push.v1";

export type PushCapability =
  /** Can subscribe. */
  | "supported"
  /** Not a secure context (plain http on a non-localhost address). */
  | "insecure"
  /** iOS Safari in a tab: push only works in the Home Screen app. */
  | "ios-install"
  /** No Push API (old browser, iOS before 16.4, some private modes). */
  | "unsupported";

export interface PushEnv {
  secure: boolean;
  hasServiceWorker: boolean;
  hasPushManager: boolean;
  hasNotification: boolean;
  ios: boolean;
  standalone: boolean;
}

export function pushCapability(env: PushEnv): PushCapability {
  if (!env.secure) return "insecure";
  if (env.ios && !env.standalone) return "ios-install";
  if (!env.hasServiceWorker || !env.hasPushManager || !env.hasNotification)
    return "unsupported";
  return "supported";
}

export function readPushEnv(): PushEnv {
  const p = readPlatform();
  return {
    secure: window.isSecureContext,
    hasServiceWorker: "serviceWorker" in navigator,
    hasPushManager: "PushManager" in window,
    hasNotification: "Notification" in window,
    ios: isIos(p),
    standalone: isStandalone(p),
  };
}

/** Whether a subscription was made with this VAPID public key (base64url). */
export function keysMatch(
  subscriptionKey: ArrayBuffer | null,
  publicKey: string,
): boolean {
  if (!subscriptionKey) return false;
  let expected: Uint8Array;
  try {
    expected = fromBase64Url(publicKey);
  } catch {
    return false;
  }
  const got = new Uint8Array(subscriptionKey);
  return got.length === expected.length && got.every((b, i) => b === expected[i]);
}

/** `PushSubscription.toJSON()` → the registration body. */
export function subscriptionInput(
  json: PushSubscriptionJSON,
  label: string,
): SubscriptionInput {
  const { endpoint, keys } = json;
  if (!endpoint || !keys?.p256dh || !keys.auth)
    throw new Error("The browser returned an incomplete push subscription");
  return {
    kind: "web_push",
    endpoint,
    keys: { p256dh: keys.p256dh, auth: keys.auth },
    label: label.slice(0, 100),
  };
}

// ---------- the stored device record ----------

export interface DeviceRecord {
  userId: string;
  /** The server's subscription id. */
  id: string;
}

interface KeyValue {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

const storage = (): KeyValue | null => {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
};

/** Per server: another server has other user and subscription ids. */
const deviceKey = () => serverKey(PUSH_STORAGE_KEY);

export function loadDevice(
  kv: KeyValue | null = storage(),
  key = deviceKey(),
): DeviceRecord | null {
  try {
    const raw: unknown = JSON.parse(kv?.getItem(key) ?? "null");
    if (
      raw &&
      typeof raw === "object" &&
      typeof (raw as DeviceRecord).userId === "string" &&
      typeof (raw as DeviceRecord).id === "string"
    )
      return { userId: (raw as DeviceRecord).userId, id: (raw as DeviceRecord).id };
  } catch {
    // Corrupt: treat as absent.
  }
  return null;
}

export function saveDevice(
  rec: DeviceRecord,
  kv: KeyValue | null = storage(),
  key = deviceKey(),
): void {
  kv?.setItem(key, JSON.stringify(rec));
}

export function clearDevice(kv: KeyValue | null = storage(), key = deviceKey()): void {
  kv?.removeItem(key);
}

// ---------- browser side ----------

/** A failure the UI explains instead of showing a raw error. */
export class PushError extends Error {
  constructor(
    readonly reason: "no-worker" | "denied" | "unavailable",
    message: string,
  ) {
    super(message);
    this.name = "PushError";
  }
}

async function registration(): Promise<ServiceWorkerRegistration> {
  const reg = await navigator.serviceWorker.getRegistration();
  if (!reg)
    throw new PushError(
      "no-worker",
      "Push needs the installed app's service worker, which only runs in production builds.",
    );
  // A freshly registered worker may still be installing.
  if (!reg.active) await navigator.serviceWorker.ready;
  return reg;
}

/** This browser's push subscription, if any. */
export async function currentSubscription(): Promise<PushSubscription | null> {
  if (!("serviceWorker" in navigator) || !("PushManager" in window)) return null;
  const reg = await navigator.serviceWorker.getRegistration();
  return (await reg?.pushManager.getSubscription()) ?? null;
}

export interface PreparedPush {
  reg: ServiceWorkerRegistration;
  publicKey: string;
}

/**
 * Everything `enablePush` needs before the click: the worker, the server's
 * VAPID key, and no subscription made with another key.
 */
export async function preparePush(): Promise<PreparedPush> {
  const reg = await registration();
  const { public_key: publicKey } = await vapidPublicKey();
  const existing = await reg.pushManager.getSubscription();
  if (existing && !keysMatch(existing.options.applicationServerKey, publicKey))
    await existing.unsubscribe();
  return { reg, publicKey };
}

/** Subscribes this device. Call straight from the click handler. */
export async function enablePush(
  prep: PreparedPush,
  userId: string,
): Promise<PushSubscriptionView> {
  let sub: PushSubscription;
  try {
    sub = await prep.reg.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: fromBase64Url(prep.publicKey),
    });
  } catch (err) {
    if (typeof Notification !== "undefined" && Notification.permission === "denied")
      throw new PushError(
        "denied",
        "Notifications are blocked for this site. Allow them in the browser's site settings.",
      );
    throw err;
  }
  return register(sub, userId);
}

async function register(sub: PushSubscription, userId: string) {
  const view = await registerSubscription(
    subscriptionInput(
      sub.toJSON(),
      deviceName(navigator.userAgent, navigator.platform, "Browser"),
    ),
  );
  saveDevice({ userId, id: view.id });
  return view;
}

/** Unsubscribes this device and removes it on the server. */
export async function disablePush(): Promise<void> {
  const sub = await currentSubscription();
  const rec = loadDevice();
  await sub?.unsubscribe();
  if (rec) {
    try {
      await deleteSubscription(rec.id);
    } catch (err) {
      if (!isApiError(err, "not_found")) throw err;
    }
  }
  clearDevice();
}

/**
 * On start (signed in): registers this device's subscription again, so the
 * server has current keys and label, and drops one made with an old VAPID key.
 * Never prompts; does nothing without a granted permission.
 */
export async function syncPush(userId: string): Promise<void> {
  if (pushCapability(readPushEnv()) !== "supported") return;
  if (Notification.permission !== "granted") return;
  const sub = await currentSubscription();
  if (!sub) {
    if (loadDevice()?.userId === userId) clearDevice();
    return;
  }
  const { public_key } = await vapidPublicKey();
  if (!keysMatch(sub.options.applicationServerKey, public_key)) {
    // The operator changed the VAPID keys: subscribe again (permission is granted).
    await sub.unsubscribe();
    const reg = await registration();
    const fresh = await reg.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: fromBase64Url(public_key),
    });
    await register(fresh, userId);
    return;
  }
  await register(sub, userId);
}

/**
 * Before signing out: stop pushes to this device for this account. Best effort
 * and bounded, so signing out never hangs on it.
 */
export async function forgetPushOnSignOut(): Promise<void> {
  if (!loadDevice()) return;
  await Promise.race([
    disablePush().catch(() => clearDevice()),
    new Promise((resolve) => setTimeout(resolve, 3000)),
  ]);
}
