// REST calls for /api/v1/alerts (docs/api-alerts.md).
import { api } from "../api";
import type { Alert, AlertTriggerPage, CreateAlert, UpdateAlert } from "../api/types";

const base = "/api/v1/alerts";
const one = (id: string) => `${base}/${encodeURIComponent(id)}`;
const pageQuery = (before?: number, limit = 50) =>
  `?limit=${limit}${before !== undefined ? `&before=${before}` : ""}`;

export const listAlerts = async (): Promise<Alert[]> =>
  (await api.request<{ alerts: Alert[] }>("get", base)).alerts;
export const createAlert = (body: CreateAlert) => api.request<Alert>("post", base, body);
export const updateAlert = (id: string, body: UpdateAlert) =>
  api.request<Alert>("patch", one(id), body);
export const pauseAlert = (id: string) =>
  api.request<Alert>("post", `${one(id)}/pause`, {});
export const resumeAlert = (id: string) =>
  api.request<Alert>("post", `${one(id)}/resume`, {});
export const deleteAlert = (id: string) => api.request<void>("delete", one(id));
export const alertTriggers = (id: string, before?: number, limit?: number) =>
  api.request<AlertTriggerPage>("get", `${one(id)}/triggers${pageQuery(before, limit)}`);
export const alertLog = (before?: number, limit?: number) =>
  api.request<AlertTriggerPage>("get", `${base}/log${pageQuery(before, limit)}`);
