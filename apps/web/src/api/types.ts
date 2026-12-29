// Friendly names for generated schema types and helpers that derive request and
// response types from `paths` in schema.ts.
import type { components, paths } from "./schema";

type Schemas = components["schemas"];

export type User = Schemas["UserResponse"];
export type TokenResponse = Schemas["TokenResponse"];
export type Problem = Schemas["Problem"];
export type FieldError = Schemas["FieldError"];
export type Accepted = Schemas["Accepted"];
export type Passkey = Schemas["PasskeyResponse"];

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
  | "name_taken"
  | "limit_reached"
  | "insufficient_funds"
  | "order_rejected"
  | "too_large"
  | "unsupported_type"
  | "quota_exceeded"
  | "version_conflict"
  | "precondition_required"
  | "challenge_expired"
  | "passkey_rejected"
  | "passkey_exists"
  | "last_credential"
  | "passkeys_unavailable"
  | "databento_budget_exceeded"
  | "forbidden"
  | "network";

// Market data (docs/api-market.md).
export type Bar = Schemas["Bar"];
export type BarsResponse = Schemas["BarsResponse"];
export type Instrument = Schemas["Instrument"];
export type PopularSymbol = Schemas["PopularSymbol"];
export type SymbolInfo = Schemas["SymbolInfo"];
export type Realtime = Schemas["Realtime"];

// Paper trading and journal (docs/api-paper.md).
export type PaperAccount = Schemas["PaperAccount"];
export type PaperAccountConfig = Schemas["PaperAccountConfig"];
export type PaperAccountCreate = Schemas["PaperAccountCreate"];
export type PaperAccountUpdate = Schemas["PaperAccountUpdate"];
export type PaperAccountSummary = Schemas["PaperAccountSummary"];
export type PaperCommission = Schemas["PaperCommission"];
export type PaperOrder = Schemas["PaperOrder"];
export type PaperOrderKind = Schemas["PaperOrderKind"];
export type PaperOrderRequest = Schemas["PaperOrderRequest"];
export type PaperPlaceOrder = Schemas["PaperPlaceOrder"];
export type PaperOrderModify = Schemas["PaperOrderModify"];
export type PaperPosition = Schemas["PaperPosition"];
export type PaperFill = Schemas["PaperFill"];
export type PaperFillData = Schemas["PaperFillData"];
export type PaperFillsPage = Schemas["PaperFillsPage"];
export type PaperEvent = Schemas["PaperEvent"];
export type PaperEventRecord = Schemas["PaperEventRecord"];
export type PaperEventsPage = Schemas["PaperEventsPage"];
export type PaperSide = Schemas["PaperSide"];
export type PaperTimeInForce = Schemas["PaperTimeInForce"];
export type PaperCancelReason = Schemas["PaperCancelReason"];
export type JournalEntry = Schemas["JournalEntry"];
export type JournalEntryInput = Schemas["JournalEntryInput"];
export type JournalPage = Schemas["JournalPage"];
export type JournalSide = Schemas["JournalSide"];
export type JournalAttachment = Schemas["JournalAttachment"];
export type JournalAttachmentUsage = Schemas["JournalAttachmentUsage"];

// Drawings sync (docs/api-drawings.md).
export type SymbolDrawings = Schemas["SymbolDrawings"];
export type DrawingSymbolList = Schemas["SymbolList"];
export type DrawingSymbolSummary = Schemas["SymbolSummary"];

// Notifications (docs/api-notifications.md).
export type NotificationSettings = Schemas["NotificationSettings"];
export type NotificationSettingsUpdate = Schemas["SettingsUpdate"];
export type PushSubscriptionView = Schemas["SubscriptionView"];
export type SubscriptionInput = Schemas["SubscriptionInput"];
export type ChannelReport = Schemas["ChannelReport"];
export type NotificationChannel = Schemas["Channel"];

// Alerts (docs/api-alerts.md).
export type Alert = Schemas["AlertView"];
export type AlertCondition = Schemas["AlertCondition"];
export type AlertState = Schemas["AlertState"];
export type AlertFrequency = Schemas["Frequency"];
export type AlertTrigger = Schemas["TriggerView"];
export type AlertTriggerPage = Schemas["TriggerPage"];
export type CreateAlert = Schemas["CreateAlert"];
export type UpdateAlert = Schemas["UpdateAlert"];
export type PineTrigger = Schemas["PineTrigger"];
export type DeliveryReport = Schemas["Report"];

// Pine scripts and libraries (docs/api-scripts.md).
export type Script = Schemas["Script"];
export type ScriptSummary = Schemas["ScriptSummary"];
export type ScriptList = Schemas["ScriptList"];
export type ScriptKind = Schemas["ScriptKind"];
export type ScriptLibrary = Schemas["ScriptLibrary"];
export type Library = Schemas["Library"];
export type LibraryList = Schemas["LibraryList"];
export type LibraryDetail = Schemas["LibraryDetail"];
export type LibraryVersion = Schemas["LibraryVersion"];
export type LibraryExport = Schemas["LibraryExport"];
export type ResolveResult = Schemas["ResolveResult"];
export type CommunityScript = Schemas["CommunityScript"];
export type CommunityScriptSummary = Schemas["CommunityScriptSummary"];
export type CommunityPage = Schemas["CommunityPage"];
export type PublicationInput = Schemas["PublicationInput"];

// Event calendar (docs/api-calendar.md).
export type Calendar = Schemas["CalendarResponse"];
export type CalendarEvent = Schemas["CalendarEvent"];
export type CalendarSource = Schemas["SourceStatus"];
export type CalendarSourceId = Schemas["SourceId"];
export type EarningsCalendar = Schemas["EarningsCalendar"];
export type Earning = Schemas["Earning"];

// Data providers and the user's keys (docs/api-market.md).
export type ProviderEntry = Schemas["ProviderEntry"];
export type ProviderCredentials = Schemas["CredentialsInfo"];
export type SaveCredentials = Schemas["SaveCredentialsRequest"];

// Indicator templates (docs/api-templates.md).
export type IndicatorTemplate = Schemas["IndicatorTemplate"];
export type IndicatorTemplateSummary = Schemas["IndicatorTemplateSummary"];
export type IndicatorTemplateList = Schemas["IndicatorTemplateList"];
export type IndicatorTemplateInput = Schemas["IndicatorTemplateInput"];

// Drawing templates (docs/api-templates.md).
export type DrawingTemplate = Schemas["DrawingTemplate"];
export type DrawingTemplateList = Schemas["DrawingTemplateList"];
export type DrawingTemplateInput = Schemas["DrawingTemplateInput"];

// Watchlists and chart layouts (docs/api-workspace.md).
export type StoredWatchlist = Schemas["Watchlist"];
export type StoredLayout = Schemas["ChartLayout"];
/** A watchlist or layout in a list: id, name, version, deleted, updated_at. */
export type DocumentSummary = Schemas["DocumentSummary"];
