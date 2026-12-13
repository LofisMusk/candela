// REST calls for /api/v1/notifications (docs/api-notifications.md).
import { api } from "../api";
import type {
  ChannelReport,
  NotificationSettings,
  NotificationSettingsUpdate,
  PushSubscriptionView,
  SubscriptionInput,
} from "../api/types";

export const getSettings = () => api.get("/api/v1/notifications/settings");

export const updateSettings = (patch: NotificationSettingsUpdate) =>
  api.patch("/api/v1/notifications/settings", patch);

export const rotateTopic = (): Promise<NotificationSettings> =>
  api.post("/api/v1/notifications/ntfy/topic", undefined);

/** Needs no session, but sending the token does no harm. */
export const vapidPublicKey = () =>
  api.get("/api/v1/notifications/vapid-public-key", { auth: false });

export const listSubscriptions = async (): Promise<PushSubscriptionView[]> =>
  (await api.get("/api/v1/notifications/subscriptions")).subscriptions;

export const registerSubscription = (input: SubscriptionInput) =>
  api.post("/api/v1/notifications/subscriptions", input);

export const deleteSubscription = (id: string) =>
  api.request<void>(
    "delete",
    `/api/v1/notifications/subscriptions/${encodeURIComponent(id)}`,
  );

export const sendTest = async (): Promise<ChannelReport[]> =>
  (
    await api.request<{ channels: ChannelReport[] }>(
      "post",
      "/api/v1/notifications/test",
      {},
    )
  ).channels;
