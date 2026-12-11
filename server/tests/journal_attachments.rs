//! Journal attachment integration tests against a real PostgreSQL
//! (`DATABASE_URL`) and a per-test data directory.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::TestApp;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

/// A PNG signature followed by `len - 8` filler bytes.
fn png(len: usize) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.resize(len.max(8), 0x42);
    v
}

const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0,
];
const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;";
const WEBP: &[u8] =
    b"RIFF\x1a\0\0\0WEBPVP8L\x0d\0\0\0\x2f\0\0\0\x10\x07\x10\x11\x11\x88\x88\xfe\x07\0";

async fn new_entry(app: &TestApp, token: &str, title: &str) -> String {
    let (status, e) = app
        .post("/api/v1/journal/entries", token, json!({ "title": title }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    e["id"].as_str().unwrap().to_owned()
}

fn attachments_path(entry: &str) -> String {
    format!("/api/v1/journal/entries/{entry}/attachments")
}

/// File names in the attachments directory (not the temp directory).
fn stored_files(app: &TestApp) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(app.data_dir.attachments())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != ".tmp")
        .collect();
    names.sort();
    names
}

fn temp_files(app: &TestApp) -> usize {
    std::fs::read_dir(app.data_dir.attachments().join(".tmp"))
        .unwrap()
        .count()
}

async fn download(
    app: &TestApp,
    path: &str,
    token: &str,
    if_none_match: Option<&str>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut req = Request::builder()
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if let Some(tag) = if_none_match {
        req = req.header(header::IF_NONE_MATCH, tag);
    }
    let (status, headers, bytes) = app.send(req.body(Body::empty()).unwrap()).await;
    (status, headers, bytes.to_vec())
}

