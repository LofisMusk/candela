// Friendly names for generated schema types and helpers that derive request and
// response types from `paths` in schema.ts.
import type { components, paths } from "./schema";

type Schemas = components["schemas"];

export type User = Schemas["UserResponse"];
export type TokenResponse = Schemas["TokenResponse"];
export type Problem = Schemas["Problem"];
export type FieldError = Schemas["FieldError"];
export type Accepted = Schemas["Accepted"];

export type HttpMethod = "get" | "put" | "post" | "delete" | "patch";

/** Paths that support `M`. */
export type PathsWith<M extends HttpMethod> = {
  [P in keyof paths]: [NonNullable<paths[P][M]>] extends [never] ? never : P;
}[keyof paths];

export type Operation<M extends HttpMethod, P extends PathsWith<M>> = NonNullable<
  paths[P][M]
>;

type JsonContent<T> = T extends { content: { "application/json": infer B } }
  ? B
  : undefined;

/** JSON request body of an operation (`undefined` when it takes none). */
export type RequestBody<M extends HttpMethod, P extends PathsWith<M>> =
  Operation<M, P> extends { requestBody: infer RB } ? JsonContent<RB> : undefined;

type SuccessStatus = 200 | 201 | 202 | 204;

/** JSON body of the operation's 2xx responses (`undefined` for 204). */
export type ResponseBody<M extends HttpMethod, P extends PathsWith<M>> =
  Operation<M, P> extends { responses: infer R }
    ? { [S in keyof R]: S extends SuccessStatus ? JsonContent<R[S]> : never }[keyof R]
    : never;

/**
 * Stable error codes (docs/api-auth.md). Branch on these, never on `title`.
 * `network` is client-side: the request never got an HTTP answer.
 */
export type ErrorCode =
  | "validation_failed"
  | "bad_request"
  | "invalid_credentials"
  | "unauthorized"
  | "invalid_token"
  | "email_not_verified"
  | "registration_closed"
  | "username_taken"
  | "rate_limited"
  | "internal"
  | "not_found"
  | "unknown_symbol"
  | "unsupported"
  | "provider_unauthorized"
  | "provider_error"
  | "provider_rate_limited"
  | "network";

// Market data (docs/api-market.md).
export type Bar = Schemas["Bar"];
export type BarsResponse = Schemas["BarsResponse"];
export type Instrument = Schemas["Instrument"];
export type SymbolInfo = Schemas["SymbolInfo"];
export type Realtime = Schemas["Realtime"];
