import { describe, expect, it } from "vitest";
import type { AlertTrigger } from "../api/types";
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
} from "./inbox";

const t = (id: number, alert = "a1"): AlertTrigger => ({
  id,
  alert_id: alert,
  fired_at: id * 1000,
  bar_time: 0,
  price: 1,
  message: `m${id}`,
  delivery: null,
});
const page = (ids: number[], next: number | null = null) => ({
  triggers: ids.map((id) => t(id)),
  next_before: next,
});
const ids = (list: AlertTrigger[]) => list.map((x) => x.id);

describe("unread", () => {
  it("starts at zero on a device seen for the first time", () => {
    const i = withLatest(emptyInbox(), page([9, 8]));
    expect(i.read).toBe(9);
    expect(unreadCount(i)).toBe(0);
  });

  it("counts from the first trigger when there was none before", () => {
    const i = withLatest(emptyInbox(), page([]));
    expect(i.read).toBe(0);
    expect(unreadCount(withLive(i, t(1)))).toBe(1);
  });

  it("counts what came while the app was closed", () => {
    expect(unreadCount(withLatest(emptyInbox(7), page([9, 8, 7])))).toBe(2);
  });

  it("counts a trigger that arrives before the list", () => {
    const live = withLive(emptyInbox(), t(9));
    expect(unreadCount(live)).toBe(1);
    expect(unreadCount(withLatest(live, page([9, 8])))).toBe(1);
  });

  it("counts a trigger once", () => {
    const i = withLive(withLatest(emptyInbox(8), page([9, 8])), t(9));
    expect(unreadCount(i)).toBe(1);
  });

  it("is cleared by reading and never comes back", () => {
    const i = markRead(withLatest(emptyInbox(5), page([9, 8])));
    expect(unreadCount(i)).toBe(0);
    // Another tab was slower.
    expect(markRead(i, 6)).toBe(i);
    expect(markRead(emptyInbox())).toEqual(emptyInbox());
  });

  it("drops the triggers of a deleted alert", () => {
    const i = withLive(withLatest(emptyInbox(0), page([1])), t(2, "a2"));
    expect(ids(withoutAlert(i, "a1").entries)).toEqual([2]);
    expect(unreadCount(withoutAlert(i, "a2"))).toBe(1);
  });
});

describe("pages", () => {
  it("adds older entries and remembers where they go on", () => {
    const i = withOlder(withLatest(emptyInbox(), page([9, 8], 8)), page([7, 6], 6));
    expect(ids(i.entries)).toEqual([9, 8, 7, 6]);
    expect(i.next).toBe(6);
  });

  it("keeps loaded older entries when a reload connects to them", () => {
    const i = withOlder(withLatest(emptyInbox(), page([9, 8], 8)), page([7, 6], 6));
    const r = withLatest(i, page([10, 9], 9));
    expect(ids(r.entries)).toEqual([10, 9, 8, 7, 6]);
    expect(r.next).toBe(6);
  });

  it("starts over when a reload leaves a gap", () => {
    const i = withOlder(withLatest(emptyInbox(), page([9, 8], 8)), page([7, 6], 6));
    const r = withLatest(i, page([30, 29], 29));
    expect(ids(r.entries)).toEqual([30, 29]);
    expect(r.next).toBe(29);
  });
});

it("stores the newest id read", () => {
  expect(parseRead(formatRead(42))).toBe(42);
  for (const bad of [null, "", "7", '{"version":2,"read":1}', '{"version":1,"read":"1"}'])
    expect(parseRead(bad)).toBeUndefined();
});
