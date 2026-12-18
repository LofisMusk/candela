import { describe, expect, it } from "vitest";
import { ApiError } from "../api/errors";
import {
  CONFLICT_SUFFIX,
  ScriptsSync,
  importLegacyScripts,
  isDirty,
  type LocalScript,
  type ScriptsHttp,
  type ScriptsProblem,
  type ServerScript,
} from "./sync";

/** A fake server with the API's versioning rules (docs/api-scripts.md). */
class FakeServer implements ScriptsHttp {
  rows = new Map<string, ServerScript>();
  calls: string[] = [];
  fail: Error[] = [];

  private take() {
    const e = this.fail.shift();
    if (e) throw e;
  }

  write(id: string, name: string, source: string, deleted = false) {
    const cur = this.rows.get(id);
    const row: ServerScript = {
      id,
      name,
      source: deleted ? "" : source,
      version: (cur?.version ?? 0) + 1,
      deleted,
      created_at: cur?.created_at ?? 1,
      updated_at: 2,
    };
    this.rows.set(id, row);
    return row;
  }

  async list() {
    this.calls.push("list");
    this.take();
    return [...this.rows.values()].map((r) => ({
      id: r.id,
      version: r.version,
      deleted: r.deleted,
    }));
  }
  async get(id: string) {
    this.calls.push(`get ${id}`);
    this.take();
    const r = this.rows.get(id);
    return r ? { ...r } : undefined;
  }
  async put(id: string, name: string, source: string, ifMatch: number) {
    this.calls.push(`put ${id} ${ifMatch}`);
    this.take();
    if ((this.rows.get(id)?.version ?? 0) !== ifMatch)
      throw new ApiError(412, "version_conflict", "Conflict");
    return { ...this.write(id, name, source) };
  }
  async delete(id: string, ifMatch: number) {
    this.calls.push(`delete ${id} ${ifMatch}`);
    this.take();
    const cur = this.rows.get(id);
    if (!cur) throw new ApiError(404, "not_found", "Not found");
    if (cur.version !== ifMatch) throw new ApiError(412, "version_conflict", "Conflict");
    return { ...this.write(id, cur.name, "", true) };
  }
}

function setup(local: LocalScript[] = []) {
  const server = new FakeServer();
  let list = structuredClone(local);
  const problems: (ScriptsProblem | undefined)[] = [];
  let n = 0;
  const sync = new ScriptsSync({
    http: server,
    state: {
      all: () => structuredClone(list),
      get: (id) => structuredClone(list.find((s) => s.id === id)),
      set: (s) => {
        const i = list.findIndex((x) => x.id === s.id);
        list = i < 0 ? [...list, s] : list.map((x, j) => (j === i ? s : x));
      },
      remove: (id) => (list = list.filter((x) => x.id !== id)),
    },
    newId: () => `new-${++n}`,
    problem: (p) => problems.push(p),
    now: () => 99,
    setTimer: () => 0 as unknown as ReturnType<typeof setTimeout>,
    clearTimer: () => {},
  });
  return {
    server,
    sync,
    problems,
    list: () => list,
    get: (id: string) => list.find((s) => s.id === id),
    edit: (id: string, patch: Partial<LocalScript>) => {
      list = list.map((s) => (s.id === id ? { ...s, ...patch } : s));
    },
  };
}

const local = (
  id: string,
  source: string,
  synced?: LocalScript["synced"],
): LocalScript => ({
  id,
  name: id.toUpperCase(),
  source,
  created: 1,
  updated: 1,
  ...(synced ? { synced } : {}),
});

