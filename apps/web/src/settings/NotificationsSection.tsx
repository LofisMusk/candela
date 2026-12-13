// Settings → Notifications: ntfy topic, Web Push on this device, email, the
// account's devices and a test notification (docs/api-notifications.md).
import {
  createMemo,
  createSignal,
  For,
  onCleanup,
  onMount,
  Show,
  type JSX,
} from "solid-js";
import { isApiError, type NotificationSettings, type PushSubscriptionView } from "../api";
import type { ChannelReport } from "../api/types";
import { errorMessage } from "../auth/form";
import { currentUser } from "../auth/session";
import {
  deleteSubscription,
  getSettings,
  listSubscriptions,
  rotateTopic,
  sendTest,
  updateSettings,
} from "../notifications/api";
import {
  describeDevice,
  reportLine,
  reportTone,
  withChannel,
  type ChannelKey,
} from "../notifications/model";
import {
  currentSubscription,
  disablePush,
  enablePush,
  loadDevice,
  preparePush,
  pushCapability,
  PushError,
  readPushEnv,
  type PreparedPush,
} from "../notifications/push";
import { Confirm } from "../ui/Modal";
import { encodeQr, qrSvgPath } from "../ui/qr";
import { formatAgo, formatDate, upsertById, withoutId } from "./model";

export default function NotificationsSection(props: { touch: boolean }) {
  const [settings, setSettings] = createSignal<NotificationSettings | null>(null);
  const [devices, setDevices] = createSignal<PushSubscriptionView[]>([]);
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [channelError, setChannelError] = createSignal<string | null>(null);

  const load = async () => {
    setLoadError(null);
    try {
      const [s, d] = await Promise.all([getSettings(), listSubscriptions()]);
      setSettings(s);
      setDevices(d);
    } catch (err) {
      setLoadError(errorMessage(err));
    }
  };
  onMount(() => void load());

  /** Switches a channel at once and reverts if the server refuses. */
  const toggle = async (channel: ChannelKey, enabled: boolean) => {
    const before = settings();
    if (!before) return;
    setChannelError(null);
    setSettings(withChannel(before, channel, enabled));
    try {
      setSettings(await updateSettings({ [channel]: enabled }));
    } catch (err) {
      setSettings((s) => (s ? withChannel(s, channel, before[channel].enabled) : s));
      setChannelError(
        isApiError(err, "validation_failed") && channel === "email"
          ? "Verify your email address first."
          : errorMessage(err),
      );
    }
  };

  return (
    <Show
      when={settings()}
      fallback={
        <Show when={loadError()} fallback={<p class="st-note">Loading…</p>}>
          <p class="st-note st-error" role="alert">
            {loadError()}{" "}
            <button type="button" class="btn-link" onClick={() => void load()}>
              Retry
            </button>
          </p>
        </Show>
      }
    >
      {(s) => (
        <>
          <Show when={channelError()}>
            <p class="st-note st-error" role="alert">
              {channelError()}
            </p>
          </Show>
          <NtfyGroup
            settings={s()}
            touch={props.touch}
            onToggle={(v) => void toggle("ntfy", v)}
            onRotated={setSettings}
          />
          <WebPushGroup
            settings={s()}
            devices={devices()}
            touch={props.touch}
            onToggle={(v) => toggle("web_push", v)}
            onDevices={setDevices}
          />
          <section class="st-section" aria-labelledby="st-email">
            <h3 id="st-email">Email</h3>
            <div class="st-group">
              <SwitchRow
                label="Email me"
                hint={
                  s().email.available
                    ? `To ${s().email.address ?? "your address"}. Off by default; never used as a fallback.`
                    : "Verify your email address to get notifications by email."
                }
                checked={s().email.enabled}
                disabled={!s().email.available && !s().email.enabled}
                onChange={(v) => void toggle("email", v)}
              />
            </div>
          </section>
          <DevicesGroup
            settings={s()}
            devices={devices()}
            touch={props.touch}
            onToggleUnified={(v) => void toggle("unified_push", v)}
            onDevices={setDevices}
          />
          <TestGroup touch={props.touch} />
        </>
      )}
    </Show>
  );
}

