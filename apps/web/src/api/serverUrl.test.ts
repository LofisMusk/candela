import { describe, expect, it } from "vitest";
import {
  isLocalHost,
  normalizeServerUrl,
  probeServer,
  scopedKey,
  serverLabel,
  wsUrl,
} from "./serverUrl";

const ok = (url: string) => ({ ok: true, url });
const PAGES = "https://lofismusk.github.io";

describe("normalizeServerUrl", () => {
  it("keeps empty as the same origin", () => {
    expect(normalizeServerUrl("")).toEqual(ok(""));
    expect(normalizeServerUrl("   ")).toEqual(ok(""));
  });

  it("adds https://, or http:// for localhost", () => {
    expect(normalizeServerUrl("candela.duckdns.org")).toEqual(
      ok("https://candela.duckdns.org"),
    );
    expect(normalizeServerUrl("localhost:8080")).toEqual(ok("http://localhost:8080"));
    expect(normalizeServerUrl("127.0.0.1:8080")).toEqual(ok("http://127.0.0.1:8080"));
  });

  it("normalises case, trailing slashes and pasted API paths", () => {
    expect(normalizeServerUrl(" HTTPS://Candela.DuckDNS.org/ ")).toEqual(
      ok("https://candela.duckdns.org"),
    );
    expect(normalizeServerUrl("https://candela.duckdns.org/healthz")).toEqual(
      ok("https://candela.duckdns.org"),
    );
    expect(normalizeServerUrl("https://candela.duckdns.org/api/v1/")).toEqual(
      ok("https://candela.duckdns.org"),
    );
    expect(normalizeServerUrl("https://h.example/x?y=1#z")).toEqual(
      ok("https://h.example/x"),
    );
  });

  it("keeps ports and path prefixes", () => {
    expect(normalizeServerUrl("https://h.example:8443/candela-api/")).toEqual(
      ok("https://h.example:8443/candela-api"),
    );
    // Default ports disappear.
    expect(normalizeServerUrl("https://h.example:443")).toEqual(ok("https://h.example"));
  });

  it("refuses plain http except on localhost", () => {
    expect(normalizeServerUrl("http://candela.duckdns.org").ok).toBe(false);
    expect(normalizeServerUrl("http://192.168.1.10:8080").ok).toBe(false);
    expect(normalizeServerUrl("http://localhost:8080")).toEqual(
      ok("http://localhost:8080"),
    );
    expect(normalizeServerUrl("http://candela.localhost")).toEqual(
      ok("http://candela.localhost"),
    );
    expect(normalizeServerUrl("http://[::1]:8080")).toEqual(ok("http://[::1]:8080"));
  });

  it("refuses other schemes, credentials and garbage", () => {
    expect(normalizeServerUrl("ftp://h.example").ok).toBe(false);
    expect(normalizeServerUrl("javascript:alert(1)").ok).toBe(false);
    expect(normalizeServerUrl("https://user:pw@h.example").ok).toBe(false);
    expect(normalizeServerUrl("https://exa mple.org").ok).toBe(false);
    expect(normalizeServerUrl("http://[bad").ok).toBe(false);
  });
});

describe("isLocalHost", () => {
  it("knows loopback names", () => {
    expect(isLocalHost("localhost")).toBe(true);
    expect(isLocalHost("127.0.0.1")).toBe(true);
    expect(isLocalHost("[::1]")).toBe(true);
    expect(isLocalHost("app.localhost")).toBe(true);
    expect(isLocalHost("localhost.example.com")).toBe(false);
    expect(isLocalHost("10.0.0.1")).toBe(false);
  });
});

