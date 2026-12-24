// The user's watchlist and layout on the server: started and stopped with the session.
// What is stored is in watchlistDoc.ts and layoutDoc.ts, how it is kept in step in sync/.
// Contract: docs/api-workspace.md.
import { batch, createEffect, createRoot, createSignal, on } from "solid-js";
import { api, isApiError } from "../api";
import { webLock } from "../api/client";
import { serverKey } from "../api/server";
import type { StoredLayout, StoredWatchlist } from "../api/types";
import { currentUser } from "../auth/session";
import { replay } from "../chart/replay";
import { drawingProgress, textEditId } from "../drawings/store";
import { marketStream } from "../market/stream";
import { newId } from "../pine/storage";
import { restoreIndicators, trackedChartIndicators } from "../pine/store";
import type { DocHttp, DocProblem } from "../sync/docSync";
import { pageBusy, whenIdle } from "../sync/idle";
import {
  cacheKey,
  serializeEntry,
  startSynced,
  type Synced,
  type SyncedDeps,
  type SyncedState,
} from "../sync/synced";
import { jsonEqual } from "./json";
import {
  DEFAULT_CONTENT,
  isBareLayout,
  layoutReadable,
  readLayout,
  writeLayout,
  type LayoutContent,
} from "./layoutDoc";
import { DEFAULT_LAYOUT_ID } from "./tabs";
import { activeLayout, forgetTabs, loadTabs, refreshLayoutsSoon } from "./tabsStore";
import type { WatchItem } from "./watchlist";
import {
  DEFAULT_WATCHLIST,
  joinWatchlists,
  readWatchlist,
  writeWatchlist,
} from "./watchlistDoc";
import { chartList, setWatchlist, watchlist } from "./workspace";

type Name = "watchlist" | "layout";
/** The watchlist every app shows; the layout is the one of the tab in front (tabsStore.ts). */
const SHOWN = "default";
/** A chart does not change until its user has left it alone for this long. */
const LAYOUT_QUIET_MS = 3_000;
const WATCHLIST_QUIET_MS = 500;

const storage = (() => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
})();

const [problems, setProblems] = createSignal<Partial<Record<Name, DocProblem>>>({});

/** Why the layout or the watchlist is not synced right now, for the status line. */
export function workspaceSyncProblem(): string | undefined {
  const { layout, watchlist: list } = problems();
  if (layout) return `Layout not synced: ${layout.message}`;
  return list && `Watchlist not synced: ${list.message}`;
}

// ---- HTTP ----

const PATHS = { watchlist: "/api/v1/watchlists", layout: "/api/v1/layouts" } as const;
const contentOf = (body: StoredWatchlist | StoredLayout) =>
  ("items" in body ? body.items : body.layout) as unknown;

function docHttp(name: Name, id: string): DocHttp {
  const path = `${PATHS[name]}/${id}`;
  return {
    async get(ifNoneMatch) {
      try {
        const res = await api.exchange<StoredWatchlist | StoredLayout>(
          "get",
          path,
          undefined,
          ifNoneMatch === undefined
            ? {}
            : { headers: { "If-None-Match": `"${ifNoneMatch}"` } },
        );
        if (res.status === 304) return "same";
        if (!res.body) throw new Error("empty response");
        return { version: res.body.version, content: contentOf(res.body) };
      } catch (err) {
        if (isApiError(err, "not_found")) return undefined;
        throw err;
      }
    },
    async put(content, ifMatch) {
      const res = await api.exchange<StoredWatchlist | StoredLayout>(
        "put",
        path,
        name === "watchlist" ? { items: content } : { layout: content },
        { headers: { "If-Match": `"${ifMatch}"` } },
      );
      if (!res.body) throw new Error("empty response");
      return { version: res.body.version, content: contentOf(res.body) };
    },
  };
}

