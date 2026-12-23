import { describe, expect, it } from "vitest";
import { ApiError } from "../api/errors";
import { DrawingsCache } from "./cache";
import type { StoredDrawing } from "./storage";
import {
  DrawingsSync,
  MAX_CONFLICTS,
  type DrawingsHttp,
  type ServerDrawings,
  type SyncProblem,
} from "./sync";

class MemStorage {
  map = new Map<string, string>();
  getItem(k: string) {
    return this.map.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.map.set(k, v);
  }
  removeItem(k: string) {
    this.map.delete(k);
  }
}

const d = (id: string, price = 10): StoredDrawing => ({
  version: 1,
  id,
  kind: "horizontal_line",
  points: [{ time: 1, price }],
  style: {},
  locked: false,
  visible: true,
});

/** JSONB does not keep key order: the fake server reverses it. */
const jsonb = (list: StoredDrawing[]) =>
  list.map(
    (x) =>
      Object.fromEntries(Object.entries(structuredClone(x)).reverse()) as StoredDrawing,
  );

const S = "BINANCE:BTCUSDT";

/** One user's drawings on a server with the If-Match rules of the contract. */
class FakeServer {
  docs = new Map<string, ServerDrawings>();
  log: string[] = [];
  /** Throws this on the next requests instead of answering. */
  fail: unknown[] = [];
  /** Like `fail`, for PUTs only. */
  failPut: unknown[] = [];
  /** Runs before a PUT is applied (e.g. another device writing first). */
  beforePut: (() => void) | undefined;
  /** Another device wins the race before every PUT. */
  racing = false;

  doc(symbol: string): ServerDrawings {
    return this.docs.get(symbol) ?? { version: 0, drawings: [] };
  }

  /** Another device writes. */
  write(symbol: string, drawings: StoredDrawing[]) {
    this.docs.set(symbol, { version: this.doc(symbol).version + 1, drawings });
  }

  http(): DrawingsHttp {
    return {
      get: async (symbol, ifNoneMatch) => {
        this.log.push(
          `GET ${symbol}${ifNoneMatch === undefined ? "" : ` ~${ifNoneMatch}`}`,
        );
        if (this.fail.length) throw this.fail.shift();
        const doc = this.doc(symbol);
        if (ifNoneMatch === doc.version) return undefined;
        return { version: doc.version, drawings: jsonb(doc.drawings) };
      },
      put: async (symbol, drawings, ifMatch) => {
        this.log.push(
          `PUT ${symbol} @${ifMatch} [${drawings.map((x) => x.id).join(",")}]`,
        );
        if (this.failPut.length) throw this.failPut.shift();
        if (this.fail.length) throw this.fail.shift();
        const hook = this.beforePut;
        this.beforePut = undefined;
        hook?.();
        if (this.racing)
          this.write(symbol, [
            ...this.doc(symbol).drawings,
            d(`race-${this.log.length}`),
          ]);
        const doc = this.doc(symbol);
        if (ifMatch !== doc.version)
          throw new ApiError(412, "version_conflict", "Conflict");
        if (!(doc.version === 0 && drawings.length === 0)) this.write(symbol, drawings);
        const now = this.doc(symbol);
        return { version: now.version, drawings: jsonb(now.drawings) };
      },
      list: async () => {
        this.log.push("LIST");
        return [...this.docs].map(([symbol, doc]) => ({ symbol, version: doc.version }));
      },
    };
  }
}

interface FakeTimer {
  fn: () => void;
  ms: number;
  done: boolean;
}

