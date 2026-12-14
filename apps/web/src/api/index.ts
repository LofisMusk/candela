import { authApi } from "./auth";
import { ApiClient } from "./client";
import { apiBase } from "./server";

export { ApiClient, memoryStore, localStorageStore } from "./client";
export type {
  ApiClientOptions,
  Exchange,
  LockFn,
  RequestOptions,
  TokenStore,
} from "./client";
export { ApiError, errorText, isApiError } from "./errors";
export type * from "./types";

/** The app-wide client, against the server chosen on the sign-in screen (`apiBase`). */
export const api = new ApiClient({ baseUrl: apiBase });
export const auth = authApi(api);
