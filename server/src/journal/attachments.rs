//! Journal attachments (screenshots): `/api/v1/journal/entries/{id}/attachments`.
//!
//! Only PNG, JPEG, WebP and GIF images are accepted, recognised by their magic
//! bytes; the client's `Content-Type` and file name are never trusted. Bytes
//! live on the local data volume ([`super::storage`]), metadata in
//! `journal_attachments`. Every query filters by the caller's user id, so a
//! foreign entry or attachment is indistinguishable from a missing one (404).

use std::collections::HashMap;

use axum::{
    Json,
    body::Body,
    extract::{
        Multipart, Path, State,
        multipart::{Field, MultipartError, MultipartRejection},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio_util::io::ReaderStream;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::storage::{SNIFF_LEN, sniff};
use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::ApiQuery,
    paper::handlers::ms,
};

/// Attachments per journal entry.
pub const MAX_PER_ENTRY: i64 = 20;
/// Characters kept of the uploader's file name.
pub const MAX_FILE_NAME_CHARS: usize = 255;
/// Multipart framing allowed on top of the file itself (boundaries, part headers).
pub const MULTIPART_OVERHEAD: u64 = 64 * 1024;
/// `Cache-Control` of downloads: an attachment's bytes never change.
const CACHE_CONTROL: &str = "private, max-age=31536000, immutable";
/// Distinguishes this module's advisory locks from others keyed by user id.
const QUOTA_LOCK_SEED: i64 = 11;

/// Metadata of a stored attachment.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = JournalAttachment)]
pub struct Attachment {
    pub id: Uuid,
    pub entry_id: Uuid,
    /// The uploader's file name without any directory part. Display only.
    #[schema(example = "btc-breakout.png")]
    pub file_name: String,
    /// Detected from the file's content: `image/png`, `image/jpeg`, `image/webp` or `image/gif`.
    #[schema(example = "image/png")]
    pub content_type: String,
    /// Bytes.
    pub size: i64,
    /// SHA-256 of the content, lower-case hex. Also the download's `ETag`.
    pub sha256: String,
    /// UTC ms.
    pub created_at: i64,
}

struct AttachmentRow {
    id: Uuid,
    entry_id: Uuid,
    file_name: String,
    content_type: String,
    size_bytes: i64,
    sha256: Vec<u8>,
    created_at: OffsetDateTime,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

impl From<AttachmentRow> for Attachment {
    fn from(r: AttachmentRow) -> Self {
        Self {
            id: r.id,
            entry_id: r.entry_id,
            file_name: r.file_name,
            content_type: r.content_type,
            size: r.size_bytes,
            sha256: hex(&r.sha256),
            created_at: ms(r.created_at),
        }
    }
}

/// Attachments of `entries` (all owned by `user`), oldest first per entry.
pub async fn for_entries(
    db: &PgPool,
    user: Uuid,
    entries: &[Uuid],
) -> ApiResult<HashMap<Uuid, Vec<Attachment>>> {
    let mut map: HashMap<Uuid, Vec<Attachment>> = HashMap::new();
    if entries.is_empty() {
        return Ok(map);
    }
    let rows = sqlx::query_as!(
        AttachmentRow,
        r#"SELECT id, entry_id, file_name, content_type, size_bytes, sha256, created_at
           FROM journal_attachments
           WHERE user_id = $1 AND entry_id = ANY($2)
           ORDER BY created_at, id"#,
        user,
        entries
    )
    .fetch_all(db)
    .await?;
    for row in rows {
        map.entry(row.entry_id).or_default().push(row.into());
    }
    Ok(map)
}

/// Human-readable byte count for problem details (`10 MiB`, `1.5 GiB`, `512 bytes`).
pub fn human_bytes(n: u64) -> String {
    const UNITS: [(&str, u64); 3] = [("GiB", 1 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)];
    for (unit, size) in UNITS {
        if n >= size {
            #[allow(clippy::cast_precision_loss)]
            let v = n as f64 / size as f64;
            let s = format!("{v:.1}");
            return format!("{} {unit}", s.strip_suffix(".0").unwrap_or(&s));
        }
    }
    format!("{n} bytes")
}

/// The uploader's file name reduced to its last path component, without
/// control characters, at most [`MAX_FILE_NAME_CHARS`] characters.
pub fn clean_file_name(raw: Option<&str>, fallback_ext: &str) -> String {
    let base = raw
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_FILE_NAME_CHARS)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        format!("attachment.{fallback_ext}")
    } else {
        cleaned.to_owned()
    }
}

