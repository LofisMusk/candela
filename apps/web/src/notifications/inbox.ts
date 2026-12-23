// The list behind the notifications panel: the user's recent alert triggers and which of
// them are new. Ids grow with every trigger, so "read" is one number: the newest id seen.
// The server does not keep it, so each device counts for itself. Pure and tested.
import { mergeTriggers, prependTrigger } from "../alerts/model";
import type { AlertTrigger, AlertTriggerPage } from "../api/types";

export interface Inbox {
  /** Newest first. */
  entries: AlertTrigger[];
  /** Newest id seen; `undefined` until this device has a starting point. */
  read?: number;
  /** Where older entries continue; `null`: nowhere. */
  next: number | null;
}

export const emptyInbox = (read?: number): Inbox => ({ entries: [], read, next: null });

export function parseRead(text: string | null): number | undefined {
  try {
    const v = JSON.parse(text ?? "null") as { version?: unknown; read?: unknown } | null;
    return v?.version === 1 && Number.isSafeInteger(v.read)
      ? (v.read as number)
      : undefined;
  } catch {
    return undefined;
  }
}

export const formatRead = (read: number): string => JSON.stringify({ version: 1, read });

/**
 * The newest page of the log. On a device seen for the first time everything in it
 * counts as read. Older entries loaded before stay only if the page connects to them.
 */
export function withLatest(inbox: Inbox, page: AlertTriggerPage): Inbox {
  const oldest = page.triggers[page.triggers.length - 1]?.id;
  const newest = page.triggers[0]?.id ?? 0;
  const have = inbox.entries;
  const connected =
    oldest !== undefined && have.some((t) => t.id === oldest) && have.at(-1)!.id < oldest;
  return {
    entries: connected
      ? mergeTriggers(
          page.triggers,
          have.filter((t) => t.id < oldest),
        )
      : page.triggers,
    read: inbox.read ?? newest,
    next: connected ? inbox.next : (page.next_before ?? null),
  };
}

export const withOlder = (inbox: Inbox, page: AlertTriggerPage): Inbox => ({
  ...inbox,
  entries: mergeTriggers(inbox.entries, page.triggers),
  next: page.next_before ?? null,
});

/** An alert fired while the app is open: new even before the list was loaded. */
export const withLive = (inbox: Inbox, trigger: AlertTrigger): Inbox => ({
  ...inbox,
  entries: prependTrigger(inbox.entries, trigger),
  read: inbox.read ?? trigger.id - 1,
});

/** The server deletes an alert's triggers with it. */
export const withoutAlert = (inbox: Inbox, alertId: string): Inbox => ({
  ...inbox,
  entries: inbox.entries.filter((t) => t.alert_id !== alertId),
});

/** Marks everything up to the newest entry, or up to `id`, as read; never goes back. */
export function markRead(inbox: Inbox, id = inbox.entries[0]?.id): Inbox {
  if (id === undefined || (inbox.read !== undefined && inbox.read >= id)) return inbox;
  return { ...inbox, read: id };
}

export const unreadCount = ({ entries, read }: Inbox): number =>
  read === undefined ? 0 : entries.filter((t) => t.id > read).length;