describe("ScriptsSync", () => {
  it("uploads new scripts with If-Match 0 and downloads the server's", async () => {
    const t = setup([local("a", "plot(1)")]);
    t.server.write("b", "B", "plot(2)");
    await t.sync.start();
    expect(t.server.calls).toContain("put a 0");
    expect(t.get("a")?.synced).toEqual({ version: 1, name: "A", source: "plot(1)" });
    expect(t.get("b")).toMatchObject({
      name: "B",
      source: "plot(2)",
      synced: { version: 1 },
    });
    expect(t.list().every((s) => !isDirty(s))).toBe(true);
  });

  it("sends edits on top of the synced version", async () => {
    const t = setup();
    t.server.write("a", "A", "v1");
    await t.sync.start();
    t.edit("a", { source: "v2" });
    await t.sync.flush();
    expect(t.server.calls).toContain("put a 1");
    expect(t.server.rows.get("a")?.source).toBe("v2");
    expect(t.get("a")?.synced?.version).toBe(2);
  });

  it("follows changes and deletes from other devices", async () => {
    const t = setup();
    t.server.write("a", "A", "v1");
    t.server.write("b", "B", "x");
    await t.sync.start();
    t.server.write("a", "A", "v2");
    await t.sync.changed("a", 2, false);
    expect(t.get("a")?.source).toBe("v2");
    t.server.write("b", "B", "", true);
    await t.sync.changed("b", 2, true);
    expect(t.get("b")).toBeUndefined();
    // An old notice changes nothing.
    await t.sync.changed("a", 1, false);
    expect(t.get("a")?.source).toBe("v2");
  });

  it("keeps both texts when both sides edited the source", async () => {
    const t = setup();
    t.server.write("a", "A", "base");
    await t.sync.start();
    t.server.write("a", "A", "theirs");
    t.edit("a", { source: "ours" });
    await t.sync.flush();
    expect(t.get("a")).toMatchObject({ source: "theirs", synced: { version: 2 } });
    const copy = t.get("new-1");
    expect(copy).toMatchObject({ name: `A${CONFLICT_SUFFIX}`, source: "ours" });
    expect(copy?.synced).toBeUndefined();
    // The copy is uploaded on the next flush.
    await t.sync.flush();
    expect(t.server.rows.get("new-1")?.source).toBe("ours");
  });

  it("merges a rename here with a source change elsewhere", async () => {
    const t = setup();
    t.server.write("a", "A", "base");
    await t.sync.start();
    t.server.write("a", "A", "theirs");
    t.edit("a", { name: "Renamed" });
    await t.sync.flush();
    expect(t.server.rows.get("a")).toMatchObject({ name: "Renamed", source: "theirs" });
    expect(t.get("a")).toMatchObject({ name: "Renamed", source: "theirs" });
    expect(t.list()).toHaveLength(1);
  });

  it("adopts an identical server copy (a retried upload)", async () => {
    const t = setup([local("a", "same")]);
    t.server.write("a", "A", "same");
    await t.sync.flush();
    expect(t.get("a")?.synced?.version).toBe(1);
    expect(t.list()).toHaveLength(1);
  });

  it("deletes with a tombstone; an edit elsewhere wins over a delete here", async () => {
    const t = setup();
    t.server.write("a", "A", "v1");
    t.server.write("b", "B", "v1");
    await t.sync.start();
    t.edit("a", { deleted: true });
    await t.sync.flush();
    expect(t.get("a")).toBeUndefined();
    expect(t.server.rows.get("a")?.deleted).toBe(true);

    t.server.write("b", "B", "edited elsewhere");
    t.edit("b", { deleted: true });
    await t.sync.flush();
    expect(t.get("b")).toMatchObject({ source: "edited elsewhere" });
    expect(t.get("b")?.deleted).toBeUndefined();
  });

  it("restores a script deleted elsewhere but edited here", async () => {
    const t = setup();
    t.server.write("a", "A", "v1");
    await t.sync.start();
    t.server.write("a", "A", "", true);
    t.edit("a", { source: "kept" });
    await t.sync.flush();
    expect(t.server.rows.get("a")).toMatchObject({
      deleted: false,
      source: "kept",
      version: 3,
    });
    expect(t.get("a")?.synced?.version).toBe(3);
  });

  it("retries network errors and stops on refusals", async () => {
    const t = setup([local("a", "x"), local("b", "y")]);
    t.server.fail.push(new TypeError("Failed to fetch"));
    await t.sync.start();
    expect(t.problems.at(-1)).toMatchObject({ kind: "retrying" });
    expect(t.get("a")?.synced).toBeUndefined();
    await t.sync.resync();
    expect(t.get("a")?.synced?.version).toBe(1);

    t.edit("b", { source: "too big" });
    t.server.fail.push(new ApiError(413, "too_large", "Too large"));
    await t.sync.flush();
    expect(t.problems.at(-1)).toMatchObject({ kind: "refused", id: "b" });
    const calls = t.server.calls.length;
    await t.sync.flush(); // not retried until the next edit
    expect(t.server.calls.length).toBe(calls);
    t.sync.edited("b");
    await t.sync.flush();
    expect(t.server.rows.get("b")?.source).toBe("too big");
  });
});

describe("importLegacyScripts", () => {
  it("adds old scripts as unsynced, without duplicates", () => {
    const legacy = [
      { id: "a", name: "A", source: "x", created: 1, updated: 2 },
      { id: "b", name: "B", source: "y", created: 1, updated: 2 },
    ];
    const once = importLegacyScripts(legacy, []);
    expect(once.map((s) => s.id)).toEqual(["a", "b"]);
    expect(once.every((s) => s.synced === undefined)).toBe(true);
    // Importing again (another tab, a second sign-in) changes nothing.
    expect(importLegacyScripts(legacy, once)).toEqual(once);
    // The same id with other text keeps both.
    const other = importLegacyScripts([{ ...legacy[0]!, source: "z" }], once);
    expect(other.map((s) => s.id)).toEqual(["a", "b", "a-local"]);
  });
});