function setup(server = new FakeServer(), storage = new MemStorage(), user = "u1") {
  const timers: FakeTimer[] = [];
  const applied: { symbol: string; ids: string[]; drawings: StoredDrawing[] }[] = [];
  const problems: (SyncProblem | undefined)[] = [];
  let n = 0;
  const cache = new DrawingsCache(storage, user);
  const sync = new DrawingsSync({
    http: server.http(),
    cache,
    newId: () => `new-${++n}`,
    host: {
      apply: (symbol, drawings) =>
        applied.push({ symbol, ids: drawings.map((x) => x.id), drawings }),
      problem: (_symbol, p) => problems.push(p),
    },
    setTimer: (fn, ms) => {
      const t: FakeTimer = { fn, ms, done: false };
      timers.push(t);
      return t as unknown as ReturnType<typeof setTimeout>;
    },
    clearTimer: (t) => {
      if (t) (t as unknown as FakeTimer).done = true;
    },
  });
  const settle = async () => {
    for (let i = 0; i < 5; i++) await sync.idle();
  };
  /** Fires every pending timer (debounce, retry) and waits for the requests. */
  const fire = async () => {
    for (const t of timers.splice(0)) {
      if (t.done) continue;
      t.done = true;
      t.fn();
    }
    await settle();
  };
  const pending = () => timers.filter((t) => !t.done).map((t) => t.ms);
  return { server, storage, cache, sync, applied, problems, settle, fire, pending };
}

describe("DrawingsSync: opening a symbol", () => {
  it("shows the cache at once and stops at 304", async () => {
    const t = setup();
    t.cache.set(S, { baseVersion: 2, base: [d("a")], local: [d("a")] });
    t.server.write(S, [d("x")]);
    t.server.write(S, [d("a")]);
    const sync = setup(t.server, t.storage);
    expect(sync.sync.open(S)).toEqual([d("a")]);
    await sync.settle();
    expect(t.server.log).toEqual([`GET ${S} ~2`]);
    expect(sync.applied).toEqual([]);
  });

  it("applies the server's drawings when nothing is unsaved", async () => {
    const t = setup();
    t.server.write(S, [d("a"), d("b")]);
    expect(t.sync.open(S)).toEqual([]);
    await t.settle();
    expect(t.server.log).toEqual([`GET ${S} ~0`]);
    expect(t.applied.map((a) => a.ids)).toEqual([["a", "b"]]);
    expect(t.cache.get(S)?.baseVersion).toBe(1);
  });

  it("merges and saves when the cache has unsaved changes", async () => {
    const t = setup();
    t.cache.set(S, { baseVersion: 1, base: [d("a")], local: [d("a"), d("mine")] });
    t.server.write(S, [d("a")]);
    t.server.write(S, [d("a"), d("theirs")]);
    const s = setup(t.server, t.storage);
    s.sync.open(S);
    await s.settle();
    expect(t.server.log).toEqual([`GET ${S} ~1`, `PUT ${S} @2 [a,theirs,mine]`]);
    expect(s.applied.map((a) => a.ids)).toEqual([["a", "theirs", "mine"]]);
    expect(t.server.doc(S).version).toBe(3);
  });
});

