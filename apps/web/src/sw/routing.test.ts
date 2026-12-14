import { describe, expect, it } from "vitest";
import { cacheName, routeRequest, shellUrl, staleCaches } from "./routing";

const origin = "https://candela.example";
const precache = new Set([
  "/index.html",
  "/assets/index-abc.js",
  "/assets/candela_wasm_bg-1.wasm",
]);
const get = (path: string, mode = "cors") => ({
  method: "GET",
  url: origin + path,
  mode,
});

describe("routeRequest", () => {
  it("never touches the API or the health check", () => {
    expect(routeRequest(get("/api/v1/bars?symbol=X"), origin, precache)).toBe("network");
    expect(routeRequest(get("/api"), origin, precache)).toBe("network");
    expect(routeRequest(get("/api/v1/ws", "websocket"), origin, precache)).toBe(
      "network",
    );
    expect(routeRequest(get("/healthz", "navigate"), origin, precache)).toBe("network");
    expect(routeRequest(get("/api/v1/openapi.json", "navigate"), origin, precache)).toBe(
      "network",
    );
  });

  it("leaves non-GET and other origins alone", () => {
    expect(
      routeRequest({ ...get("/assets/index-abc.js"), method: "POST" }, origin, precache),
    ).toBe("network");
    expect(
      routeRequest(
        { method: "GET", url: "https://cdn.example/assets/index-abc.js", mode: "cors" },
        origin,
        precache,
      ),
    ).toBe("network");
  });

  it("serves precached files, including the chart engine", () => {
    expect(routeRequest(get("/assets/index-abc.js"), origin, precache)).toBe("precache");
    expect(routeRequest(get("/assets/candela_wasm_bg-1.wasm"), origin, precache)).toBe(
      "precache",
    );
    expect(routeRequest(get("/assets/index-abc.js?v=1"), origin, precache)).toBe(
      "precache",
    );
  });

  it("answers every app navigation with the shell", () => {
    expect(routeRequest(get("/", "navigate"), origin, precache)).toBe("shell");
    expect(routeRequest(get("/login?next=%2F", "navigate"), origin, precache)).toBe(
      "shell",
    );
    expect(routeRequest(get("/reset-password#token", "navigate"), origin, precache)).toBe(
      "shell",
    );
  });

  it("tries the caches for hashed assets of another version", () => {
    expect(routeRequest(get("/assets/old-123.js"), origin, precache)).toBe("asset");
    expect(routeRequest(get("/robots.txt"), origin, precache)).toBe("network");
  });
});

describe("staleCaches", () => {
  it("deletes only our other versions", () => {
    const current = cacheName("bbb");
    expect(
      staleCaches(
        [cacheName("aaa"), current, "someone-else", "candela-shell-old"],
        current,
      ),
    ).toEqual([cacheName("aaa"), "candela-shell-old"]);
  });
});

describe("routeRequest under a base path", () => {
  const base = "/candela/";
  const pre = new Set(["/candela/index.html", "/candela/assets/index-abc.js"]);
  it("serves the shell only for navigations inside the app", () => {
    expect(routeRequest(get("/candela/settings", "navigate"), origin, pre, base)).toBe(
      "shell",
    );
    expect(routeRequest(get("/candela", "navigate"), origin, pre, base)).toBe("shell");
    expect(routeRequest(get("/other/page", "navigate"), origin, pre, base)).toBe(
      "network",
    );
    expect(routeRequest(get("/candela/assets/index-abc.js"), origin, pre, base)).toBe(
      "precache",
    );
    expect(routeRequest(get("/candela/assets/old-1.js"), origin, pre, base)).toBe(
      "asset",
    );
    expect(routeRequest(get("/assets/old-1.js"), origin, pre, base)).toBe("network");
    expect(shellUrl(base)).toBe("/candela/index.html");
    expect(shellUrl()).toBe("/index.html");
  });
});