/// `Content-Disposition` with an ASCII fallback and the UTF-8 name (RFC 6266 / 8187).
pub fn content_disposition(kind: &str, file_name: &str) -> String {
    let ascii: String = file_name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut encoded = String::new();
    for b in file_name.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            encoded.push(char::from(b));
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

async fn owned_entry(db: &PgPool, user: Uuid, entry: Uuid) -> ApiResult<()> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM journal_entries WHERE id = $1 AND user_id = $2) AS "found!""#,
        entry,
        user
    )
    .fetch_one(db)
    .await?;
    if found {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// Bytes used by `user` and attachments of `entry`.
struct Usage {
    used: i64,
    on_entry: i64,
}

async fn usage<'e>(
    db: impl sqlx::PgExecutor<'e>,
    user: Uuid,
    entry: Option<Uuid>,
) -> ApiResult<Usage> {
    let row = sqlx::query!(
        r#"SELECT coalesce(sum(size_bytes), 0)::bigint AS "used!",
                  count(*) FILTER (WHERE entry_id = $2) AS "on_entry!"
           FROM journal_attachments WHERE user_id = $1"#,
        user,
        entry
    )
    .fetch_one(db)
    .await?;
    Ok(Usage {
        used: row.used,
        on_entry: row.on_entry,
    })
}

fn check_limits(state: &AppState, usage: &Usage, incoming: u64) -> ApiResult<()> {
    if usage.on_entry >= MAX_PER_ENTRY {
        return Err(ApiError::LimitReached(format!(
            "an entry has at most {MAX_PER_ENTRY} attachments"
        )));
    }
    let quota = state.config.attachment_quota_bytes;
    let used = u64::try_from(usage.used).unwrap_or(0);
    if used.saturating_add(incoming) > quota {
        return Err(ApiError::QuotaExceeded(format!(
            "you use {} of your {} for attachments",
            human_bytes(used),
            human_bytes(quota)
        )));
    }
    Ok(())
}

fn multipart_error(err: &MultipartError, max: u64) -> ApiError {
    if err.status() == StatusCode::PAYLOAD_TOO_LARGE {
        too_large(max)
    } else {
        ApiError::BadRequest
    }
}

fn too_large(max: u64) -> ApiError {
    ApiError::TooLarge(format!("attachments may be at most {}", human_bytes(max)))
}

fn unsupported() -> ApiError {
    ApiError::UnsupportedType("only PNG, JPEG, WebP and GIF images are accepted".into())
}

/// Request body of an upload.
#[derive(ToSchema)]
#[allow(dead_code)]
pub struct UploadForm {
    /// The image (PNG, JPEG, WebP or GIF). Its type is detected from its content.
    #[schema(content_media_type = "application/octet-stream")]
    file: Vec<u8>,
}