/** Keeps a layout that is not shown, under a name of its own. */
async function keepLayout(layout: LayoutContent, name: string): Promise<void> {
  await api.exchange(
    "put",
    `${PATHS.layout}/saved-${newId()}`,
    { name, layout: writeLayout(layout, undefined) },
    { headers: { "If-Match": '"0"' } },
  );
}

// ---- the layout of the account or of this browser ----

export interface LayoutChoice {
  account: LayoutContent;
  browser: LayoutContent;
  choose: (which: "account" | "browser") => void;
}
const [layoutChoice, setLayoutChoice] = createSignal<LayoutChoice>();
/** Asked once per browser, when it and the account both have a layout (LayoutChoice.tsx). */
export { layoutChoice };

/** Never resolves when the question is dropped. */
export const askLayout = (browser: LayoutContent, account: LayoutContent) =>
  new Promise<"account" | "browser">((resolve) => {
    const choice: LayoutChoice = {
      account,
      browser,
      choose: (which) => {
        if (layoutChoice() !== choice) return;
        setLayoutChoice(undefined);
        resolve(which);
      },
    };
    setLayoutChoice(choice);
  });

/** The session ended: no answer counts any more. */
export const dropLayoutChoice = () => setLayoutChoice(undefined);

/** One chart without anything on it gives way; otherwise the user picks. */
export function meetLayouts(
  choose: typeof askLayout,
  keep: typeof keepLayout,
): SyncedState<LayoutContent>["meet"] {
  let answer: "account" | "browser" | undefined;
  return async (browser, account) => {
    if (isBareLayout(browser)) return account;
    if (isBareLayout(account)) return browser;
    if (jsonEqual(browser, account)) return account;
    // Remembered: storing the other one may have to be tried again.
    answer ??= await choose(browser, account);
    const [next, other] = answer === "account" ? [account, browser] : [browser, account];
    const from = answer === "account" ? "From another browser" : "Before";
    await keep(other, `${from}, ${new Date().toISOString().slice(0, 10)}`);
    return next;
  };
}

// ---- what is synced ----

const watchlistState: SyncedState<WatchItem[]> = {
  name: "watchlist",
  initial: [...DEFAULT_WATCHLIST],
  live: watchlist,
  apply: setWatchlist,
  read: readWatchlist,
  write: writeWatchlist,
  meet: (browser, account) => joinWatchlists(account, browser),
};

/** What the charts of this window are, as a layout. */
export const liveLayout = (): LayoutContent => ({
  kind: chartList.kind(),
  shown: chartList.shown().map((c) => c.id),
  sync: chartList.sync(),
  charts: chartList.charts().map((c) => {
    const { mode, inverted } = c.priceScale.state();
    const indicators = trackedChartIndicators(c.id);
    return { id: c.id, ...c.saved(), scale: { mode, inverted }, indicators };
  }),
});

function applyLayout(next: LayoutContent): void {
  // The indicators first: a new chart has them when it shows.
  restoreIndicators(Object.fromEntries(next.charts.map((c) => [c.id, c.indicators])));
  chartList.restore(next);
}

/**
 * Only the default layout meets what this browser showed before it signed in; another one
 * was opened in a tab, and what it holds is what the tab shows.
 */
const layoutState = (id: string): SyncedState<LayoutContent> => ({
  name: "layout",
  initial: DEFAULT_CONTENT,
  live: liveLayout,
  apply: (next) => batch(() => applyLayout(next)),
  read: readLayout,
  write: writeLayout,
  readable: layoutReadable,
  meet:
    id === DEFAULT_LAYOUT_ID
      ? meetLayouts(askLayout, keepLayout)
      : (_, account) => account,
});

const chartBusy = () =>
  pageBusy(LAYOUT_QUIET_MS) ||
  replay.time() !== undefined ||
  replay.picking() ||
  drawingProgress() !== undefined ||
  textEditId() !== undefined;

// ---- the session ----

let running:
  | { user: string; layout: string; docs: Record<Name, Synced>; stop: () => void }
  | undefined;

