import { describe, expect, it, vi } from "vitest";
import { authApi } from "./auth";
import { ApiClient, memoryStore, type LockFn, type TokenStore } from "./client";
import { ApiError } from "./errors";
import type { TokenResponse, User } from "./types";

const USER: User = {
  id: "00000000-0000-4000-8000-000000000001",
  email: "trader@example.com",
  username: "trader_1",
  email_verified: true,
  has_password: true,
  created_at: 1765000000000,
};

function json(status: number, body: unknown, headers: Record<string, string> = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json", ...headers },
  });
}

function problem(status: number, code: string, extra: Record<string, unknown> = {}) {
  return json(status, { type: "about:blank", title: code, status, code, ...extra });
}

/**
 * A fake server with the real rotation rules: each refresh token works once,
 * replaying a rotated one revokes the session, and `/me` needs a live access token.
 */
class FakeServer {
  private seq = 0;
  validRefresh: string | null = null;
  rotated = new Set<string>();
  validAccess = new Set<string>();
  revoked = false;
  refreshCalls = 0;
  refreshDelayMs = 0;
  /** Overrides the next refresh response. */
  nextRefresh: (() => Response | Promise<Response>) | null = null;
  requests: {
    path: string;
    auth: string | null;
    body: unknown;
    contentType?: string | null;
  }[] = [];

  issue(): TokenResponse {
    this.seq += 1;
    const access = `access-${this.seq}`;
    const refresh = `refresh-${this.seq}`;
    this.validAccess.add(access);
    if (this.validRefresh) this.rotated.add(this.validRefresh);
    this.validRefresh = refresh;
    return {
      access_token: access,
      token_type: "Bearer",
      expires_in: 900,
      refresh_token: refresh,
      refresh_expires_in: 2592000,
      user: USER,
    };
  }

  /** Expires every access token (as after 15 minutes). */
  expireAccess() {
    this.validAccess.clear();
  }

  fetch: typeof fetch = async (input, init) => {
    const url = typeof input === "string" ? input : input.toString();
    const path = new URL(url, "http://candela.test").pathname;
    const headers = new Headers(init?.headers);
    const body: unknown =
      init?.body instanceof FormData
        ? init.body
        : init?.body
          ? JSON.parse(String(init.body))
          : undefined;
    const auth = headers.get("Authorization");
    this.requests.push({ path, auth, body, contentType: headers.get("Content-Type") });

    switch (path) {
      case "/api/v1/auth/login": {
        const { password } = body as { password: string };
        if (password !== "correct horse") return problem(401, "invalid_credentials");
        return json(200, this.issue());
      }
      case "/api/v1/auth/refresh": {
        this.refreshCalls += 1;
        if (this.refreshDelayMs)
          await new Promise((r) => setTimeout(r, this.refreshDelayMs));
        const override = this.nextRefresh;
        this.nextRefresh = null;
        if (override) return override();
        const { refresh_token } = body as { refresh_token: string };
        if (this.rotated.has(refresh_token)) {
          // Reuse detection: the whole session dies.
          this.revoked = true;
          this.validRefresh = null;
          return problem(401, "invalid_token");
        }
        if (this.revoked || refresh_token !== this.validRefresh) {
          return problem(401, "invalid_token");
        }
        return json(200, this.issue());
      }
      case "/api/v1/auth/logout":
        this.validRefresh = null;
        return new Response(null, { status: 204 });
      case "/api/v1/auth/me": {
        const token = auth?.replace(/^Bearer /, "") ?? "";
        if (!this.validAccess.has(token)) return problem(401, "unauthorized");
        return json(200, USER);
      }
      case "/api/v1/files":
      case "/api/v1/files/1": {
        const token = auth?.replace(/^Bearer /, "") ?? "";
        if (!this.validAccess.has(token)) return problem(401, "unauthorized");
        if (path === "/api/v1/files/1")
          return new Response(new Uint8Array([137, 80, 78, 71]), {
            status: 200,
            headers: { "Content-Type": "image/png" },
          });
        const file = (body as FormData).get("file") as File;
        if (file.size > 3) return problem(413, "too_large", { detail: "Max 3 bytes" });
        return json(201, { name: file.name, size: file.size });
      }
      default:
        return problem(404, "not_found");
    }
  };
}

