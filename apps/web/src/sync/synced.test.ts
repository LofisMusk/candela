// Several tabs and devices of one user, against a server that checks versions.
import { createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { WatchItem } from "../state/watchlist";
import {
  DEFAULT_WATCHLIST,
  joinWatchlists,
  readWatchlist,
  writeWatchlist,
} from "../state/watchlistDoc";
import type { DocProblem, ServerDoc } from "./docSync";
import { cacheKey, ownerKey, startSynced, type Synced, type SyncedState } from "./synced";

const DEFAULTS = [...DEFAULT_WATCHLIST];

interface Tab {
  synced: Synced;
  live: () => WatchItem[];
  edit: (next: WatchItem[]) => void;
  setBusy: (busy: boolean) => void;
  problem: () => DocProblem | undefined;
  /** Gets the server's change notices. */
  notified: boolean;
  close: () => void;
}

class Server {
  doc: ServerDoc | undefined;
  online = true;
  puts = 0;
  /** Answers the next writes with this error. */
  refuse: ApiError | undefined;
  readonly tabs: Tab[] = [];

  private up() {
    if (!this.online) throw ApiError.network("offline");
  }
  http = {
    get: async (known?: number) => {
      this.up();
      return this.doc?.version === known && known
        ? ("same" as const)
        : structuredClone(this.doc);
    },
    put: async (content: unknown, ifMatch: number) => {
      this.up();
      if (this.refuse) throw this.refuse;
      if ((this.doc?.version ?? 0) !== ifMatch)
        throw new ApiError(412, "version_conflict", "Changed");
      this.puts++;
      this.doc = { version: ifMatch + 1, content: structuredClone(content) };
      for (const t of this.tabs) if (t.notified) t.synced.changed(this.doc.version);
      return structuredClone(this.doc);
    },
  };
  list = () => this.doc && readWatchlist(this.doc.content);
}

/** The localStorage of one browser; writes reach the other tabs like `storage` events. */
class Browser {
  readonly data = new Map<string, string>();
  readonly tabs = new Set<Tab>();
  private locked: Promise<void> = Promise.resolve();

  storageOf(own: () => Tab | undefined) {
    return {
      getItem: (key: string) => this.data.get(key) ?? null,
      setItem: (key: string, value: string) => {
        const before = this.data.get(key) ?? null;
        this.data.set(key, value);
        if (before === value) return;
        for (const t of this.tabs)
          if (t !== own()) queueMicrotask(() => t.synced.stored(key));
      },
    };
  }
  lock = (_: string, fn: () => Promise<void>) => (this.locked = this.locked.then(fn));
}

function tab(
  server: Server,
  browser: Browser,
  list: WatchItem[] = DEFAULTS,
  options: {
    user?: string;
    notified?: boolean;
    state?: Partial<SyncedState<string[]>>;
  } = {},
): Tab {
  const [live, setLive] = createSignal<WatchItem[]>(list);
  let busy = false;
  const problems: (DocProblem | undefined)[] = [];
  let self: Tab | undefined;
  const synced = startSynced<WatchItem[]>(
    {
      name: "watchlist",
      initial: DEFAULTS,
      live,
      apply: setLive,
      read: readWatchlist,
      write: writeWatchlist,
      meet: (browser, account) => joinWatchlists(account, browser),
      ...options.state,
    },
    {
      user: options.user ?? "alice",
      storage: browser.storageOf(() => self),
      http: server.http,
      lock: browser.lock,
      ready: async () => {
        while (busy) await new Promise((r) => setTimeout(r, 100));
      },
      problem: (p) => problems.push(p),
      retry: () => new Promise((r) => setTimeout(r, 1000)),
    },
  );
  self = {
    synced,
    live,
    edit: (next: WatchItem[]) => void setLive(next),
    setBusy: (b: boolean) => (busy = b),
    problem: () => problems.at(-1),
    notified: options.notified ?? true,
    close: () => {
      synced.stop();
      browser.tabs.delete(self!);
      server.tabs.splice(server.tabs.indexOf(self!), 1);
    },
  };
  browser.tabs.add(self);
  server.tabs.push(self);
  return self;
}

/** Long enough for debounces, not for retries. */
const settle = (ms = 1500) => vi.advanceTimersByTimeAsync(ms);

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(console, "warn").mockImplementation(() => undefined);
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("the first sign-in after the update", () => {
  const MINE = ["###Crypto", "X:A", "X:B"];

  it("uploads what the browser has when the account has nothing", async () => {
    const server = new Server();
    const t = tab(server, new Browser(), MINE);
    await settle();
    expect(server.list()).toEqual(MINE);
    expect(t.live()).toEqual(MINE);
  });

  it("does not store a list nobody changed, until somebody does", async () => {
    const [server, browser] = [new Server(), new Browser()];
    const t = tab(server, browser);
    await settle();
    expect(server.doc).toBeUndefined();
    expect(browser.data.has(cacheKey("watchlist", "alice"))).toBe(false);
    t.edit([...DEFAULTS, "X:NEW"]);
    await settle();
    expect(server.list()).toEqual([...DEFAULTS, "X:NEW"]);
  });

  it("shows the account's list where the browser has only the default one", async () => {
    const server = new Server();
    tab(server, new Browser(), MINE);
    await settle();
    const phone = tab(server, new Browser());
    await settle();
    expect(phone.live()).toEqual(MINE);
    expect(server.puts).toBe(1);
  });

  it("joins two lists without dropping a symbol", async () => {
    const server = new Server();
    const laptop = tab(server, new Browser(), MINE);
    await settle();
    const phone = tab(server, new Browser(), [
      "X:TOP",
      "###Crypto",
      "X:B",
      "X:C",
      "###New",
      "X:D",
    ]);
    await settle();
    const joined = ["X:TOP", "###Crypto", "X:A", "X:B", "X:C", "###New", "X:D"];
    expect([server.list(), phone.live(), laptop.live()]).toEqual([
      joined,
      joined,
      joined,
    ]);
  });

  it("waits for the server and loses nothing changed meanwhile", async () => {
    const server = new Server();
    server.doc = { version: 4, content: writeWatchlist(["X:SERVER"], undefined) };
    server.online = false;
    const t = tab(server, new Browser(), MINE);
    await settle();
    t.edit([...MINE, "X:LATER"]);
    server.online = true;
    await settle(5000);
    expect(server.list()).toEqual(["X:SERVER", ...MINE, "X:LATER"]);
  });

  it("happens once per browser, also with two tabs open", async () => {
    const [server, browser] = [new Server(), new Browser()];
    const [a, b] = [tab(server, browser, MINE), tab(server, browser, MINE)];
    await settle();
    expect(server.puts).toBe(1);
    a.edit(["X:A"]);
    await settle();
    a.close();
    b.close();
    // The page opens with its own copy, which may be older than the synced one.
    const again = tab(server, browser, MINE);
    await settle();
    expect([again.live(), server.list()]).toEqual([["X:A"], ["X:A"]]);
  });

  it("starts again after a sign-out while the user is asked", async () => {
    const [server, browser] = [new Server(), new Browser()];
    server.doc = { version: 4, content: writeWatchlist(["X:SERVER"], undefined) };
    let answer = (_: WatchItem[]) => {};
    const meet = vi.fn(() => new Promise<WatchItem[]>((r) => (answer = r)));
    const a = tab(server, browser, MINE, { state: { meet } });
    await settle();
    expect(meet).toHaveBeenCalledTimes(1);
    a.close();
    const late = answer;
    const b = tab(server, browser, MINE, { state: { meet } });
    await settle();
    expect(meet).toHaveBeenCalledTimes(2);
    // An answer to the first question counts for nothing any more.
    late(["X:LATE"]);
    await settle();
    expect([server.puts, browser.data.size]).toEqual([0, 0]);
    answer(MINE);
    await settle();
    expect([server.list(), b.live()]).toEqual([MINE, MINE]);
  });

  it("starts again at once after a sign-out while the server was away", async () => {
    const [server, browser] = [new Server(), new Browser()];
    server.online = false;
    const a = tab(server, browser, MINE);
    await settle(500);
    a.close();
    server.online = true;
    tab(server, browser, MINE);
    // Before the first one's next try.
    await settle(0);
    expect(browser.data.get(ownerKey("watchlist"))).toBe("alice");
  });

  it("keeps what a second tab changed while it waited for the first", async () => {
    const [server, browser] = [new Server(), new Browser()];
    server.online = false;
    const [a, b] = [tab(server, browser, MINE), tab(server, browser, MINE)];
    await settle(100);
    b.edit([...MINE, "X:WAITING"]);
    server.online = true;
    await settle(5000);
    const all = [...MINE, "X:WAITING"];
    expect([server.list(), a.live(), b.live()]).toEqual([all, all, all]);
  });

  it("does not give one user's list to the next one", async () => {
    const [alices, bobs, browser] = [new Server(), new Server(), new Browser()];
    const a = tab(alices, browser, MINE);
    await settle();
    a.close();
    expect(browser.data.get(ownerKey("watchlist"))).toBe("alice");
    const b = tab(bobs, browser, a.live(), { user: "bob" });
    expect(b.live()).toEqual(DEFAULTS);
    await settle();
    expect(bobs.doc).toBeUndefined();
    b.close();
    // And back: from the cache, before any request.
    alices.online = false;
    expect(tab(alices, browser, b.live()).live()).toEqual(MINE);
  });
});

describe("changes", () => {
  const START = ["###S", "X:A", "X:B"];
  async function two(sameBrowser: boolean, notified = true) {
    const [server, browser] = [new Server(), new Browser()];
    const a = tab(server, browser, START, { notified });
    await settle();
    const b = tab(server, sameBrowser ? browser : new Browser(), DEFAULTS, { notified });
    await settle();
    expect(b.live()).toEqual(START);
    return { server, browser, a, b };
  }

  it("reach another device", async () => {
    const { a, b } = await two(false);
    a.edit(["###S", "X:B"]);
    await settle();
    expect(b.live()).toEqual(["###S", "X:B"]);
  });

  it("reach another tab without the server, and are sent once", async () => {
    const { server, a, b } = await two(true, false);
    a.edit([...START, "X:C"]);
    await vi.advanceTimersByTimeAsync(0);
    expect(b.live()).toEqual([...START, "X:C"]);
    await settle(10_000);
    expect([server.list(), server.puts]).toEqual([[...START, "X:C"], 2]);
  });

  it("of a tab that was closed at once are sent by the other", async () => {
    const { server, a } = await two(true, false);
    a.edit([...START, "X:C"]);
    a.close();
    await settle(6000);
    expect(server.list()).toEqual([...START, "X:C"]);
  });

  it("made offline are sent later and merged with the others'", async () => {
    const { server, a, b } = await two(false, false);
    server.online = false;
    a.edit([...START, "X:OFFLINE"]);
    await settle();
    expect(a.problem()?.kind).toBe("retrying");
    server.online = true;
    b.edit(["###S", "X:B"]);
    await settle(30_000);
    b.synced.resync();
    await settle();
    const both = ["###S", "X:B", "X:OFFLINE"];
    expect([server.list(), a.live(), b.live()]).toEqual([both, both, both]);
    expect(a.problem()).toBeUndefined();
  });

  it("made offline survive closing the page", async () => {
    const { server, browser, a, b } = await two(true);
    server.online = false;
    a.edit([...START, "X:OFFLINE"]);
    await settle(0);
    a.close();
    b.close();
    server.online = true;
    // Whatever the page opens with.
    const again = tab(server, browser, DEFAULTS);
    expect(again.live()).toEqual([...START, "X:OFFLINE"]);
    await settle();
    expect(server.list()).toEqual([...START, "X:OFFLINE"]);
  });

  it("made offline in two tabs are both kept", async () => {
    const { server, a, b } = await two(true, false);
    server.online = false;
    b.setBusy(true);
    a.edit(["X:1", ...START]);
    await settle(0);
    b.edit([...START, "X:2"]);
    b.setBusy(false);
    await settle(1000);
    server.online = true;
    await settle(60_000);
    const both = ["X:1", ...START, "X:2"];
    expect([a.live(), b.live(), server.list()]).toEqual([both, both, both]);
  });

  it("made while the other tab is saving are not lost", async () => {
    const { server, browser, a, b } = await two(true, false);
    const put = server.http.put;
    let answer = () => {};
    vi.spyOn(server.http, "put").mockImplementationOnce(async (...args) => {
      await new Promise<void>((r) => (answer = r));
      return put(...args);
    });
    a.edit([...START, "X:1"]);
    await settle();
    // `a` waits for the server and follows only after it has written its own copy.
    b.edit(["X:2", "###S", "X:1", "X:B"]);
    const seen: WatchItem[][] = [];
    const set = browser.data.set.bind(browser.data);
    vi.spyOn(browser.data, "set").mockImplementation((k, v) => {
      if (k === cacheKey("watchlist", "alice"))
        seen.push(readWatchlist((JSON.parse(v) as { local: unknown }).local));
      return set(k, v);
    });
    answer();
    await settle(10_000);
    const all = ["X:2", "###S", "X:1", "X:B"];
    expect([server.list(), a.live(), b.live()]).toEqual([all, all, all]);
    // Not even for a moment: the page could be closed then.
    expect(seen.length).toBeGreaterThan(0);
    for (const list of seen) expect([...list].sort()).toEqual([...all].sort());
  });

  it("wait while the user is in the middle of something", async () => {
    const { server, a, b } = await two(false);
    b.setBusy(true);
    a.edit(["###S", "X:B", "X:A"]);
    await settle();
    expect(b.live()).toEqual(START);
    b.edit([...START, "X:MINE"]);
    await settle();
    expect(b.live()).toEqual([...START, "X:MINE"]);
    b.setBusy(false);
    await settle(3000);
    const both = ["###S", "X:B", "X:MINE", "X:A"];
    expect([a.live(), b.live(), server.list()]).toEqual([both, both, both]);
  });

  it("keep what a newer app stored", async () => {
    const { server, a } = await two(false);
    const extra = [
      { type: "section", title: "S", color: "red" },
      { type: "note", text: "hello" },
      { type: "symbol", symbol: "X:A", flag: 1 },
      { type: "symbol", symbol: "X:B" },
    ];
    server.doc = { version: 7, content: extra };
    a.synced.changed(7);
    await settle();
    expect(a.live()).toEqual(START);
    a.edit(["###S", "X:B", "X:C", "X:A"]);
    await settle();
    expect(server.doc?.content).toEqual([
      extra[0],
      extra[1],
      extra[3],
      { type: "symbol", symbol: "X:C" },
      extra[2],
    ]);
  });
});

describe("trouble", () => {
  const START = ["X:A"];
  async function one(state?: Partial<SyncedState<string[]>>) {
    const [server, browser] = [new Server(), new Browser()];
    const t = tab(server, browser, START, { state });
    await settle();
    return { server, browser, t };
  }

  it("keeps a refused list here and tries the next change", async () => {
    const { server, t } = await one();
    server.refuse = new ApiError(
      422,
      "limit_reached",
      "Limit",
      [],
      undefined,
      "too many",
    );
    t.edit(["X:A", "X:B"]);
    await settle(120_000);
    expect(t.problem()).toEqual({
      kind: "refused",
      message: "too many; kept on this device",
    });
    server.refuse = undefined;
    t.edit(["X:A", "X:C"]);
    await settle();
    expect([server.list(), t.problem()]).toEqual([["X:A", "X:C"], undefined]);
  });

  it("sends the list again to a server that lost it or went back", async () => {
    const { server, t } = await one();
    t.edit(["X:A", "X:B"]);
    await settle();
    server.doc = undefined;
    t.synced.resync();
    await settle();
    expect(server.list()).toEqual(["X:A", "X:B"]);
    t.edit(["X:A", "X:B", "X:C"]);
    await settle();
    server.doc = { version: 1, content: writeWatchlist(["X:A"], undefined) };
    t.edit(["X:A", "X:B", "X:C", "X:D"]);
    await settle();
    expect(server.list()).toContain("X:D");
    expect(server.list()).toEqual(t.live());
  });

  it("neither shows nor overwrites the format of a newer app", async () => {
    const readable = (doc: unknown) => Array.isArray(doc);
    const { server, t } = await one({ readable });
    const newer = { version: 9, content: { future: true } };
    server.doc = newer;
    t.synced.changed(9);
    await settle();
    t.edit(["X:A", "X:B"]);
    await settle(60_000);
    expect(server.doc).toBe(newer);
    expect([t.live(), t.problem()?.kind]).toEqual([["X:A", "X:B"], "newer"]);
    // Also on a browser that has nothing cached.
    const other = tab(server, new Browser(), ["X:Z"], { state: { readable } });
    await settle();
    expect(server.doc).toBe(newer);
    expect([other.live(), other.problem()?.kind]).toEqual([["X:Z"], "newer"]);
  });

  it("works from memory when the storage is full", async () => {
    const { server, t, browser } = await one();
    vi.spyOn(browser.data, "set").mockImplementation(() => {
      throw new Error("quota");
    });
    t.edit(["X:A", "X:B"]);
    await settle();
    expect(server.list()).toEqual(["X:A", "X:B"]);
  });
});

describe("documents other than default (layout tabs)", () => {
  it("keeps each under its own key, and default under the key it always had", () => {
    expect(cacheKey("layout", "alice")).toBe("candela.layout.v1.alice");
    expect(cacheKey("layout", "alice", "default")).toBe("candela.layout.v1.alice");
    expect(cacheKey("layout", "alice", "tab-1")).toBe("candela.layout.v1.alice.tab-1");
  });

  it("after leave() sends what was unsaved, and no longer follows the state or the server", async () => {
    const server = new Server();
    const t = tab(server, new Browser(), ["X:A"]);
    await settle();
    // Changed, then another tab comes to the front before the debounce.
    t.edit(["X:A", "X:B"]);
    t.synced.leave();
    await settle();
    expect(server.list()).toEqual(["X:A", "X:B"]);
    // The state now belongs to another document.
    t.edit(["X:OTHER"]);
    await settle();
    expect(server.list()).toEqual(["X:A", "X:B"]);
    // A change from another device does not reach it either.
    const phone = tab(server, new Browser());
    await settle();
    phone.edit(["X:PHONE"]);
    await settle();
    t.synced.changed(server.doc!.version);
    await settle();
    expect(t.live()).toEqual(["X:OTHER"]);
    expect(t.problem()).toBeUndefined();
  });
});