/// Attach an image to a journal entry.
///
/// `multipart/form-data` with one part named `file`; other parts are ignored.
#[utoipa::path(post, path = "/api/v1/journal/entries/{id}/attachments", tag = "journal", operation_id = "upload_journal_attachment",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Entry id")),
    request_body(content = inline(UploadForm), content_type = "multipart/form-data"),
    responses(
        (status = 201, description = "Stored", body = Attachment),
        (status = 400, description = "`bad_request` (not multipart, or a broken body)", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "`too_large`: over `CANDELA_ATTACHMENT_MAX_SIZE`", body = Problem, content_type = "application/problem+json"),
        (status = 415, description = "`unsupported_type`: not a PNG, JPEG, WebP or GIF image", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` (no `file` part, or an empty file), `limit_reached` (20 per entry) or `quota_exceeded` (`CANDELA_ATTACHMENT_QUOTA`)", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn upload(
    State(state): State<AppState>,
    user: AuthUser,
    Path(entry): Path<Uuid>,
    multipart: Result<Multipart, MultipartRejection>,
) -> ApiResult<(StatusCode, Json<Attachment>)> {
    let user = user.user_id;
    owned_entry(&state.db, user, entry).await?;
    let mut multipart = multipart.map_err(|_| ApiError::BadRequest)?;
    // Fail fast before reading the body; re-checked under a lock below.
    check_limits(&state, &usage(&state.db, user, Some(entry)).await?, 1)?;

    let max = state.config.attachment_max_bytes;
    let mut field: Field<'_> = loop {
        match multipart
            .next_field()
            .await
            .map_err(|e| multipart_error(&e, max))?
        {
            Some(f) if f.name() == Some("file") => break f,
            Some(_) => {}
            None => {
                return Err(ApiError::Validation(vec![FieldError {
                    field: "file",
                    message: "a multipart part named `file` is required".into(),
                }]));
            }
        }
    };
    let raw_name = field.file_name().map(str::to_owned);

    let mut up = state
        .attachments
        .begin()
        .await
        .map_err(ApiError::internal)?;
    let mut kind = None;
    while let Some(chunk) = field.chunk().await.map_err(|e| multipart_error(&e, max))? {
        if up.size() + chunk.len() as u64 > max {
            return Err(too_large(max));
        }
        up.write(&chunk).await.map_err(ApiError::internal)?;
        if kind.is_none() && up.head().len() >= SNIFF_LEN {
            kind = Some(sniff(up.head()).ok_or_else(unsupported)?);
        }
    }
    if up.size() == 0 {
        return Err(ApiError::Validation(vec![FieldError {
            field: "file",
            message: "the file is empty".into(),
        }]));
    }
    let kind = match kind {
        Some(k) => k,
        None => sniff(up.head()).ok_or_else(unsupported)?,
    };
    let size = up.size();
    let sha256 = up.sha256();
    let file_name = clean_file_name(raw_name.as_deref(), kind.extension());

    let mut tx = state.db.begin().await?;
    // Lock the entry so a concurrent delete waits for this upload (and its
    // cleanup sees the new row), then serialise this user's uploads for the quota.
    let locked = sqlx::query_scalar!(
        "SELECT id FROM journal_entries WHERE id = $1 AND user_id = $2 FOR UPDATE",
        entry,
        user
    )
    .fetch_optional(&mut *tx)
    .await?;
    if locked.is_none() {
        return Err(ApiError::NotFound);
    }
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text, $2))",
        user,
        QUOTA_LOCK_SEED
    )
    .execute(&mut *tx)
    .await?;
    check_limits(&state, &usage(&mut *tx, user, Some(entry)).await?, size)?;

    let id = Uuid::new_v4();
    let row = sqlx::query_as!(
        AttachmentRow,
        r#"INSERT INTO journal_attachments
             (id, entry_id, user_id, file_name, content_type, size_bytes, sha256)
           VALUES ($1, $2, $3, $4, $5, $6, $7)
           RETURNING id, entry_id, file_name, content_type, size_bytes, sha256, created_at"#,
        id,
        entry,
        user,
        file_name,
        kind.mime(),
        i64::try_from(size).map_err(ApiError::internal)?,
        &sha256[..],
    )
    .fetch_one(&mut *tx)
    .await?;
    up.persist(&state.attachments.path(id))
        .await
        .map_err(ApiError::internal)?;
    if let Err(err) = tx.commit().await {
        state.attachments.remove(id).await;
        return Err(err.into());
    }
    Ok((StatusCode::CREATED, Json(row.into())))
}

/// Attachments of a journal entry, oldest first.
#[utoipa::path(get, path = "/api/v1/journal/entries/{id}/attachments", tag = "journal", operation_id = "list_journal_attachments",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Entry id")),
    responses(
        (status = 200, description = "Attachments", body = [Attachment]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Path(entry): Path<Uuid>,
) -> ApiResult<Json<Vec<Attachment>>> {
    owned_entry(&state.db, user.user_id, entry).await?;
    let mut map = for_entries(&state.db, user.user_id, &[entry]).await?;
    Ok(Json(map.remove(&entry).unwrap_or_default()))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DownloadQuery {
    /// `true`: `Content-Disposition: attachment` (save as); default `inline`.
    pub download: Option<bool>,
}

async fn find(state: &AppState, user: Uuid, entry: Uuid, id: Uuid) -> ApiResult<AttachmentRow> {
    sqlx::query_as!(
        AttachmentRow,
        r#"SELECT id, entry_id, file_name, content_type, size_bytes, sha256, created_at
           FROM journal_attachments WHERE id = $1 AND entry_id = $2 AND user_id = $3"#,
        id,
        entry,
        user
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)
}

fn header_value(s: &str) -> ApiResult<HeaderValue> {
    HeaderValue::from_str(s).map_err(ApiError::internal)
}

/// Download an attachment's bytes.
///
/// `Content-Type` is the detected type; responses carry `X-Content-Type-Options:
/// nosniff`, an `ETag` (the SHA-256) and long-lived private caching. Answers
/// `If-None-Match` with `304`.
#[utoipa::path(get, path = "/api/v1/journal/entries/{id}/attachments/{attachment_id}", tag = "journal", operation_id = "download_journal_attachment",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Entry id"),
        ("attachment_id" = Uuid, Path, description = "Attachment id"),
        DownloadQuery,
    ),
    responses(
        (status = 200, description = "The image", content(
            ("image/png"), ("image/jpeg"), ("image/webp"), ("image/gif"),
        )),
        (status = 304, description = "Not modified (`If-None-Match`)"),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn download(
    State(state): State<AppState>,
    user: AuthUser,
    Path((entry, id)): Path<(Uuid, Uuid)>,
    ApiQuery(q): ApiQuery<DownloadQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let row = find(&state, user.user_id, entry, id).await?;
    let etag = format!("\"{}\"", hex(&row.sha256));
    let mut out = HeaderMap::new();
    out.insert(header::ETAG, header_value(&etag)?);
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(CACHE_CONTROL),
    );
    out.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    let not_modified = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|t| t.trim().trim_start_matches("W/"))
        .any(|t| t == etag || t == "*");
    if not_modified {
        return Ok((StatusCode::NOT_MODIFIED, out).into_response());
    }

    let file = match tokio::fs::File::open(state.attachments.path(id)).await {
        Ok(f) => f,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            tracing::warn!(%id, "attachment row without a file (restored from an older backup?)");
            return Err(ApiError::NotFound);
        }
        Err(err) => return Err(ApiError::internal(err)),
    };
    let disposition = if q.download.unwrap_or(false) {
        "attachment"
    } else {
        "inline"
    };
    out.insert(header::CONTENT_TYPE, header_value(&row.content_type)?);
    out.insert(header::CONTENT_LENGTH, HeaderValue::from(row.size_bytes));
    out.insert(
        header::CONTENT_DISPOSITION,
        header_value(&content_disposition(disposition, &row.file_name))?,
    );
    Ok((out, Body::from_stream(ReaderStream::new(file))).into_response())
}