/** Exclusive lock shared by several clients, standing in for navigator.locks across tabs. */
function sharedLock(): LockFn {
  let tail: Promise<unknown> = Promise.resolve();
  return <T>(_name: string, fn: () => Promise<T>) => {
    const run = tail.then(fn, fn);
    tail = run.catch(() => undefined);
    return run;
  };
}

function setup(opts: { store?: TokenStore; lock?: LockFn; now?: () => number } = {}) {
  const server = new FakeServer();
  const store = opts.store ?? memoryStore();
  const client = new ApiClient({
    fetch: server.fetch,
    store,
    lock: opts.lock,
    now: opts.now,
  });
  return { server, store, client, auth: authApi(client) };
}

describe("ApiClient tokens", () => {
  it("keeps the access token in memory and persists only the refresh token", async () => {
    const { server, store, client, auth } = setup();
    const user = await auth.login("trader_1", "correct horse");
    expect(user).toEqual(USER);
    expect(store.get()).toBe("refresh-1");

    await auth.me();
    const me = server.requests.at(-1);
    expect(me?.path).toBe("/api/v1/auth/me");
    expect(me?.auth).toBe("Bearer access-1");
    expect(client.hasStoredSession()).toBe(true);
  });

  it("resumes a stored session by refreshing before the first request", async () => {
    const { server, store, auth } = setup();
    server.issue(); // a session from a previous page load
    store.set("refresh-1");

    await expect(auth.me()).resolves.toEqual(USER);
    expect(server.refreshCalls).toBe(1);
    expect(store.get()).toBe("refresh-2");
    expect(server.requests.map((r) => r.path)).toEqual([
      "/api/v1/auth/refresh",
      "/api/v1/auth/me",
    ]);
  });

  it("refreshes once on 401 and retries the request with the new token", async () => {
    const { server, store, auth } = setup();
    await auth.login("trader_1", "correct horse");
    server.expireAccess();

    await expect(auth.me()).resolves.toEqual(USER);
    expect(server.refreshCalls).toBe(1);
    expect(store.get()).toBe("refresh-2");
    expect(server.requests.at(-1)?.auth).toBe("Bearer access-2");
  });

  it("runs a single refresh for concurrent 401s", async () => {
    const { server, auth } = setup();
    await auth.login("trader_1", "correct horse");
    server.expireAccess();
    server.refreshDelayMs = 5;

    const results = await Promise.all([auth.me(), auth.me(), auth.me(), auth.me()]);
    expect(results).toEqual([USER, USER, USER, USER]);
    expect(server.refreshCalls).toBe(1);
    expect(server.revoked).toBe(false);
  });

  it("runs a single refresh for concurrent requests without an access token", async () => {
    const { server, store, auth } = setup();
    server.issue();
    store.set("refresh-1");

    await Promise.all([auth.me(), auth.me(), auth.me()]);
    expect(server.refreshCalls).toBe(1);
  });

  it("refreshes ahead of expiry", async () => {
    let now = 1_000_000;
    const { server, auth } = setup({ now: () => now });
    await auth.login("trader_1", "correct horse");

    now += 60_000;
    await auth.me();
    expect(server.refreshCalls).toBe(0);

    now += 900_000 - 60_000 - 10_000; // 10 s before expiry: inside the margin
    await auth.me();
    expect(server.refreshCalls).toBe(1);
  });

  it("clears the session when the refresh token is rejected", async () => {
    const { server, store, client, auth } = setup();
    const seen: (User | null)[] = [];
    client.onSession((u) => seen.push(u));
    await auth.login("trader_1", "correct horse");
    server.expireAccess();
    server.nextRefresh = () => problem(401, "invalid_token");

    const err = await auth.me().catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).code).toBe("unauthorized");
    expect(store.get()).toBeNull();
    expect(seen).toEqual([USER, null]);
  });

  it("keeps the session on transient refresh failures", async () => {
    const { server, store, auth } = setup();
    await auth.login("trader_1", "correct horse");
    server.expireAccess();

    server.nextRefresh = () => problem(429, "rate_limited");
    await expect(auth.me()).rejects.toMatchObject({ code: "rate_limited" });
    expect(store.get()).toBe("refresh-1");

    server.nextRefresh = () => Promise.reject(new TypeError("Failed to fetch"));
    await expect(auth.me()).rejects.toMatchObject({ code: "network", status: 0 });
    expect(store.get()).toBe("refresh-1");

    // Recovers once the server answers again.
    await expect(auth.me()).resolves.toEqual(USER);
    expect(store.get()).toBe("refresh-2");
  });

  it("never replays a rotated refresh token across tabs sharing storage", async () => {
    const store = memoryStore();
    const lock = sharedLock();
    const server = new FakeServer();
    const tabA = new ApiClient({ fetch: server.fetch, store, lock });
    const tabB = new ApiClient({ fetch: server.fetch, store, lock });
    await authApi(tabA).login("trader_1", "correct horse");
    server.refreshDelayMs = 5;

    // Tab B has no access token yet; tab A's expires at the same moment.
    server.expireAccess();
    const [a, b] = await Promise.all([authApi(tabA).me(), authApi(tabB).me()]);
    expect([a, b]).toEqual([USER, USER]);
    expect(server.revoked).toBe(false);
    expect(server.refreshCalls).toBe(2);
    expect(store.get()).toBe("refresh-3");
  });

  it("signs out when another tab already signed out", async () => {
    const { server, store, client, auth } = setup();
    await auth.login("trader_1", "correct horse");
    server.expireAccess();
    store.clear(); // the other tab's logout

    await expect(auth.me()).rejects.toMatchObject({ code: "unauthorized" });
    expect(server.refreshCalls).toBe(0);
    expect(client.hasStoredSession()).toBe(false);
  });
});

