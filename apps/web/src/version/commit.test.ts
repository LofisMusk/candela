import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ProbeResult } from "../api/serverUrl";
import { commitUrl, parseCommit, sameCommit, shortCommit, versionParts } from "./commit";

const WEB = "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d";
const SERVER = "5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f80";

describe("parseCommit", () => {
  it("accepts 7 to 40 hexadecimal characters", () => {
    expect(parseCommit(WEB)).toBe(WEB);
    expect(parseCommit("1a2b3c4")).toBe("1a2b3c4");
    expect(parseCommit(" 1A2B3C4\n")).toBe("1a2b3c4");
  });

  it("treats anything else as unknown", () => {
    for (const v of [
      undefined,
      null,
      1234567,
      "",
      "dev",
      "main",
      "1a2b3c",
      "1a2b3cg",
      `${WEB}0`,
      "1a2b3c4-dirty",
      "1a2b3c4/../..",
      "1a2b3c4 5d6e7f8",
    ])
      expect(parseCommit(v)).toBeNull();
  });
});

describe("sameCommit", () => {
  it("compares full and shortened hashes", () => {
    expect(sameCommit(WEB, WEB)).toBe(true);
    expect(sameCommit(WEB, WEB.slice(0, 7))).toBe(true);
    expect(sameCommit(WEB.slice(0, 7), WEB)).toBe(true);
    expect(sameCommit(WEB, SERVER)).toBe(false);
    // Same first seven characters, different commits.
    expect(sameCommit(WEB, `${WEB.slice(0, 7)}${SERVER.slice(7)}`)).toBe(false);
  });
});

describe("versionParts", () => {
  it("shows one hash when both run the same commit", () => {
    expect(versionParts(WEB, WEB)).toEqual([{ commit: WEB }]);
  });

  it("shows both when they differ", () => {
    expect(versionParts(WEB, SERVER)).toEqual([
      { of: "web", commit: WEB },
      { of: "server", commit: SERVER },
    ]);
  });

  it("shows only the web app's when the server's is unknown", () => {
    expect(versionParts(WEB, null)).toEqual([{ commit: WEB }]);
  });

  it("handles a web app built without a commit", () => {
    expect(versionParts(null, null)).toEqual([{ commit: null }]);
    expect(versionParts(null, SERVER)).toEqual([
      { of: "web", commit: null },
      { of: "server", commit: SERVER },
    ]);
  });
});

it("shows seven characters, or dev, and links to the full commit", () => {
  expect(shortCommit(WEB)).toBe("1a2b3c4");
  expect(shortCommit(null)).toBe("dev");
  expect(commitUrl(WEB)).toBe(`https://github.com/LofisMusk/candela/commit/${WEB}`);
});

describe("WEB_COMMIT", () => {
  beforeEach(() => vi.resetModules());
  afterEach(() => vi.unstubAllEnvs());

  it("comes from the build", async () => {
    vi.stubEnv("VITE_COMMIT", WEB);
    expect((await import("./commit")).WEB_COMMIT).toBe(WEB);
  });

  it("is unknown when unset, empty or not a hash", async () => {
    for (const v of [undefined, "", "main"]) {
      vi.resetModules();
      vi.stubEnv("VITE_COMMIT", v);
      expect((await import("./commit")).WEB_COMMIT).toBeNull();
    }
  });
});

describe("askServerCommit", () => {
  const ok = (commit: string | null): ProbeResult => ({ ok: true, version: "0", commit });
  const load = async () => ({
    ...(await import("./serverCommit")),
    setApiBase: (await import("../api/server")).setApiBase,
  });

  beforeEach(() => {
    vi.resetModules();
    vi.stubEnv("VITE_SERVER_PICKER", "1");
    vi.stubGlobal("location", { origin: "https://lofismusk.github.io" });
  });
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });

  it("asks once, and again after a change of server", async () => {
    const m = await load();
    const probe = vi.fn(async (base: string) => ok(base ? SERVER : WEB));
    expect(m.serverCommit()).toBeNull();
    await m.askServerCommit(probe);
    await m.askServerCommit(probe);
    expect(probe).toHaveBeenCalledTimes(1);
    expect(m.serverCommit()).toBe(WEB);

    m.setApiBase("https://c.example");
    // The old server's commit is not shown as the new one's.
    expect(m.serverCommit()).toBeNull();
    await m.askServerCommit(probe);
    expect(probe).toHaveBeenCalledTimes(2);
    expect(probe).toHaveBeenLastCalledWith(
      "https://c.example",
      "https://lofismusk.github.io",
    );
    expect(m.serverCommit()).toBe(SERVER);
  });

  it("stays unknown for an older or unreachable server, without asking again", async () => {
    for (const res of [ok(null), { ok: false, error: "Cannot reach" } as const]) {
      vi.resetModules();
      const m = await load();
      const probe = vi.fn(async () => res);
      await m.askServerCommit(probe);
      await m.askServerCommit(probe);
      expect(probe).toHaveBeenCalledTimes(1);
      expect(m.serverCommit()).toBeNull();
    }
  });

  it("drops a late answer of the previous server", async () => {
    const m = await load();
    let answer = (_: ProbeResult) => {};
    const slow = m.askServerCommit(() => new Promise((resolve) => (answer = resolve)));
    m.setApiBase("https://c.example");
    await m.askServerCommit(async () => ok(SERVER));
    answer(ok(WEB));
    await slow;
    expect(m.serverCommit()).toBe(SERVER);
  });
});