/// Delete an attachment and its file.
#[utoipa::path(delete, path = "/api/v1/journal/entries/{id}/attachments/{attachment_id}", tag = "journal", operation_id = "delete_journal_attachment",
    security(("bearer" = [])),
    params(
        ("id" = Uuid, Path, description = "Entry id"),
        ("attachment_id" = Uuid, Path, description = "Attachment id"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn delete(
    State(state): State<AppState>,
    user: AuthUser,
    Path((entry, id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let gone = sqlx::query_scalar!(
        "DELETE FROM journal_attachments WHERE id = $1 AND entry_id = $2 AND user_id = $3 RETURNING id",
        id,
        entry,
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?;
    let Some(id) = gone else {
        return Err(ApiError::NotFound);
    };
    state.attachments.remove(id).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Attachment limits and your usage.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = JournalAttachmentUsage)]
pub struct UsageView {
    /// Bytes your attachments use.
    pub used_bytes: i64,
    /// Bytes you may use in total (`CANDELA_ATTACHMENT_QUOTA`).
    pub quota_bytes: u64,
    /// Largest file accepted (`CANDELA_ATTACHMENT_MAX_SIZE`).
    pub max_file_bytes: u64,
    /// Attachments per entry.
    pub max_per_entry: i64,
    /// Accepted types.
    #[schema(example = json!(["image/png", "image/jpeg", "image/webp", "image/gif"]))]
    pub content_types: Vec<&'static str>,
}

/// Your attachment usage and the server's limits.
#[utoipa::path(get, path = "/api/v1/journal/attachments/usage", tag = "journal", operation_id = "get_journal_attachment_usage",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Usage and limits", body = UsageView),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn usage_view(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<UsageView>> {
    let u = usage(&state.db, user.user_id, None).await?;
    Ok(Json(UsageView {
        used_bytes: u.used,
        quota_bytes: state.config.attachment_quota_bytes,
        max_file_bytes: state.config.attachment_max_bytes,
        max_per_entry: MAX_PER_ENTRY,
        content_types: super::storage::ImageType::ALL
            .iter()
            .map(|t| t.mime())
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_lose_directories_and_control_characters() {
        assert_eq!(
            clean_file_name(Some("../../etc/passwd.png"), "png"),
            "passwd.png"
        );
        assert_eq!(
            clean_file_name(Some("C:\\Users\\me\\shot.png"), "png"),
            "shot.png"
        );
        assert_eq!(clean_file_name(Some("a\nb\u{0}.png"), "png"), "ab.png");
        assert_eq!(clean_file_name(Some(".."), "gif"), "attachment.gif");
        assert_eq!(clean_file_name(Some("dir/"), "jpg"), "attachment.jpg");
        assert_eq!(clean_file_name(None, "webp"), "attachment.webp");
        assert_eq!(
            clean_file_name(Some(&"x".repeat(300)), "png")
                .chars()
                .count(),
            255
        );
        assert_eq!(
            clean_file_name(Some("wykres zł.png"), "png"),
            "wykres zł.png"
        );
    }

    #[test]
    fn content_disposition_quotes_safely() {
        assert_eq!(
            content_disposition("inline", "chart.png"),
            "inline; filename=\"chart.png\"; filename*=UTF-8''chart.png"
        );
        assert_eq!(
            content_disposition("attachment", "wykres \"zł\".png"),
            "attachment; filename=\"wykres _z__.png\"; filename*=UTF-8''wykres%20%22z%C5%82%22.png"
        );
    }

    #[test]
    fn human_bytes_rounds() {
        assert_eq!(human_bytes(512), "512 bytes");
        assert_eq!(human_bytes(10 << 20), "10 MiB");
        assert_eq!(human_bytes(1536 << 20), "1.5 GiB");
        assert_eq!(human_bytes(1024), "1 KiB");
    }

    #[test]
    fn hex_is_lower_case() {
        assert_eq!(hex(&[0x00, 0xab, 0xff]), "00abff");
    }
}