describe("ApiClient requests", () => {
  it("does not send or refresh tokens for unauthenticated calls", async () => {
    const { server, auth } = setup();
    await auth.login("trader_1", "correct horse");

    const err = await auth.login("trader_1", "wrong").catch((e: unknown) => e);
    expect(err).toMatchObject({ status: 401, code: "invalid_credentials" });
    expect(server.requests.at(-1)?.auth).toBeNull();
    expect(server.refreshCalls).toBe(0);
  });

  it("parses problem documents with field errors and Retry-After", async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(
        problem(422, "validation_failed", {
          errors: [{ field: "username", message: "too short" }],
        }),
      )
      .mockResolvedValueOnce(problem(429, "rate_limited"))
      .mockResolvedValueOnce(
        new Response(JSON.stringify({ code: "rate_limited", title: "Slow down" }), {
          status: 429,
          headers: { "Retry-After": "42" },
        }),
      )
      .mockResolvedValueOnce(problem(502, "provider_error", { provider: "YAHOO" }))
      .mockResolvedValueOnce(new Response("<html>Bad gateway</html>", { status: 502 }));
    const auth = authApi(new ApiClient({ fetch: fetchMock, store: memoryStore() }));

    await expect(auth.register("a@b.c", "x", "password1")).rejects.toMatchObject({
      status: 422,
      code: "validation_failed",
      fieldErrors: [{ field: "username", message: "too short" }],
    });
    await expect(auth.forgotPassword("a@b.c")).rejects.toMatchObject({
      code: "rate_limited",
      retryAfter: undefined,
    });
    await expect(auth.forgotPassword("a@b.c")).rejects.toMatchObject({
      code: "rate_limited",
      retryAfter: 42,
      message: "Slow down",
    });
    await expect(auth.forgotPassword("a@b.c")).rejects.toMatchObject({
      code: "provider_error",
      provider: "YAHOO",
    });
    await expect(auth.forgotPassword("a@b.c")).rejects.toMatchObject({
      status: 502,
      code: "internal",
    });
  });

  it("returns undefined for 204 and JSON bodies otherwise", async () => {
    const fetchMock = vi
      .fn<typeof fetch>()
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(json(202, { message: "sent" }));
    const auth = authApi(new ApiClient({ fetch: fetchMock, store: memoryStore() }));

    await expect(auth.verifyEmail("t")).resolves.toBeUndefined();
    await expect(auth.resendVerification("a@b.c")).resolves.toEqual({ message: "sent" });
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe("/api/v1/auth/verify-email");
    expect(init?.method).toBe("POST");
    expect(init?.body).toBe(JSON.stringify({ token: "t" }));
  });

  it("logout revokes the refresh token and clears the session even if the call fails", async () => {
    const { server, store, auth } = setup();
    await auth.login("trader_1", "correct horse");
    await auth.logout();
    expect(server.requests.at(-1)).toMatchObject({
      path: "/api/v1/auth/logout",
      body: { refresh_token: "refresh-1" },
    });
    expect(store.get()).toBeNull();

    const failing = new ApiClient({
      fetch: () => Promise.reject(new TypeError("offline")),
      store: memoryStore("refresh-9"),
    });
    await expect(authApi(failing).logout()).resolves.toBeUndefined();
    expect(failing.hasStoredSession()).toBe(false);
  });
});