function SwitchRow(props: {
  label: string;
  hint?: JSX.Element;
  checked: boolean;
  disabled?: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <div class="st-row">
      <span class="st-row-main">
        <span>{props.label}</span>
        <Show when={props.hint}>
          <span class="muted">{props.hint}</span>
        </Show>
      </span>
      <button
        type="button"
        role="switch"
        class="st-switch"
        aria-checked={props.checked}
        aria-label={props.label}
        disabled={props.disabled}
        onClick={() => props.onChange(!props.checked)}
      />
    </div>
  );
}

// ---------- ntfy ----------

function NtfyGroup(props: {
  settings: NotificationSettings;
  touch: boolean;
  onToggle: (v: boolean) => void;
  onRotated: (s: NotificationSettings) => void;
}) {
  const ntfy = () => props.settings.ntfy;
  const [copied, setCopied] = createSignal(false);
  const [confirm, setConfirm] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | undefined>();
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(copyTimer));

  const qr = createMemo(() => {
    const url = ntfy().subscribe_url;
    if (!url) return null;
    try {
      return qrSvgPath(encodeQr(url));
    } catch {
      return null;
    }
  });

  const copy = async () => {
    const url = ntfy().subscribe_url;
    if (!url) return;
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
      clearTimeout(copyTimer);
      copyTimer = setTimeout(() => setCopied(false), 2000);
    } catch {
      // Clipboard refused (permissions): the link is selectable text.
    }
  };

  const rotate = async () => {
    setBusy(true);
    setError(undefined);
    try {
      props.onRotated(await rotateTopic());
      setConfirm(false);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="st-section" aria-labelledby="st-ntfy">
      <h3 id="st-ntfy">ntfy</h3>
      <Show
        when={ntfy().available}
        fallback={
          <p class="st-note">
            This server has no ntfy server configured. Ask the operator to set
            CANDELA_NTFY_URL.
          </p>
        }
      >
        <div class="st-group">
          <SwitchRow
            label="Send to ntfy"
            hint="The ntfy app on iOS, Android and desktop. Works without Google services."
            checked={ntfy().enabled}
            onChange={props.onToggle}
          />
          <div class="st-row st-topic">
            <Show when={qr()}>
              {(q) => (
                <span class="st-qr" role="img" aria-label="QR code of the subscribe link">
                  <svg
                    viewBox={`0 0 ${q().viewBox} ${q().viewBox}`}
                    shape-rendering="crispEdges"
                  >
                    <path d={q().path} fill="#000" />
                  </svg>
                </span>
              )}
            </Show>
            <span class="st-topic-text">
              <span>
                Scan the code or open the link on your phone. In the ntfy app, subscribe
                to the topic on <b>{ntfy().server_url}</b>.
              </span>
              <span class="st-mono">{ntfy().subscribe_url}</span>
              <span class="st-row-actions">
                <button type="button" class="pd-btn" onClick={() => void copy()}>
                  {copied() ? "Copied" : "Copy link"}
                </button>
                <a
                  class="pd-btn st-btn-link"
                  href={ntfy().subscribe_url ?? undefined}
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  Open
                </a>
                <button type="button" class="pd-btn" onClick={() => setConfirm(true)}>
                  New topic
                </button>
              </span>
              <span class="muted">
                Keep the link private: anyone who has it can read your notifications.
              </span>
            </span>
          </div>
        </div>
      </Show>
      <Show when={confirm()}>
        <Confirm
          title="Generate a new topic"
          message={
            <p>
              The current topic stops getting notifications at once. Subscribe to the new
              one in the ntfy app afterwards.
            </p>
          }
          confirm="Generate"
          mode={props.touch ? "sheet" : "dialog"}
          busy={busy()}
          error={error()}
          onConfirm={() => void rotate()}
          onClose={() => setConfirm(false)}
        />
      </Show>
    </section>
  );
}

// ---------- Web Push on this device ----------

