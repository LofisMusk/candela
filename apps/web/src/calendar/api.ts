// REST calls for /api/v1/calendar (docs/api-calendar.md).
import { api } from "../api";
import type { Calendar } from "../api/types";
import { addDays, type Day } from "./model";

const get = (from: Day, to: Day, kinds: string) =>
  api.request<Calendar>(
    "get",
    `/api/v1/calendar?${new URLSearchParams({ from, to, kinds })}`,
  );

/**
 * Economic events of a week. The server filters by the date at the source, which
 * can be a day off in the user's timezone: one more day on each side.
 */
export const getEvents = (start: Day, speeches: boolean) =>
  get(addDays(start, -1), addDays(start, 7), speeches ? "macro,speeches" : "macro");

export const getEarnings = (start: Day) => get(start, addDays(start, 6), "earnings");
