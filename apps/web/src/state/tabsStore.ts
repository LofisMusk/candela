// The live tabs of this window (tabs.ts is what they are). workspaceSync.ts loads them with
// the session and shows the layout of the tab in front; the strip is layout/TabStrip.tsx.
import { createSignal } from "solid-js";
import { api } from "../api";
import type { DocumentSummary } from "../api/types";
import {
  ONE_TAB,
  TABS_KEY,
  followLayouts,
  initialTabs,
  parseTabs,
  serializeTabs,
  type StoredLayoutInfo,
  type Tabs,
} from "./tabs";

type Store = Pick<Storage, "getItem" | "setItem">;
const open = (get: () => Store): Store | undefined => {
  try {
    return get();
  } catch {
    return undefined;
  }
};
/** One per window (a browser tab, or a window of the desktop app). */
const session = open(() => globalThis.sessionStorage);
/** Shared by all windows: the tabs a new one starts with. */
const local = open(() => globalThis.localStorage);
const read = (s: Store | undefined, k: string) => {
  try {
    return s?.getItem(k) ?? null;
  } catch {
    return null;
  }
};
const write = (s: Store | undefined, k: string, v: string) => {
  try {
    s?.setItem(k, v);
  } catch {
    // Private mode or full storage: the tabs last as long as the page.
  }
};

const [tabs, setTabsSignal] = createSignal<Tabs>(ONE_TAB);
const [layouts, setLayouts] = createSignal<readonly StoredLayoutInfo[]>([]);
/** The tabs of this window. */
export { tabs };
/** The account's layouts as last listed, deleted ones included. */
export { layouts };
/** The layout document this window shows. */
export const activeLayout = () => tabs().active;

let key: string | undefined;

function persist(t: Tabs): void {
  if (!key) return;
  const raw = serializeTabs(t);
  write(session, key, raw);
  write(local, key, raw);
}

export function setTabs(next: Tabs): void {
  if (next === tabs()) return;
  setTabsSignal(next);
  persist(next);
}

/** The parameter a window opened for one layout carries (`?layout=<id>`), removed here. */
function takeLayoutParam(): string | null {
  try {
    const url = new URL(globalThis.location.href);
    const id = url.searchParams.get("layout");
    if (id === null) return null;
    url.searchParams.delete("layout");
    globalThis.history.replaceState(globalThis.history.state, "", url);
    return id;
  } catch {
    return null;
  }
}

/** The session started: `user` names the user and the server. */
export function loadTabs(user: string): void {
  key = `${TABS_KEY}.${user}`;
  const start = initialTabs({
    url: takeLayoutParam(),
    session: parseTabs(read(session, key)),
    last: parseTabs(read(local, key)),
  });
  setTabsSignal(start);
  persist(start);
  void refreshLayouts();
}

/** The session ended. */
export function forgetTabs(): void {
  key = undefined;
  clearTimeout(soon);
  setTabsSignal(ONE_TAB);
  setLayouts([]);
}

/** Reads the account's list again and follows it (names, deleted layouts). */
export async function refreshLayouts(): Promise<void> {
  const asked = key;
  try {
    const res = await api.request<{ layouts: DocumentSummary[] }>(
      "get",
      "/api/v1/layouts",
    );
    if (asked !== key) return;
    const list = res.layouts.map(({ id, name, deleted, version }) => ({
      id,
      name,
      deleted,
      version,
    }));
    setLayouts(list);
    setTabs(followLayouts(tabs(), list));
  } catch (err) {
    // The tabs keep the names they had; the next change or start tries again.
    console.warn("layouts: not listed", err);
  }
}

let soon: ReturnType<typeof setTimeout> | undefined;
/** A layout changed somewhere: its name may have, so the list is read after a pause. */
export function refreshLayoutsSoon(): void {
  clearTimeout(soon);
  soon = setTimeout(() => void refreshLayouts(), 1_000);
}