describe("ApiClient binary transfers", () => {
  it("sends FormData as multipart and downloads blobs with the token", async () => {
    const { server, client, auth } = setup();
    await auth.login("trader_1", "correct horse");
    server.expireAccess(); // the download refreshes once on 401 too

    const blob = await client.blob("/api/v1/files/1");
    expect(blob.type).toBe("image/png");
    expect(new Uint8Array(await blob.arrayBuffer())).toEqual(
      new Uint8Array([137, 80, 78, 71]),
    );
    expect(server.refreshCalls).toBe(1);

    const form = new FormData();
    form.append("file", new File([new Uint8Array([1, 2])], "a.png"));
    await expect(client.request("post", "/api/v1/files", form)).resolves.toEqual({
      name: "a.png",
      size: 2,
    });
    const sent = server.requests.at(-1);
    expect(sent?.auth).toMatch(/^Bearer access-/);
    // No JSON Content-Type: fetch sets multipart/form-data with the boundary.
    expect(sent?.contentType).toBeNull();

    const big = new FormData();
    big.append("file", new File([new Uint8Array(4)], "b.png"));
    await expect(client.request("post", "/api/v1/files", big)).rejects.toMatchObject({
      status: 413,
      code: "too_large",
      detail: "Max 3 bytes",
    });
  });
});

describe("exchange (conditional requests)", () => {
  function client(respond: (headers: Headers) => Response) {
    const seen: Headers[] = [];
    const c = new ApiClient({
      store: memoryStore(),
      lock: (_name, fn) => fn(),
      fetch: async (_input, init) => {
        const h = new Headers(init?.headers);
        seen.push(h);
        return respond(h);
      },
    });
    c.setSession({
      access_token: "a",
      token_type: "Bearer",
      expires_in: 900,
      refresh_token: "r",
      refresh_expires_in: 2592000,
      user: USER,
    });
    return { c, seen };
  }

  it("sends extra headers and passes 304 through without a body", async () => {
    const { c, seen } = client((h) =>
      h.get("If-None-Match") === '"3"'
        ? new Response(null, { status: 304, headers: { ETag: '"3"' } })
        : json(200, { version: 4 }, { ETag: '"4"' }),
    );
    const res = await c.exchange("get", "/api/v1/drawings/X%3AY", undefined, {
      headers: { "If-None-Match": '"3"' },
    });
    expect(res).toEqual({ status: 304, body: undefined, etag: '"3"' });
    expect(seen[0]!.get("Authorization")).toBe("Bearer a");
    expect(seen[0]!.get("Accept")).toBe("application/json");
    const fresh = await c.exchange("get", "/api/v1/drawings/X%3AY");
    expect(fresh).toEqual({ status: 200, body: { version: 4 }, etag: '"4"' });
  });

  it("throws other non-2xx answers as ApiError, and request() still rejects 304", async () => {
    const { c } = client((h) =>
      h.get("If-Match")
        ? problem(412, "version_conflict")
        : new Response(null, { status: 304 }),
    );
    await expect(
      c.exchange("put", "/x", { drawings: [] }, { headers: { "If-Match": '"1"' } }),
    ).rejects.toMatchObject({ status: 412, code: "version_conflict" });
    await expect(c.request("get", "/x")).rejects.toBeInstanceOf(ApiError);
  });
});
