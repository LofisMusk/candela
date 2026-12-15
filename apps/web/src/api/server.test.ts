import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiClient, memoryStore } from "./client";
import { flagOn, parseStoredServer, SERVER_KEY, showServerField } from "./server";
import { wsUrl } from "./serverUrl";

describe("parseStoredServer", () => {
  it("reads a stored choice, including the same origin", () => {
    expect(parseStoredServer('{"version":1,"url":"https://c.example"}')).toBe(
      "https://c.example",
    );
    expect(parseStoredServer('{"version":1,"url":""}')).toBe("");
  });

  it("ignores nothing, garbage and invalid URLs", () => {
    expect(parseStoredServer(null)).toBeNull();
    expect(parseStoredServer("{oops")).toBeNull();
    expect(parseStoredServer('{"url":5}')).toBeNull();
    expect(parseStoredServer('{"url":"http://insecure.example"}')).toBeNull();
  });
});

describe("flagOn", () => {
  it("reads the usual spellings of on", () => {
    for (const v of ["1", "true", "TRUE", " yes ", "on"]) expect(flagOn(v)).toBe(true);
  });

  it("is off when unset, empty or anything else", () => {
    for (const v of [undefined, "", "0", "false", "off", "no", true, 1])
      expect(flagOn(v)).toBe(false);
  });
});

describe("showServerField", () => {
  it("shows the Server row on the screens that ask for it, in a picker build", () => {
    expect(showServerField(true, true)).toBe(true);
    expect(showServerField(false, true)).toBe(false);
    expect(showServerField(undefined, true)).toBe(false);
  });

  it("never shows it without the picker (the app served by candela-server, dev)", () => {
    expect(showServerField(true, false)).toBe(false);
    expect(showServerField(undefined, false)).toBe(false);
  });

  it("follows the build flag, which is off unless set", () => {
    expect(showServerField(true)).toBe(false);
  });
});

/** A `localStorage` stand-in (the tests run in Node). */
function fakeStorage(initial: Record<string, string>): Storage {
  const m = new Map(Object.entries(initial));
  return {
    get length() {
      return m.size;
    },
    clear: () => m.clear(),
    getItem: (k) => m.get(k) ?? null,
    key: (i) => [...m.keys()][i] ?? null,
    removeItem: (k) => void m.delete(k),
    setItem: (k, v) => void m.set(k, String(v)),
  };
}

const STORED = JSON.stringify({ version: 1, url: "https://other.example" });

/** Loads `server.ts` afresh with this build's env and this device's storage. */
async function load(env: Record<string, string>, storage: Storage) {
  vi.resetModules();
  for (const [k, v] of Object.entries(env)) vi.stubEnv(k, v);
  vi.stubGlobal("localStorage", storage);
  return import("./server");
}

/** The URL of one request made through an ApiClient on `apiBase`. */
async function requestedUrl(apiBase: () => string): Promise<string> {
  const urls: string[] = [];
  const fetchImpl = (input: RequestInfo | URL) => {
    urls.push(String(input));
    return Promise.resolve(
      new Response("{}", { headers: { "Content-Type": "application/json" } }),
    );
  };
  const client = new ApiClient({
    baseUrl: apiBase,
    fetch: fetchImpl,
    store: memoryStore(),
  });
  await client.request("get", "/api/v1/healthz-test", undefined, { auth: false });
  return urls[0] ?? "";
}

describe("server choice without the picker (served by candela-server, dev)", () => {
  let storage: Storage;
  beforeEach(() => {
    storage = fakeStorage({ [SERVER_KEY]: STORED });
  });
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });

  it("is off by default and talks to the page's own origin", async () => {
    const s = await load({ VITE_SERVER_PICKER: "" }, storage);
    expect(s.SERVER_PICKER).toBe(false);
    expect(s.apiBase()).toBe("");
    expect(await requestedUrl(s.apiBase)).toBe("/api/v1/healthz-test");
    expect(wsUrl(s.apiBase(), "https://example.com/chart")).toBe(
      "wss://example.com/api/v1/ws",
    );
  });

  it("ignores a stored server and the build default, and keeps the stored choice", async () => {
    const s = await load(
      { VITE_SERVER_PICKER: "", VITE_DEFAULT_SERVER_URL: "https://default.example" },
      storage,
    );
    expect(s.apiBase()).toBe("");
    s.setApiBase("https://third.example");
    expect(s.apiBase()).toBe("");
    expect(storage.getItem(SERVER_KEY)).toBe(STORED);
    expect(s.serverKey("candela.paper.v1")).toBe("candela.paper.v1");
  });
});

describe("server choice with the picker (the GitHub Pages copy)", () => {
  afterEach(() => {
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
  });

  it("uses the stored server", async () => {
    const s = await load(
      { VITE_SERVER_PICKER: "true" },
      fakeStorage({ [SERVER_KEY]: STORED }),
    );
    expect(s.SERVER_PICKER).toBe(true);
    expect(s.apiBase()).toBe("https://other.example");
    expect(await requestedUrl(s.apiBase)).toBe(
      "https://other.example/api/v1/healthz-test",
    );
    expect(s.serverKey("candela.paper.v1")).toBe(
      "candela.paper.v1@https://other.example",
    );
  });

  it("falls back to the build default and stores a new choice", async () => {
    const storage = fakeStorage({});
    const s = await load(
      { VITE_SERVER_PICKER: "1", VITE_DEFAULT_SERVER_URL: "https://default.example" },
      storage,
    );
    expect(s.apiBase()).toBe("https://default.example");
    s.setApiBase("https://third.example");
    expect(s.apiBase()).toBe("https://third.example");
    expect(parseStoredServer(storage.getItem(SERVER_KEY))).toBe("https://third.example");
  });
});
