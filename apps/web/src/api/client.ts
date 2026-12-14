// Typed fetch wrapper for /api/v1 with the token flow from docs/api-auth.md:
//
// - The access token (JWT, 15 min) lives only in memory.
// - The refresh token is persisted (TokenStore, localStorage by default) so a
//   reload or a new tab can resume the session. It is single-use: every refresh
//   returns a new pair and the stored token is replaced.
// - Replaying a rotated refresh token revokes the session on the server, so
//   refreshes never overlap: one in-flight refresh per tab (shared promise) and
//   a Web Lock across tabs. Inside the lock the token is re-read from storage,
//   so a tab that waited uses the token the previous holder just stored.
// - A request without a fresh access token refreshes first; a 401 triggers one
//   refresh and one retry.
import { ApiError } from "./errors";
import type {
  HttpMethod,
  PathsWith,
  RequestBody,
  ResponseBody,
  TokenResponse,
  User,
} from "./types";

/** Where the refresh token is kept between page loads. */
export interface TokenStore {
  get(): string | null;
  set(token: string): void;
  clear(): void;
}

/** Runs `fn` while holding the named lock (exclusive across tabs). */
export type LockFn = <T>(name: string, fn: () => Promise<T>) => Promise<T>;

export interface ApiClientOptions {
  /**
   * Base URL of the server ("" = same origin), or a function read on every
   * request so the app can switch servers (src/api/server.ts `apiBase`).
   */
  baseUrl?: string | (() => string);
  fetch?: typeof fetch;
  store?: TokenStore;
  lock?: LockFn;
  /** Clock in epoch ms; injectable for tests. */
  now?: () => number;
}

export interface RequestOptions {
  /** Send the access token (default true). Auth endpoints pass false. */
  auth?: boolean;
  signal?: AbortSignal;
  /** Extra request headers (e.g. `If-Match`). */
  headers?: Record<string, string>;
}

/** A response of `exchange`: the status, the parsed JSON body and the `ETag`. */
export interface Exchange<T> {
  status: number;
  /** Absent for 204 and 304. */
  body: T | undefined;
  etag: string | null;
}

export type SessionListener = (user: User | null) => void;

export const REFRESH_TOKEN_KEY = "candela.refresh_token";
export const REFRESH_LOCK = "candela.auth.refresh";
const REFRESH_PATH = "/api/v1/auth/refresh";
/** Refresh this long before the access token expires, to absorb clock skew and latency. */
const EXPIRY_MARGIN_MS = 30_000;

export class ApiClient {
  private readonly baseUrl: () => string;
  private readonly fetchImpl: typeof fetch;
  private readonly store: TokenStore;
  private readonly lock: LockFn;
  private readonly now: () => number;

  private access: { token: string; expiresAt: number } | null = null;
  private refreshing: Promise<boolean> | null = null;
  private readonly listeners = new Set<SessionListener>();

  constructor(options: ApiClientOptions = {}) {
    const base = options.baseUrl ?? "";
    this.baseUrl = typeof base === "function" ? base : () => base;
    this.fetchImpl = options.fetch ?? ((input, init) => globalThis.fetch(input, init));
    this.store = options.store ?? localStorageStore();
    this.lock = options.lock ?? webLock;
    this.now = options.now ?? Date.now;
  }

  /** True when a refresh token is stored, i.e. a session can probably be resumed. */
  hasStoredSession(): boolean {
    return this.store.get() !== null;
  }