describe("DrawingsSync: saving", () => {
  it("debounces edits into one PUT with If-Match and adopts the new version", async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a")]);
    t.sync.edited(S, [d("a"), d("b")]);
    expect(t.pending()).toEqual([1000]);
    await t.fire();
    expect(t.server.log).toEqual([`GET ${S} ~0`, `PUT ${S} @0 [a,b]`]);
    const e = t.cache.get(S)!;
    expect(e.baseVersion).toBe(1);
    // The server's copy (other key order) is stored and is not "unsaved".
    expect(Object.keys(e.local[0]!)[0]).toBe("visible");
    await t.fire();
    expect(t.server.log).toHaveLength(2);
    expect(t.applied).toEqual([]);
  });

  it("saves edits made while a PUT is in flight on the next turn", async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a")]);
    t.server.beforePut = () => t.sync.edited(S, [d("a"), d("late")]);
    await t.fire();
    await t.fire();
    expect(t.server.log.slice(1)).toEqual([`PUT ${S} @0 [a]`, `PUT ${S} @1 [a,late]`]);
    expect(t.server.doc(S).drawings.map((x) => x.id)).toEqual(["a", "late"]);
  });

  it("on 412 fetches, merges drawing by drawing and saves again", async () => {
    const t = setup();
    t.server.write(S, [d("shared"), d("gone")]);
    t.sync.open(S);
    await t.settle();
    // Here: move `shared`, draw `mine`. Meanwhile another device deletes `gone`
    // and draws `theirs`.
    t.sync.edited(S, [d("shared", 20), d("gone"), d("mine")]);
    t.server.beforePut = () => t.server.write(S, [d("shared"), d("theirs")]);
    await t.fire();
    expect(t.server.log.slice(1)).toEqual([
      `PUT ${S} @1 [shared,gone,mine]`,
      `GET ${S}`,
      `PUT ${S} @2 [shared,theirs,mine]`,
    ]);
    expect(t.server.doc(S).drawings).toEqual([d("shared", 20), d("theirs"), d("mine")]);
    expect(t.applied.at(-1)?.ids).toEqual(["shared", "theirs", "mine"]);
    expect(t.problems.filter(Boolean)).toEqual([]);
  });

  it(`gives up after ${MAX_CONFLICTS} conflicts in a row and retries later`, async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a")]);
    t.server.racing = true;
    await t.fire();
    expect(t.server.log.filter((l) => l.startsWith("PUT"))).toHaveLength(MAX_CONFLICTS);
    expect(t.problems.at(-1)).toEqual({
      kind: "retrying",
      message: "changed on another device, will retry",
    });
    expect(t.pending()).toEqual([2000]);
    // The other device stops: the retry succeeds and clears the problem.
    t.server.racing = false;
    await t.fire();
    expect(t.problems.at(-1)).toBeUndefined();
    const ids = t.server.doc(S).drawings.map((x) => x.id);
    expect(ids).toContain("a");
    expect(ids.filter((id) => id.startsWith("race-"))).toHaveLength(MAX_CONFLICTS);
  });

  it("keeps changes and retries with backoff when offline", async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a")]);
    t.server.fail.push(ApiError.network(new Error("down")), ApiError.network(null));
    await t.fire();
    expect(t.problems.at(-1)).toEqual({
      kind: "retrying",
      message: "offline, will retry",
    });
    expect(t.pending()).toEqual([2000]);
    await t.fire();
    expect(t.pending()).toEqual([4000]);
    await t.fire();
    expect(t.problems.at(-1)).toBeUndefined();
    expect(t.server.doc(S).version).toBe(1);
  });

  it("stops on 413 until the next edit", async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a")]);
    t.server.fail.push(new ApiError(413, "too_large", "Too large"));
    await t.fire();
    expect(t.problems.at(-1)?.kind).toBe("refused");
    expect(t.pending()).toEqual([]);
    expect(t.cache.get(S)?.local).toEqual([d("a")]);
    t.sync.edited(S, [d("b")]);
    expect(t.problems.at(-1)).toBeUndefined();
    await t.fire();
    expect(t.server.doc(S).drawings).toEqual([d("b")]);
  });
});