/** Resolves when the network is back or the page is looked at again, or after a while. */
const retry = (attempt: number) =>
  new Promise<void>((resolve) => {
    const done = () => {
      clearTimeout(timer);
      globalThis.removeEventListener("online", done);
      resolve();
    };
    const timer = setTimeout(done, Math.min(2_000 * 2 ** attempt, 60_000));
    globalThis.addEventListener("online", done);
  });

function start(user: string): void {
  stop();
  loadTabs(serverKey(user));
  const deps = (name: Name, busy: () => boolean, id = SHOWN): SyncedDeps => ({
    user: serverKey(user),
    doc: id,
    storage,
    http: docHttp(name, id),
    lock: webLock,
    ready: () => whenIdle(busy),
    problem: (p) => setProblems((all) => ({ ...all, [name]: p })),
    retry,
  });
  const docs = {
    watchlist: startSynced(
      watchlistState,
      deps("watchlist", () => pageBusy(WATCHLIST_QUIET_MS)),
    ),
    layout: startSynced(
      layoutState(activeLayout()),
      deps("layout", chartBusy, activeLayout()),
    ),
  };
  const unsubscribe = marketStream.subscribeWorkspace((m) => {
    if (m.type === "workspace_changed") {
      const shown = m.kind === "layout" ? running?.layout : SHOWN;
      if (m.id === shown) docs[m.kind].changed(m.version);
      // A rename or a delete elsewhere.
      if (m.kind === "layout") refreshLayoutsSoon();
    } else if (m.type !== "workspace_unsubscribed")
      Object.values(docs).forEach((d) => d.resync());
  });
  // Another tab came to the front: its layout is shown and synced from now on.
  const unfollow = createRoot((dispose) => {
    createEffect(
      on(
        activeLayout,
        (id) => {
          if (!running || id === running.layout) return;
          docs.layout.leave();
          dropLayoutChoice();
          // A replay belongs to the charts it was started on.
          if (replay.time() !== undefined || replay.picking()) replay.leave();
          running.layout = id;
          docs.layout = startSynced(layoutState(id), deps("layout", chartBusy, id));
        },
        { defer: true },
      ),
    );
    return dispose;
  });
  running = {
    user,
    layout: activeLayout(),
    docs,
    stop: () => {
      unfollow();
      unsubscribe();
      Object.values(docs).forEach((d) => d.stop());
    },
  };
}

function stop(): void {
  running?.stop();
  running = undefined;
  dropLayoutChoice();
  forgetTabs();
}

/**
 * Creates a layout in the account and keeps it on this device, so that a tab can show it
 * at once. Refused without a session or by the server (50 layouts at most).
 */
export async function createLayout(
  id: string,
  name: string,
  content: LayoutContent,
): Promise<void> {
  const user = running?.user;
  if (!user) throw new Error("not signed in");
  const res = await api.exchange<StoredLayout>(
    "put",
    `${PATHS.layout}/${id}`,
    { name, layout: writeLayout(content, undefined) },
    { headers: { "If-Match": '"0"' } },
  );
  if (!res.body) throw new Error("empty response");
  const { version, layout } = res.body;
  try {
    storage?.setItem(
      cacheKey("layout", serverKey(user), id),
      serializeEntry({ version, base: layout, local: layout }),
    );
  } catch {
    // Full storage: the tab reads it from the server.
  }
}

const resync = () => Object.values(running?.docs ?? {}).forEach((d) => d.resync());

/** Follows the session from now on. */
export function startWorkspaceSync(): void {
  createRoot(() =>
    createEffect(
      on(currentUser, (user) => {
        if (user?.id === running?.user) return;
        if (user) start(user.id);
        else stop();
      }),
    ),
  );
  window.addEventListener("online", resync);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") resync();
  });
  window.addEventListener("storage", (e) => {
    for (const d of Object.values(running?.docs ?? {})) d.stored(e.key);
  });
}