  /** Called with the user after every login/refresh and with null on sign-out. */
  onSession(listener: SessionListener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Adopts a token pair from `/auth/login` or `/auth/refresh`. */
  setSession(tokens: TokenResponse): void {
    this.access = {
      token: tokens.access_token,
      expiresAt: this.now() + tokens.expires_in * 1000,
    };
    this.store.set(tokens.refresh_token);
    this.emit(tokens.user);
  }

  /** Forgets both tokens (sign-out, or the server rejected the refresh token). */
  clearSession(): void {
    this.store.clear();
    this.dropAccessToken();
  }

  /** Forgets the access token but leaves storage alone (e.g. another tab signed out). */
  dropAccessToken(): void {
    this.access = null;
    this.emit(null);
  }

  /** The stored refresh token (for logout). */
  refreshToken(): string | null {
    return this.store.get();
  }

  /**
   * Gets a new token pair. Concurrent callers share one request. Resolves to
   * false when there is no usable session (and clears it); throws ApiError for
   * transient failures (network, 429, 5xx), keeping the session.
   */
  refresh(): Promise<boolean> {
    this.refreshing ??= this.lock(REFRESH_LOCK, () => this.runRefresh()).finally(() => {
      this.refreshing = null;
    });
    return this.refreshing;
  }

  private async runRefresh(): Promise<boolean> {
    // Re-read under the lock: another tab may have rotated it while we waited.
    const token = this.store.get();
    if (token === null) {
      this.dropAccessToken();
      return false;
    }
    const res = await this.send("post", REFRESH_PATH, { refresh_token: token });
    if (res.ok) {
      this.setSession((await res.json()) as TokenResponse);
      return true;
    }
    if (res.status === 401 || res.status === 403) {
      // invalid_token: expired, revoked or reused. The session is gone.
      if (this.store.get() === token) this.store.clear();
      this.dropAccessToken();
      return false;
    }
    throw await ApiError.fromResponse(res);
  }

  /**
   * A valid access token and its expiry (epoch ms), refreshing first if needed.
   * For the WebSocket `auth` message, where fetch's automatic handling does not apply.
   */
  async accessToken(): Promise<{ token: string; expiresAt: number }> {
    if (this.freshAccessToken() === null && !(await this.refresh())) throw notSignedIn();
    if (this.access === null) throw notSignedIn();
    return { ...this.access };
  }

  private freshAccessToken(): string | null {
    if (this.access && this.access.expiresAt - EXPIRY_MARGIN_MS > this.now()) {
      return this.access.token;
    }
    return null;
  }

  /** Untyped core; prefer `get`/`post`/... below. A `FormData` body is sent as multipart. */
  async request<T>(
    method: HttpMethod,
    path: string,
    body?: unknown,
    options: RequestOptions = {},
  ): Promise<T> {
    const res = await this.fetch(method, path, body, options);
    if (res.status === 204) return undefined as T;
    const text = await res.text();
    return (text ? JSON.parse(text) : undefined) as T;
  }

  /**
   * Like `request`, but also returns the status and `ETag`, and treats `304 Not
   * Modified` (an answer to `If-None-Match`) as a success without a body.
   */
  async exchange<T>(
    method: HttpMethod,
    path: string,
    body?: unknown,
    options: RequestOptions = {},
  ): Promise<Exchange<T>> {
    const res = await this.fetch(method, path, body, options, "application/json", true);
    const etag = res.headers.get("ETag");
    if (res.status === 204 || res.status === 304)
      return { status: res.status, body: undefined, etag };
    const text = await res.text();
    return { status: res.status, body: text ? (JSON.parse(text) as T) : undefined, etag };
  }

  /**
   * A binary download (e.g. a journal attachment) with the access token, which
   * `<img src>` cannot send. Errors are `ApiError`s like `request`.
   */
  async blob(path: string, options: RequestOptions = {}): Promise<Blob> {
    const res = await this.fetch("get", path, undefined, options, "*/*");
    return res.blob();
  }

  /** Sends with the access token, refreshing once on 401; throws `ApiError` unless 2xx. */
  private async fetch(
    method: HttpMethod,
    path: string,
    body: unknown,
    options: RequestOptions,
    accept = "application/json",
    notModifiedOk = false,
  ): Promise<Response> {
    const auth = options.auth ?? true;
    let token: string | null = null;
    if (auth) {
      token = this.freshAccessToken();
      if (token === null) {
        if (!(await this.refresh())) throw notSignedIn();
        token = this.access?.token ?? null;
      }
    }

    let res = await this.send(
      method,
      path,
      body,
      token,
      options.signal,
      accept,
      options.headers,
    );

    if (auth && res.status === 401) {
      // Token rejected (expired early, server restarted with new keys, ...).
      // Refresh unless a concurrent caller already did, then retry once.
      const current = this.access?.token ?? null;
      const refreshed =
        current !== null && current !== token ? true : await this.refresh();
      if (!refreshed) throw notSignedIn();
      res = await this.send(
        method,
        path,
        body,
        this.access?.token ?? null,
        options.signal,
        accept,
        options.headers,
      );
    }

    if (!res.ok && !(notModifiedOk && res.status === 304))
      throw await ApiError.fromResponse(res);
    return res;
  }

  get<P extends PathsWith<"get">>(
    path: P,
    options?: RequestOptions,
  ): Promise<ResponseBody<"get", P>> {
    return this.request("get", path, undefined, options);
  }

  post<P extends PathsWith<"post">>(
    path: P,
    body: RequestBody<"post", P>,
    options?: RequestOptions,
  ): Promise<ResponseBody<"post", P>> {
    return this.request("post", path, body, options);
  }

  put<P extends PathsWith<"put">>(
    path: P,
    body: RequestBody<"put", P>,
    options?: RequestOptions,
  ): Promise<ResponseBody<"put", P>> {
    return this.request("put", path, body, options);
  }

  patch<P extends PathsWith<"patch">>(
    path: P,
    body: RequestBody<"patch", P>,
    options?: RequestOptions,
  ): Promise<ResponseBody<"patch", P>> {
    return this.request("patch", path, body, options);
  }

  delete<P extends PathsWith<"delete">>(
    path: P,
    options?: RequestOptions,
  ): Promise<ResponseBody<"delete", P>> {
    return this.request("delete", path, undefined, options);
  }

  private async send(
    method: HttpMethod,
    path: string,
    body: unknown,
    token: string | null = null,
    signal?: AbortSignal,
    accept = "application/json",
    extra?: Record<string, string>,
  ): Promise<Response> {
    const headers: Record<string, string> = { ...extra, Accept: accept };
    const multipart = typeof FormData !== "undefined" && body instanceof FormData;
    // The browser sets the multipart Content-Type with its boundary.
    if (body !== undefined && !multipart) headers["Content-Type"] = "application/json";
    if (token !== null) headers["Authorization"] = `Bearer ${token}`;
    try {
      return await this.fetchImpl(this.baseUrl() + path, {
        method: method.toUpperCase(),
        headers,
        body: body === undefined ? undefined : multipart ? body : JSON.stringify(body),
        signal,
        // Bearer tokens only: no cookies, so cross-origin servers need no
        // credentialed CORS.
        credentials: "same-origin",
      });
    } catch (err) {
      if (signal?.aborted) throw err;
      throw ApiError.network(err);
    }
  }

  private emit(user: User | null): void {
    for (const listener of this.listeners) listener(user);
  }
}

function notSignedIn(): ApiError {
  return new ApiError(401, "unauthorized", "Not signed in");
}

/** Holds the lock across tabs with the Web Locks API; runs directly without it. */
export const webLock: LockFn = <T>(name: string, fn: () => Promise<T>): Promise<T> => {
  const locks = typeof navigator === "undefined" ? undefined : navigator.locks;
  // request() resolves with the callback's (awaited) result.
  return locks ? (locks.request(name, fn) as Promise<T>) : fn();
};

/** localStorage-backed store; falls back to memory where storage is blocked. */
export function localStorageStore(key = REFRESH_TOKEN_KEY): TokenStore {
  // Only used when localStorage throws (privacy mode, quota): then the session
  // lasts as long as the tab.
  let memory: string | null = null;
  let persisted = true;
  return {
    get() {
      if (!persisted) return memory;
      try {
        return localStorage.getItem(key);
      } catch {
        persisted = false;
        return memory;
      }
    },
    set(token) {
      memory = token;
      try {
        localStorage.setItem(key, token);
        persisted = true;
      } catch {
        persisted = false;
      }
    },
    clear() {
      memory = null;
      try {
        localStorage.removeItem(key);
      } catch {
        // Nothing persisted.
      }
    },
  };
}

/** In-memory store (tests, or when persistence is not wanted). */
export function memoryStore(initial: string | null = null): TokenStore {
  let value = initial;
  return {
    get: () => value,
    set: (token) => {
      value = token;
    },
    clear: () => {
      value = null;
    },
  };
}