describe("DrawingsSync: notifications", () => {
  it("ignores the echo of its own write and fetches newer versions", async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a")]);
    await t.fire();
    t.sync.changed(S, 1);
    await t.settle();
    expect(t.server.log).toEqual([`GET ${S} ~0`, `PUT ${S} @0 [a]`]);
    t.server.write(S, [d("a"), d("b")]);
    t.sync.changed(S, 2);
    await t.settle();
    expect(t.server.log.at(-1)).toBe(`GET ${S} ~1`);
    expect(t.applied.at(-1)?.ids).toEqual(["a", "b"]);
  });

  it("marks other cached symbols stale and fetches them when opened", async () => {
    const t = setup();
    t.cache.set("X:OTHER", { baseVersion: 0, base: [], local: [] });
    const s = setup(t.server, t.storage);
    s.sync.open(S);
    await s.settle();
    t.server.write("X:OTHER", [d("o")]);
    s.sync.changed("X:OTHER", 1);
    await s.settle();
    expect(s.cache.get("X:OTHER")?.stale).toBe(true);
    expect(t.server.log).toEqual([`GET ${S} ~0`]);
    s.sync.open("X:OTHER");
    await s.settle();
    expect(s.applied.at(-1)).toMatchObject({ symbol: "X:OTHER", ids: ["o"] });
    expect(s.cache.get("X:OTHER")?.stale).toBeUndefined();
  });

  it("fetches changes of every symbol on screen until its last chart closes", async () => {
    const t = setup();
    t.sync.open(S);
    t.sync.open("X:OTHER");
    await t.settle();
    t.server.write(S, [d("a")]);
    t.server.write("X:OTHER", [d("o")]);
    t.sync.changed(S, 1);
    t.sync.changed("X:OTHER", 1);
    await t.settle();
    expect(t.applied.map((a) => a.symbol).sort()).toEqual([S, "X:OTHER"]);
    t.sync.close("X:OTHER");
    t.server.write("X:OTHER", [d("o2")]);
    t.sync.changed("X:OTHER", 2);
    await t.settle();
    expect(t.applied).toHaveLength(2);
    expect(t.cache.get("X:OTHER")?.stale).toBe(true);
  });

  it("resync compares versions and saves unsaved symbols", async () => {
    const t = setup();
    t.cache.set("A:CLEAN", { baseVersion: 1, base: [d("a")], local: [d("a")] });
    t.cache.set("B:DIRTY", { baseVersion: 1, base: [d("b")], local: [d("b"), d("b2")] });
    t.server.write("A:CLEAN", [d("a")]);
    t.server.write("A:CLEAN", [d("a"), d("a2")]);
    t.server.write("B:DIRTY", [d("b")]);
    const s = setup(t.server, t.storage);
    await s.sync.start();
    await s.settle();
    expect(t.server.log).toEqual(["LIST", "PUT B:DIRTY @1 [b,b2]"]);
    expect(s.cache.get("A:CLEAN")?.stale).toBe(true);
    expect(t.server.doc("B:DIRTY").version).toBe(2);
  });
});

describe("DrawingsSync: two tabs sharing one cache", () => {
  it("each tab keeps its own base, so neither deletes the other's drawings", async () => {
    const server = new FakeServer();
    const storage = new MemStorage();
    const a = setup(server, storage);
    const b = setup(server, storage);
    a.sync.open(S);
    b.sync.open(S);
    await a.settle();
    await b.settle();
    a.sync.edited(S, [d("from-a")]);
    await a.fire();
    // Tab B has not heard of version 1 yet and draws something else.
    b.sync.edited(S, [d("from-b")]);
    await b.fire();
    expect(server.doc(S).drawings.map((x) => x.id)).toEqual(["from-a", "from-b"]);
    // The notification of A's write reaches B: B already merged it.
    b.sync.changed(S, 1);
    a.sync.changed(S, 2);
    await a.settle();
    await b.settle();
    expect(a.applied.at(-1)?.ids).toEqual(["from-a", "from-b"]);
  });
});