function WebPushGroup(props: {
  settings: NotificationSettings;
  devices: PushSubscriptionView[];
  touch: boolean;
  onToggle: (v: boolean) => Promise<void>;
  onDevices: (d: PushSubscriptionView[]) => void;
}) {
  const capability = pushCapability(readPushEnv());
  const blocked = () =>
    capability === "supported" && !on() && Notification.permission === "denied";
  const [prep, setPrep] = createSignal<PreparedPush | null>(null);
  const [prepError, setPrepError] = createSignal<string | null>(null);
  const [hasSub, setHasSub] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  /** This device is on when its subscription is registered for this user. */
  const thisDeviceId = () => {
    const rec = loadDevice();
    void props.devices; // re-read after changes
    return rec && hasSub() && rec.userId === currentUser()?.id ? rec.id : null;
  };
  const on = () => {
    const id = thisDeviceId();
    return id !== null && props.devices.some((d) => d.id === id);
  };

  const prepare = async () => {
    setPrepError(null);
    try {
      setPrep(await preparePush());
      setHasSub((await currentSubscription()) !== null);
    } catch (err) {
      setPrepError(err instanceof PushError ? err.message : errorMessage(err));
    }
  };
  onMount(() => {
    if (capability === "supported" && props.settings.web_push.available) void prepare();
  });

  const turnOn = async () => {
    const p = prep();
    const user = currentUser();
    if (!p || !user || busy()) return;
    setBusy(true);
    setError(null);
    try {
      // subscribe() first, while the click still counts as a user action.
      const view = await enablePush(p, user.id);
      setHasSub(true);
      props.onDevices(upsertById(props.devices, view));
      if (!props.settings.web_push.enabled) await props.onToggle(true);
    } catch (err) {
      setError(
        err instanceof PushError
          ? err.message
          : err instanceof Error && err.name === "NotAllowedError"
            ? "Notifications were not allowed."
            : errorMessage(err),
      );
    } finally {
      setBusy(false);
    }
  };

  const turnOff = async () => {
    const id = thisDeviceId();
    if (busy()) return;
    setBusy(true);
    setError(null);
    try {
      await disablePush();
      setHasSub(false);
      if (id) props.onDevices(withoutId(props.devices, id));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const deviceNote = (): string | null => {
    switch (capability) {
      case "insecure":
        return "Push needs the app to be opened over HTTPS.";
      case "ios-install":
        return "On iPhone and iPad (iOS 16.4 or later), push works in the Home Screen app: tap Share, then Add to Home Screen, and open Candela from there.";
      case "unsupported":
        return "This browser does not support push notifications. Use ntfy instead.";
      default:
        if (blocked())
          return "Notifications are blocked for this site. Allow them in the browser's site settings, then reload.";
        return prepError();
    }
  };

  return (
    <section class="st-section" aria-labelledby="st-webpush">
      <h3 id="st-webpush">Push notifications</h3>
      <Show
        when={props.settings.web_push.available}
        fallback={
          <p class="st-note">
            Push is not set up on this server (it needs VAPID keys). Use ntfy instead.
          </p>
        }
      >
        <div class="st-group">
          <SwitchRow
            label="Push to my devices"
            hint="Browsers and installed apps where push is on. Chrome on Android delivers through Google; without Google services, use ntfy."
            checked={props.settings.web_push.enabled}
            onChange={(v) => void props.onToggle(v)}
          />
          <div class="st-row">
            <span class="st-row-main">
              <span>This device</span>
              <span class="muted">
                {deviceNote() ??
                  (on()
                    ? "On: this browser gets notifications."
                    : "Off. Your browser will ask for permission.")}
              </span>
            </span>
            <Show
              when={
                !props.touch && capability === "supported" && !prepError() && !blocked()
              }
            >
              <button
                type="button"
                class="pd-btn"
                classList={{ primary: !on() }}
                disabled={busy() || (!on() && !prep())}
                onClick={() => void (on() ? turnOff() : turnOn())}
              >
                {busy() ? "Working" : on() ? "Turn off" : "Turn on"}
              </button>
            </Show>
          </div>
          <Show
            when={props.touch && capability === "supported" && !prepError() && !blocked()}
          >
            <button
              type="button"
              class="st-row st-link st-accent"
              disabled={busy() || (!on() && !prep())}
              onClick={() => void (on() ? turnOff() : turnOn())}
            >
              {busy()
                ? "Working"
                : on()
                  ? "Turn off on this device"
                  : "Turn on for this device"}
            </button>
          </Show>
        </div>
        <Show when={error()}>
          <p class="st-note st-error" role="alert">
            {error()}
          </p>
        </Show>
      </Show>
    </section>
  );
}

// ---------- devices ----------

function DevicesGroup(props: {
  settings: NotificationSettings;
  devices: PushSubscriptionView[];
  touch: boolean;
  onToggleUnified: (v: boolean) => void;
  onDevices: (d: PushSubscriptionView[]) => void;
}) {
  const [removing, setRemoving] = createSignal<PushSubscriptionView | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | undefined>();
  const now = Date.now();
  const mine = () => {
    const rec = loadDevice();
    return rec?.userId === currentUser()?.id ? rec?.id : undefined;
  };
  const hasUnified = () =>
    props.settings.unified_push.subscriptions > 0 ||
    props.devices.some((d) => d.kind === "unified_push");

  const remove = async () => {
    const d = removing();
    if (!d) return;
    setBusy(true);
    setError(undefined);
    try {
      if (d.id === mine()) await disablePush();
      else
        await deleteSubscription(d.id).catch((err: unknown) => {
          if (!isApiError(err, "not_found")) throw err;
        });
      props.onDevices(withoutId(props.devices, d.id));
      setRemoving(null);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="st-section" aria-labelledby="st-devices">
      <h3 id="st-devices">Devices</h3>
      <div class="st-group">
        <Show when={hasUnified()}>
          <SwitchRow
            label="UnifiedPush (Android app)"
            checked={props.settings.unified_push.enabled}
            onChange={props.onToggleUnified}
          />
        </Show>
        <Show when={props.devices.length === 0}>
          <div class="st-row muted">No devices get push notifications yet.</div>
        </Show>
        <For each={props.devices}>
          {(d) => {
            const info = describeDevice(d);
            return (
              <div class="st-row">
                <span class="st-row-main">
                  <span>
                    {info.title}
                    <Show when={d.id === mine()}>
                      <span class="muted"> · this device</span>
                    </Show>
                  </span>
                  <span class="muted">
                    {info.detail} · added {formatDate(d.created_at)} ·{" "}
                    {d.last_success_at
                      ? `last delivered ${formatAgo(d.last_success_at, now)}`
                      : "nothing delivered yet"}
                  </span>
                </span>
                <button
                  type="button"
                  class="pd-btn"
                  onClick={() => {
                    setError(undefined);
                    setRemoving(d);
                  }}
                >
                  Remove
                </button>
              </div>
            );
          }}
        </For>
      </div>
      <Show when={removing()}>
        {(d) => (
          <Confirm
            title="Remove device"
            message={
              <p>
                Stop push notifications to “{describeDevice(d()).title}”? It is added
                again when push is turned on there.
              </p>
            }
            confirm="Remove"
            danger
            mode={props.touch ? "sheet" : "dialog"}
            busy={busy()}
            error={error()}
            onConfirm={() => void remove()}
            onClose={() => setRemoving(null)}
          />
        )}
      </Show>
    </section>
  );
}

// ---------- test ----------

function TestGroup(props: { touch: boolean }) {
  const [busy, setBusy] = createSignal(false);
  const [report, setReport] = createSignal<ChannelReport[] | null>(null);
  const [error, setError] = createSignal<string | null>(null);

  const run = async () => {
    setBusy(true);
    setError(null);
    try {
      setReport(await sendTest());
    } catch (err) {
      setReport(null);
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section class="st-section" aria-labelledby="st-test">
      <h3 id="st-test">Test</h3>
      <div class="st-actions">
        <button
          type="button"
          class="pd-btn"
          classList={{ "st-wide": props.touch }}
          disabled={busy()}
          onClick={() => void run()}
        >
          {busy() ? "Sending" : "Send test notification"}
        </button>
      </div>
      <Show when={report()}>
        {(r) => (
          <ul class="st-report" aria-live="polite">
            <For each={r()}>
              {(line) => (
                <li
                  classList={{
                    "st-ok": reportTone(line) === "ok",
                    "st-error": reportTone(line) === "error",
                    muted: reportTone(line) === "muted",
                  }}
                >
                  {reportLine(line)}
                </li>
              )}
            </For>
          </ul>
        )}
      </Show>
      <Show when={error()}>
        <p class="st-note st-error" role="alert">
          {error()}
        </p>
      </Show>
    </section>
  );
}
