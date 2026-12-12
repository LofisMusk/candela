import { authApi } from "./auth";
import { ApiClient } from "./client";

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

/** The app-wide client. Same origin by default; VITE_API_URL points elsewhere in dev. */
export const api = new ApiClient({ baseUrl: import.meta.env.VITE_API_URL ?? "" });
export const auth = authApi(api);