describe("DrawingsSync: legacy migration", () => {
  const seed = (t: ReturnType<typeof setup>, local: StoredDrawing[]) =>
    t.cache.set(S, { baseVersion: 0, base: [], local, migrate: true, legacy: true });

  it("puts straight away when the server has nothing", async () => {
    const t = setup();
    seed(t, [d("a")]);
    const s = setup(t.server, t.storage);
    await s.sync.start();
    await s.settle();
    expect(t.server.log).toEqual(["LIST", `PUT ${S} @0 [a]`]);
    expect(s.cache.get(S)).toMatchObject({ baseVersion: 1 });
    expect(s.cache.get(S)?.legacy).toBeUndefined();
  });

  it("unions with the server's drawings and keeps both copies of a clashing id", async () => {
    const t = setup();
    t.server.write(S, [d("same"), d("clash", 2), d("server")]);
    seed(t, [d("same"), d("clash", 1), d("local")]);
    const s = setup(t.server, t.storage);
    await s.sync.start();
    await s.settle();
    expect(t.server.log).toEqual([
      "LIST",
      `GET ${S} ~0`,
      `PUT ${S} @1 [same,clash,server,new-1,local]`,
    ]);
    expect(t.server.doc(S).drawings[3]).toEqual({ ...d("clash", 1), id: "new-1" });
  });

  it("merges normally after a conflict, without duplicating server drawings", async () => {
    const t = setup();
    t.server.write(S, [d("theirs", 1)]);
    seed(t, [d("legacy")]);
    // Between our fetch and our save another device moves its drawing.
    t.server.beforePut = () => t.server.write(S, [d("theirs", 2)]);
    const s = setup(t.server, t.storage);
    s.sync.open(S);
    await s.settle();
    expect(t.server.log).toEqual([
      `GET ${S} ~0`,
      `PUT ${S} @1 [theirs,legacy]`,
      `GET ${S}`,
      `PUT ${S} @2 [theirs,legacy]`,
    ]);
    expect(t.server.doc(S).drawings).toEqual([d("theirs", 2), d("legacy")]);
  });

  it("sets aside drawings the server refuses and saves the rest", async () => {
    const t = setup();
    seed(t, [d("ok"), d("bad"), d("ok2")]);
    t.server.failPut.push(
      new ApiError(422, "validation_failed", "Invalid", [
        { field: "drawings", message: "drawing 1: points must be an array" },
      ]),
    );
    const s = setup(t.server, t.storage);
    s.sync.open(S);
    await s.settle();
    expect(t.server.doc(S).drawings.map((x) => x.id)).toEqual(["ok", "ok2"]);
    expect(s.cache.get(S)?.rejected).toEqual([d("bad")]);
    expect(s.applied.at(-1)?.ids).toEqual(["ok", "ok2"]);
    expect(s.problems.filter(Boolean)).toEqual([]);
  });

  it("does not set anything aside outside the migration", async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a")]);
    t.server.fail.push(
      new ApiError(422, "validation_failed", "Invalid", [
        { field: "drawings", message: "drawing 0: bad" },
      ]),
    );
    await t.fire();
    expect(t.cache.get(S)?.local).toEqual([d("a")]);
    expect(t.problems.at(-1)?.kind).toBe("refused");
  });
});

describe("DrawingsSync: undo", () => {
  const start = async () => {
    const t = setup();
    t.sync.open(S);
    await t.settle();
    t.sync.edited(S, [d("a", 1)]);
    await t.fire();
    t.sync.edited(S, [d("a", 2)]);
    await t.fire();
    return t;
  };

  it("does not overwrite a newer change of another device", async () => {
    const t = await start();
    t.server.write(S, [d("a", 7), d("theirs")]); // not heard of here yet
    t.sync.edited(S, [d("a", 1)], true);
    await t.fire();
    expect(t.applied.at(-1)?.drawings.map((x) => x.id)).toEqual(["a", "theirs"]);
    expect(t.server.doc(S).drawings[0]!.points).toEqual([{ time: 1, price: 7 }]);
  });

  it("does not bring back a drawing deleted on another device", async () => {
    const t = await start();
    t.server.write(S, []);
    t.sync.edited(S, [d("a", 1)], true);
    await t.fire();
    expect(t.server.doc(S).drawings).toEqual([]);
    expect(t.applied.at(-1)?.ids).toEqual([]);
  });

  it("remembers it over a reload, until it is saved", async () => {
    const t = await start();
    t.server.write(S, []);
    t.sync.edited(S, [d("a", 1)], true);
    expect(t.cache.get(S)?.undone).toEqual(["a"]);
    const next = setup(t.server, t.storage);
    next.sync.open(S);
    await next.settle();
    expect(t.server.doc(S).drawings).toEqual([]);
    expect(next.cache.get(S)?.undone).toBeUndefined();
  });

  it("is an ordinary change again after the next edit", async () => {
    const t = await start();
    t.server.write(S, [d("a", 7)]);
    t.sync.edited(S, [d("a", 1)], true);
    t.sync.edited(S, [d("a", 3)]);
    expect(t.cache.get(S)?.undone).toBeUndefined();
    await t.fire();
    expect(t.server.doc(S).drawings[0]!.points).toEqual([{ time: 1, price: 3 }]);
  });
});
