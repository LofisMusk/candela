// Pure helpers for Settings → Notifications (tested in model.test.ts).
import type {
  ChannelReport,
  NotificationChannel,
  NotificationSettings,
  PushSubscriptionView,
} from "../api/types";

export const CHANNEL_LABELS: Record<NotificationChannel, string> = {
  ntfy: "ntfy",
  web_push: "Web Push",
  unified_push: "UnifiedPush",
  email: "Email",
};

const SKIP_TEXT: Record<string, string> = {
  disabled: "turned off",
  not_configured: "not set up on this server",
  no_target: "nowhere to send",
  rate_limited: "too many notifications, try again shortly",
};

/** One line per channel of a test report, e.g. "Web Push: sent to 2 devices". */
export function reportLine(r: ChannelReport): string {
  const label = CHANNEL_LABELS[r.channel] ?? r.channel;
  const targets = (n: number) =>
    r.channel === "web_push" || r.channel === "unified_push"
      ? `${n} device${n === 1 ? "" : "s"}`
      : r.channel === "email"
        ? "your address"
        : "your topic";
  switch (r.status) {
    case "skipped":
      return `${label}: skipped (${SKIP_TEXT[r.reason ?? ""] ?? r.reason ?? "skipped"})`;
    case "sent":
      return `${label}: sent to ${targets(r.delivered)}`;
    case "partial":
      return `${label}: sent to ${targets(r.delivered)}, ${r.failed} failed${
        r.removed ? ` (${r.removed} removed)` : ""
      }${r.error ? `: ${r.error}` : ""}`;
    case "failed":
      return `${label}: failed${r.removed ? ` (${r.removed} removed)` : ""}${
        r.error ? `: ${r.error}` : ""
      }`;
    default:
      return `${label}: ${String(r.status)}`;
  }
}

/** "sent" / "partial" / "failed" / "skipped" → tone for the line. */
export function reportTone(r: ChannelReport): "ok" | "error" | "muted" {
  if (r.status === "sent") return "ok";
  if (r.status === "skipped") return "muted";
  return "error";
}

/** Host of a push service origin, e.g. "fcm.googleapis.com". */
export function pushServiceHost(origin: string): string {
  try {
    return new URL(origin).host;
  } catch {
    return origin;
  }
}

/** Title and detail of a registered device. */
export function describeDevice(s: PushSubscriptionView): {
  title: string;
  detail: string;
} {
  const kind = s.kind === "unified_push" ? "UnifiedPush" : "Web Push";
  return {
    title: s.label?.trim() || kind,
    detail: `${kind} · ${pushServiceHost(s.push_service)}`,
  };
}

export type ChannelKey = keyof NotificationSettings;

/** Settings with one channel switched, for an optimistic update. */
export function withChannel(
  s: NotificationSettings,
  channel: ChannelKey,
  enabled: boolean,
): NotificationSettings {
  return { ...s, [channel]: { ...s[channel], enabled } };
}