#[sqlx::test]
async fn upload_list_download_delete(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let entry = new_entry(&app, &token, "Breakout").await;
    let base = attachments_path(&entry);
    let bytes = png(5_000);

    let (status, a) = app
        .upload(&base, &token, "wykres zł.png", "image/png", &bytes)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let id = a["id"].as_str().unwrap().to_owned();
    assert_eq!(a["entry_id"], entry.as_str());
    assert_eq!(a["file_name"], "wykres zł.png");
    assert_eq!(a["content_type"], "image/png");
    assert_eq!(a["size"], 5_000);
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(a["sha256"], sha.as_str());
    assert!(a["created_at"].as_i64().unwrap() > 0);
    assert_eq!(stored_files(&app), vec![id.clone()]);
    assert_eq!(temp_files(&app), 0);

    // Listed on its own and inside the entry (single and list views).
    let (status, list) = app.get(&base, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list, json!([a]));
    let (_, e) = app
        .get(&format!("/api/v1/journal/entries/{entry}"), &token)
        .await;
    assert_eq!(e["attachments"], json!([a]));
    let (_, page) = app.get("/api/v1/journal/entries", &token).await;
    assert_eq!(page["entries"][0]["attachments"], json!([a]));
    // A replaced entry keeps its attachments.
    let (_, e) = app
        .call(
            "PUT",
            &format!("/api/v1/journal/entries/{entry}"),
            Some(&token),
            Some(json!({ "title": "Breakout, renamed" })),
        )
        .await;
    assert_eq!(e["attachments"], json!([a]));

    // Download.
    let file = format!("{base}/{id}");
    let (status, headers, body) = download(&app, &file, &token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, bytes);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::CONTENT_LENGTH], "5000");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        "inline; filename=\"wykres z_.png\"; filename*=UTF-8''wykres%20z%C5%82.png"
    );
    assert_eq!(
        headers[header::CACHE_CONTROL],
        "private, max-age=31536000, immutable"
    );
    let etag = format!("\"{sha}\"");
    assert_eq!(headers[header::ETAG], etag.as_str());

    let (status, headers, body) = download(&app, &file, &token, Some(&etag)).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(headers[header::ETAG], etag.as_str());
    let (status, _, _) = download(&app, &file, &token, Some("\"other\"")).await;
    assert_eq!(status, StatusCode::OK);

    let (status, headers, _) = download(&app, &format!("{file}?download=true"), &token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment; ")
    );

    // Usage.
    let (_, usage) = app.get("/api/v1/journal/attachments/usage", &token).await;
    assert_eq!(usage["used_bytes"], 5_000);
    assert_eq!(usage["max_file_bytes"], 10 * 1024 * 1024);
    assert_eq!(usage["quota_bytes"], 1024 * 1024 * 1024);
    assert_eq!(usage["max_per_entry"], 20);
    assert_eq!(
        usage["content_types"],
        json!(["image/png", "image/jpeg", "image/webp", "image/gif"])
    );

    // Delete.
    let (status, _) = app.call("DELETE", &file, Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(stored_files(&app).is_empty());
    let (_, list) = app.get(&base, &token).await;
    assert_eq!(list, json!([]));
    let (status, _, _) = download(&app, &file, &token, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, p) = app.call("DELETE", &file, Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(p["code"], "not_found");
    let (_, usage) = app.get("/api/v1/journal/attachments/usage", &token).await;
    assert_eq!(usage["used_bytes"], 0);
}

#[sqlx::test]
async fn types_come_from_the_bytes(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let entry = new_entry(&app, &token, "Types").await;
    let base = attachments_path(&entry);

    // A `.png` name and header do not make text an image.
    let (status, p) = app
        .upload(
            &base,
            &token,
            "chart.png",
            "image/png",
            b"definitely not an image",
        )
        .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{p}");
    assert_eq!(p["code"], "unsupported_type");
    assert_eq!(
        p["detail"],
        "only PNG, JPEG, WebP and GIF images are accepted"
    );
    // SVG and HTML are refused (scriptable).
    for (name, bytes) in [
        (
            "x.svg",
            &b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>"[..],
        ),
        ("x.png", &b"<!DOCTYPE html><script>alert(1)</script>"[..]),
        ("tiny.png", &b"\x89PN"[..]),
    ] {
        let (status, p) = app.upload(&base, &token, name, "image/png", bytes).await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{name}: {p}");
    }

    // The detected type wins over the client's name and header.
    let cases: [(&str, &[u8], &str); 4] = [
        ("photo.png", JPEG, "image/jpeg"),
        ("anim.bin", GIF, "image/gif"),
        ("shot", WEBP, "image/webp"),
        ("real.png", &png(64), "image/png"),
    ];
    for (name, bytes, mime) in cases {
        let (status, a) = app
            .upload(&base, &token, name, "application/octet-stream", bytes)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{name}: {a}");
        assert_eq!(a["content_type"], mime, "{name}");
        assert_eq!(a["file_name"], name);
        let (_, headers, _) = download(
            &app,
            &format!("{base}/{}", a["id"].as_str().unwrap()),
            &token,
            None,
        )
        .await;
        assert_eq!(headers[header::CONTENT_TYPE], mime);
    }

    // Empty file, missing `file` part, not multipart at all.
    let (status, p) = app
        .upload(&base, &token, "empty.png", "image/png", b"")
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{p}");
    assert_eq!(p["code"], "validation_failed");
    assert_eq!(p["errors"][0]["field"], "file");
    let (status, p) = app
        .multipart(&base, &token, &[("note", None, "text/plain", b"hello")])
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{p}");
    assert_eq!(p["errors"][0]["field"], "file");
    let (status, p) = app.post(&base, &token, json!({ "file": "x" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{p}");
    assert_eq!(p["code"], "bad_request");

    // Other parts are ignored; the `file` part is stored.
    let (status, a) = app
        .multipart(
            &base,
            &token,
            &[
                ("caption", None, "text/plain", b"ignored"),
                ("file", Some("second.png"), "image/png", &png(32)),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    assert_eq!(a["file_name"], "second.png");

    // Nothing refused was kept, on disk or in the database.
    assert_eq!(stored_files(&app).len(), 5);
    assert_eq!(temp_files(&app), 0);
    let (_, list) = app.get(&base, &token).await;
    assert_eq!(list.as_array().unwrap().len(), 5);
}

#[sqlx::test]
async fn size_quota_and_count_limits(pool: PgPool) {
    let app = TestApp::with_env(
        pool,
        &[
            ("CANDELA_ATTACHMENT_MAX_SIZE", "1KiB"),
            ("CANDELA_ATTACHMENT_QUOTA", "2KiB"),
        ],
    );
    let (_, token) = app.user("alice").await;
    let entry = new_entry(&app, &token, "Limits").await;
    let base = attachments_path(&entry);

    let (status, p) = app
        .upload(&base, &token, "big.png", "image/png", &png(1_025))
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{p}");
    assert_eq!(p["code"], "too_large");
    assert_eq!(p["detail"], "attachments may be at most 1 KiB");
    // Far over the limit: the request body limit stops it.
    let (status, p) = app
        .upload(&base, &token, "huge.png", "image/png", &png(300_000))
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{p}");
    assert_eq!(p["code"], "too_large");

    for name in ["a.png", "b.png"] {
        let (status, a) = app
            .upload(&base, &token, name, "image/png", &png(1_024))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{a}");
    }
    let (status, p) = app
        .upload(&base, &token, "c.png", "image/png", &png(16))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{p}");
    assert_eq!(p["code"], "quota_exceeded");
    assert_eq!(p["detail"], "you use 2 KiB of your 2 KiB for attachments");

    // The quota is per user: another user still has room.
    let (_, bob) = app.user("bob").await;
    let bobs = new_entry(&app, &bob, "Bob").await;
    let (status, _) = app
        .upload(
            &attachments_path(&bobs),
            &bob,
            "b.png",
            "image/png",
            &png(1_024),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    // Freeing space lets uploads through again.
    let (_, list) = app.get(&base, &token).await;
    let first = list[0]["id"].as_str().unwrap();
    app.call("DELETE", &format!("{base}/{first}"), Some(&token), None)
        .await;
    let (status, _) = app
        .upload(&base, &token, "c.png", "image/png", &png(16))
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let (_, usage) = app.get("/api/v1/journal/attachments/usage", &token).await;
    assert_eq!(usage["used_bytes"], 1_040);
    assert_eq!(usage["max_file_bytes"], 1_024);
    assert_eq!(usage["quota_bytes"], 2_048);
    assert_eq!(temp_files(&app), 0);
}

#[sqlx::test]
async fn at_most_twenty_per_entry(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let entry = new_entry(&app, &token, "Many").await;
    let base = attachments_path(&entry);
    for i in 0..20 {
        let (status, a) = app
            .upload(&base, &token, &format!("{i}.gif"), "image/gif", GIF)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{a}");
    }
    let (status, p) = app.upload(&base, &token, "21.gif", "image/gif", GIF).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{p}");
    assert_eq!(p["code"], "limit_reached");
    // Another entry is not affected.
    let other = new_entry(&app, &token, "Other").await;
    let (status, _) = app
        .upload(&attachments_path(&other), &token, "1.gif", "image/gif", GIF)
        .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test]
async fn users_are_isolated(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let entry = new_entry(&app, &alice, "Alice's").await;
    let base = attachments_path(&entry);
    let (_, a) = app
        .upload(&base, &alice, "secret.png", "image/png", &png(100))
        .await;
    let id = a["id"].as_str().unwrap();
    let file = format!("{base}/{id}");

    // Bob sees nothing of Alice's entry or its attachments.
    let (status, p) = app.get(&base, &bob).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{p}");
    let (status, p) = app
        .upload(&base, &bob, "x.png", "image/png", &png(100))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{p}");
    let (status, _, body) = download(&app, &file, &bob, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(!body.starts_with(b"\x89PNG"));
    let (status, _) = app.call("DELETE", &file, Some(&bob), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Not even through his own entry with her attachment id.
    let bobs = new_entry(&app, &bob, "Bob's").await;
    let via_own = format!("{}/{id}", attachments_path(&bobs));
    let (status, _, _) = download(&app, &via_own, &bob, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app.call("DELETE", &via_own, Some(&bob), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Nor through another of Alice's entries.
    let second = new_entry(&app, &alice, "Second").await;
    let (status, _, _) = download(
        &app,
        &format!("{}/{id}", attachments_path(&second)),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, usage) = app.get("/api/v1/journal/attachments/usage", &bob).await;
    assert_eq!(usage["used_bytes"], 0);
    let (_, page) = app.get("/api/v1/journal/entries", &bob).await;
    assert_eq!(page["entries"][0]["attachments"], json!([]));

    // Without a token: 401.
    let (status, p) = app.call("GET", &base, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{p}");

    // Alice still has it.
    let (status, _, body) = download(&app, &file, &alice, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, png(100));
}

#[sqlx::test]
async fn deleting_an_entry_removes_its_files(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let doomed = new_entry(&app, &token, "Doomed").await;
    let kept = new_entry(&app, &token, "Kept").await;
    for name in ["1.png", "2.png"] {
        app.upload(
            &attachments_path(&doomed),
            &token,
            name,
            "image/png",
            &png(50),
        )
        .await;
    }
    let (_, k) = app
        .upload(
            &attachments_path(&kept),
            &token,
            "k.png",
            "image/png",
            &png(50),
        )
        .await;
    assert_eq!(stored_files(&app).len(), 3);

    let (status, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/journal/entries/{doomed}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        stored_files(&app),
        vec![k["id"].as_str().unwrap().to_owned()]
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM journal_attachments")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
    let (status, _) = app.get(&attachments_path(&doomed), &token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn paths_never_come_from_the_client(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let entry = new_entry(&app, &token, "Traversal").await;
    let base = attachments_path(&entry);

    for name in [
        "../../../../evil.png",
        "..\\..\\evil.png",
        "/etc/passwd",
        "..",
        "%2e%2e%2fevil.png",
    ] {
        let (status, a) = app.upload(&base, &token, name, "image/png", &png(20)).await;
        assert_eq!(status, StatusCode::CREATED, "{name}: {a}");
        let stored = a["file_name"].as_str().unwrap();
        assert!(!stored.contains('/') && !stored.contains('\\'), "{stored}");
        assert_ne!(stored, "..");
    }
    // Every stored file is named by a server-generated UUID, inside the data dir.
    let files = stored_files(&app);
    assert_eq!(files.len(), 5);
    for f in &files {
        assert!(uuid::Uuid::parse_str(f).is_ok(), "{f}");
    }
    let outside = app.data_dir.0.parent().unwrap();
    assert!(!outside.join("evil.png").exists());
    assert!(!app.data_dir.0.join("evil.png").exists());

    // Ids in the URL must be UUIDs.
    for bad in ["..%2F..%2F..%2Fetc%2Fpasswd", "..", "%2e%2e", "not-a-uuid"] {
        let (status, _, body) = download(&app, &format!("{base}/{bad}"), &token, None).await;
        assert_ne!(status, StatusCode::OK, "{bad}");
        assert!(!String::from_utf8_lossy(&body).contains("root:"), "{bad}");
    }
}

#[sqlx::test]
async fn sweep_removes_orphans_only(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let entry = new_entry(&app, &token, "Sweep").await;
    let (_, a) = app
        .upload(
            &attachments_path(&entry),
            &token,
            "kept.png",
            "image/png",
            &png(20),
        )
        .await;
    let kept = a["id"].as_str().unwrap().to_owned();

    let dir = app.data_dir.attachments();
    let orphan = uuid::Uuid::new_v4().to_string();
    std::fs::write(dir.join(&orphan), b"left behind by a crash").unwrap();
    std::fs::write(dir.join(".tmp").join("abc.part"), b"interrupted upload").unwrap();
    std::fs::write(dir.join("README"), b"operator's file").unwrap();

    // Within the grace period nothing goes.
    let report = app
        .state
        .attachments
        .sweep(&app.pool, Duration::from_secs(3600))
        .await
        .unwrap();
    assert_eq!((report.orphans, report.temp_files), (0, 0));

    let report = app
        .state
        .attachments
        .sweep(&app.pool, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!((report.orphans, report.temp_files), (1, 1));
    let mut expected = vec!["README".to_owned(), kept.clone()];
    expected.sort();
    assert_eq!(stored_files(&app), expected);
    assert_eq!(temp_files(&app), 0);

    // A row whose file was swept away (restored database) answers 404.
    std::fs::remove_file(dir.join(&kept)).unwrap();
    let (status, _, _) = download(
        &app,
        &format!("{}/{kept}", attachments_path(&entry)),
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn openapi_documents_attachments(pool: PgPool) {
    let app = TestApp::new(pool);
    let (status, doc) = app.call("GET", "/api/v1/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let paths = &doc["paths"];
    let upload = &paths["/api/v1/journal/entries/{id}/attachments"]["post"];
    assert!(
        upload["requestBody"]["content"]["multipart/form-data"].is_object(),
        "{upload}"
    );
    for status in ["201", "413", "415", "422"] {
        assert!(upload["responses"][status].is_object(), "upload {status}");
    }
    assert!(paths["/api/v1/journal/entries/{id}/attachments"]["get"].is_object());
    let one = &paths["/api/v1/journal/entries/{id}/attachments/{attachment_id}"];
    assert!(one["delete"].is_object());
    let content = &one["get"]["responses"]["200"]["content"];
    for mime in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
        assert!(content[mime].is_object(), "{mime}: {content}");
    }
    assert!(paths["/api/v1/journal/attachments/usage"]["get"].is_object());
    let schemas = &doc["components"]["schemas"];
    assert!(schemas["JournalAttachment"].is_object());
    assert!(schemas["JournalAttachmentUsage"].is_object());
    assert!(
        schemas["JournalEntry"]["properties"]["attachments"].is_object(),
        "{}",
        schemas["JournalEntry"]
    );
}
