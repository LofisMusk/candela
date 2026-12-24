import type { ErrorCode, FieldError, Problem } from "./types";

/** A failed API call: a problem document from the server, or a network failure. */
export class ApiError extends Error {
  readonly status: number;
  /** Stable code from the problem document; unknown codes pass through as strings. */
  readonly code: ErrorCode | (string & {});
  readonly fieldErrors: FieldError[];
  /** Seconds to wait, from `Retry-After` (`rate_limited`, `provider_rate_limited`). */
  readonly retryAfter: number | undefined;
  /** The problem document's `detail` (e.g. why an order was rejected). */
  readonly detail: string | undefined;
  /** The data provider that failed (`YAHOO`), for the `provider_…` codes if known. */
  readonly provider: string | undefined;

  constructor(
    status: number,
    code: ErrorCode | (string & {}),
    title: string,
    fieldErrors: FieldError[] = [],
    retryAfter?: number,
    detail?: string,
    provider?: string,
  ) {
    super(title);
    this.provider = provider;
    this.detail = detail;
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.fieldErrors = fieldErrors;
    this.retryAfter = retryAfter;
  }

  static network(cause: unknown): ApiError {
    const err = new ApiError(0, "network", "Cannot reach the server");
    (err as { cause?: unknown }).cause = cause;
    return err;
  }

  /** Builds the error from a non-2xx response (problem document or not). */
  static async fromResponse(res: Response): Promise<ApiError> {
    let problem: Partial<Problem> = {};
    try {
      // application/problem+json; parse whatever came back.
      const body: unknown = await res.json();
      if (body && typeof body === "object") problem = body as Partial<Problem>;
    } catch {
      // Not JSON (proxy error page and the like).
    }
    const retry = Number(res.headers.get("Retry-After"));
    return new ApiError(
      res.status,
      typeof problem.code === "string" ? problem.code : fallbackCode(res.status),
      typeof problem.title === "string"
        ? problem.title
        : res.statusText || "Request failed",
      Array.isArray(problem.errors) ? problem.errors : [],
      Number.isFinite(retry) && retry > 0 ? retry : undefined,
      typeof problem.detail === "string" && problem.detail ? problem.detail : undefined,
      typeof problem.provider === "string" ? problem.provider : undefined,
    );
  }
}

function fallbackCode(status: number): ErrorCode {
  if (status === 401) return "unauthorized";
  if (status === 429) return "rate_limited";
  if (status === 400) return "bad_request";
  return "internal";
}

export function isApiError(err: unknown, code?: ErrorCode): err is ApiError {
  return err instanceof ApiError && (code === undefined || err.code === code);
}

/**
 * One line for the user: the problem's detail, else its field errors, else the
 * title (or the message of any other error).
 */
export function errorText(err: unknown): string {
  if (err instanceof ApiError) {
    if (err.detail) return err.detail;
    if (err.fieldErrors.length)
      return err.fieldErrors.map((f) => `${f.field}: ${f.message}`).join("; ");
    return err.message;
  }
  return err instanceof Error ? err.message : String(err);
}