describe("wsUrl", () => {
  it("uses the page's host for the same origin", () => {
    expect(wsUrl("", "https://candela.example/settings")).toBe(
      "wss://candela.example/api/v1/ws",
    );
    expect(wsUrl("", "http://localhost:5173/")).toBe("ws://localhost:5173/api/v1/ws");
  });

  it("uses the chosen server, keeping a path prefix", () => {
    expect(wsUrl("https://candela.duckdns.org", `${PAGES}/candela/`)).toBe(
      "wss://candela.duckdns.org/api/v1/ws",
    );
    expect(wsUrl("http://localhost:8080", `${PAGES}/candela/`)).toBe(
      "ws://localhost:8080/api/v1/ws",
    );
    expect(wsUrl("https://h.example/sub", PAGES)).toBe("wss://h.example/sub/api/v1/ws");
  });
});

describe("serverLabel", () => {
  it("shows host and path", () => {
    expect(serverLabel("https://candela.duckdns.org", PAGES)).toBe("candela.duckdns.org");
    expect(serverLabel("https://h.example:8443/x", PAGES)).toBe("h.example:8443/x");
    expect(serverLabel("", "https://candela.example")).toBe("candela.example");
  });
});

describe("scopedKey", () => {
  it("keeps the plain key for the same origin and scopes other servers", () => {
    expect(scopedKey("candela.paper.v1", "")).toBe("candela.paper.v1");
    expect(scopedKey("candela.paper.v1", "https://a.example")).toBe(
      "candela.paper.v1@https://a.example",
    );
    expect(scopedKey("k", "https://a.example")).not.toBe(
      scopedKey("k", "https://b.example"),
    );
  });
});

describe("probeServer", () => {
  const respond =
    (body: unknown, status = 200): typeof fetch =>
    async () =>
      new Response(typeof body === "string" ? body : JSON.stringify(body), { status });

  it("accepts a Candela health check", async () => {
    const seen: string[] = [];
    const fetchImpl: typeof fetch = async (input) => {
      seen.push(String(input));
      return new Response(JSON.stringify({ status: "ok", version: "0.1.0" }));
    };
    expect(await probeServer("https://c.example", PAGES, fetchImpl)).toEqual({
      ok: true,
      version: "0.1.0",
      commit: null,
    });
    expect(seen).toEqual(["https://c.example/healthz"]);
  });

  it("reads the server's commit when it reports a valid one", async () => {
    const commit = "5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f80";
    for (const [reported, expected] of [
      [commit, commit],
      [null, null],
      ["main", null],
      [5, null],
    ])
      expect(
        await probeServer(
          "https://c.example",
          PAGES,
          respond({ status: "ok", version: "0.1.0", commit: reported }),
        ),
      ).toEqual({ ok: true, version: "0.1.0", commit: expected });
  });

  it("probes the same origin with a relative path", async () => {
    const seen: string[] = [];
    await probeServer("", PAGES, async (input) => {
      seen.push(String(input));
      return new Response("{}");
    });
    expect(seen).toEqual(["/healthz"]);
  });

  it("explains network and CORS failures", async () => {
    const res = await probeServer("https://c.example", PAGES, async () => {
      throw new TypeError("Failed to fetch");
    });
    expect(res.ok).toBe(false);
    if (!res.ok) {
      expect(res.error).toContain("Cannot reach c.example");
      expect(res.error).toContain("lofismusk.github.io");
      expect(res.error).toContain("CANDELA_CORS_ORIGINS");
    }
  });

  it("recognises something that is not Candela", async () => {
    for (const fetchImpl of [
      respond("<!doctype html>"),
      respond({ status: "ok" }, 404),
      respond({ hello: 1 }),
    ]) {
      const res = await probeServer("https://c.example", PAGES, fetchImpl);
      expect(res).toEqual({
        ok: false,
        error: "c.example does not look like a Candela server.",
      });
    }
  });

  it("gives up after the timeout", async () => {
    const hang: typeof fetch = (_i, init) =>
      new Promise((_, reject) =>
        init?.signal?.addEventListener("abort", () => reject(new Error("aborted"))),
      );
    const res = await probeServer("https://c.example", PAGES, hang, 10);
    expect(res).toEqual({ ok: false, error: "c.example did not answer in time." });
  });
});
