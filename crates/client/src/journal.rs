//! The trading journal and its attachments (`docs/api-paper.md#journal`).

use candela_model::{Symbol, TimestampMs};
use reqwest::Method;
use serde::{Deserialize, Serialize};

use crate::http::Request;
use crate::{Client, Result};

/// The direction of a journalled trade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeSide {
    /// Bought first.
    Long,
    /// Sold first.
    Short,
}

/// A journal entry.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct JournalEntry {
    /// Id.
    pub id: String,
    /// The paper account it refers to.
    pub account_id: Option<String>,
    /// Fills of that account.
    pub fill_ids: Vec<u64>,
    /// The symbol.
    pub symbol: Option<Symbol>,
    /// The direction.
    pub side: Option<TradeSide>,
    /// Title.
    pub title: String,
    /// Markdown.
    pub notes: String,
    /// Tags, lower-case.
    pub tags: Vec<String>,
    /// 1 to 5.
    pub rating: Option<u8>,
    /// The setup's name.
    pub setup: Option<String>,
    /// Labels of mistakes.
    pub mistakes: Vec<String>,
    /// UTC ms.
    pub created_at: TimestampMs,
    /// UTC ms.
    pub updated_at: TimestampMs,
    /// Images, oldest first.
    pub attachments: Vec<JournalAttachment>,
}

/// What an entry is created from or replaced with. Only the title is required.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct JournalEntryInput {
    /// A paper account of the user; required with `fill_ids`.
    pub account_id: Option<String>,
    /// Fills of that account.
    pub fill_ids: Vec<u64>,
    /// `None`: that of the first fill.
    pub symbol: Option<Symbol>,
    /// `None`: that of the position the first fill traded.
    pub side: Option<TradeSide>,
    /// 1 to 200 characters.
    pub title: String,
    /// Markdown, at most 50 000 characters.
    pub notes: String,
    /// At most 20 of 40 characters.
    pub tags: Vec<String>,
    /// 1 to 5.
    pub rating: Option<u8>,
    /// At most 100 characters.
    pub setup: Option<String>,
    /// At most 20 of 40 characters.
    pub mistakes: Vec<String>,
}

/// Which entries to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalFilter {
    /// Only of this paper account.
    pub account_id: Option<String>,
    /// Only of this symbol.
    pub symbol: Option<Symbol>,
    /// Only with this tag.
    pub tag: Option<String>,
    /// Created at or after, UTC ms.
    pub from: Option<TimestampMs>,
    /// Created before, UTC ms.
    pub to: Option<TimestampMs>,
    /// Page size: 50 by default, at most 200.
    pub limit: Option<u32>,
    /// Entries to skip.
    pub offset: Option<u32>,
}

/// A page of entries, newest first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct JournalPage {
    /// The entries.
    pub entries: Vec<JournalEntry>,
    /// How many match the filter in all.
    pub total: u64,
}

/// An image attached to an entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct JournalAttachment {
    /// Id. Its bytes never change, so an app may cache them under it.
    pub id: String,
    /// The entry it belongs to.
    pub entry_id: String,
    /// Name of the uploaded file, for display.
    pub file_name: String,
    /// `image/png`, `image/jpeg`, `image/webp` or `image/gif`.
    pub content_type: String,
    /// Bytes.
    pub size: u64,
    /// SHA-256 of the bytes, lower-case hex.
    pub sha256: String,
    /// UTC ms.
    pub created_at: TimestampMs,
}

/// Storage used by attachments, and the limits: check them before an upload.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AttachmentUsage {
    /// Bytes in use.
    pub used_bytes: u64,
    /// Bytes the user may use.
    pub quota_bytes: u64,
    /// Largest file.
    pub max_file_bytes: u64,
    /// Most attachments of one entry.
    pub max_per_entry: u32,
    /// Accepted media types.
    pub content_types: Vec<String>,
}

const ENTRIES: [&str; 2] = ["journal", "entries"];

fn request(method: Method, entry: &str, rest: &[&str]) -> Request {
    Request::new(method, &[&ENTRIES, &[entry][..], rest].concat())
}

impl Client {
    /// Lists journal entries.
    pub async fn journal_entries(&self, filter: JournalFilter) -> Result<JournalPage> {
        let req = Request::get(&ENTRIES)
            .query_opt("account_id", filter.account_id)
            .query_opt("symbol", filter.symbol)
            .query_opt("tag", filter.tag)
            .query_opt("from", filter.from)
            .query_opt("to", filter.to)
            .query_opt("limit", filter.limit)
            .query_opt("offset", filter.offset);
        self.fetch(req).await
    }

    /// One entry.
    pub async fn journal_entry(&self, entry: String) -> Result<JournalEntry> {
        self.fetch(request(Method::GET, &entry, &[])).await
    }

    /// Writes a new entry.
    pub async fn create_journal_entry(&self, input: JournalEntryInput) -> Result<JournalEntry> {
        self.fetch(Request::new(Method::POST, &ENTRIES).json(&input)?)
            .await
    }

    /// Replaces an entry, except its attachments.
    pub async fn update_journal_entry(
        &self,
        entry: String,
        input: JournalEntryInput,
    ) -> Result<JournalEntry> {
        self.fetch(request(Method::PUT, &entry, &[]).json(&input)?)
            .await
    }

    /// Deletes an entry with its attachments.
    pub async fn delete_journal_entry(&self, entry: String) -> Result<()> {
        self.call(request(Method::DELETE, &entry, &[])).await?;
        Ok(())
    }

    /// Attaches an image (PNG, JPEG, WebP or GIF; the server looks at the bytes).
    pub async fn add_journal_attachment(
        &self,
        entry: String,
        file_name: String,
        bytes: Vec<u8>,
    ) -> Result<JournalAttachment> {
        let req = request(Method::POST, &entry, &["attachments"]).file(&file_name, &bytes)?;
        self.fetch(req).await
    }

    /// The bytes of an attachment; its type is in [`JournalAttachment`].
    pub async fn journal_attachment(&self, entry: String, attachment: String) -> Result<Vec<u8>> {
        let req = request(Method::GET, &entry, &["attachments", &attachment]).accept("image/*");
        Ok(self.call(req).await?.body)
    }

    /// Deletes an attachment.
    pub async fn delete_journal_attachment(&self, entry: String, attachment: String) -> Result<()> {
        self.call(request(
            Method::DELETE,
            &entry,
            &["attachments", &attachment],
        ))
        .await?;
        Ok(())
    }

    /// Storage in use and the limits for attachments.
    pub async fn attachment_usage(&self) -> Result<AttachmentUsage> {
        self.fetch(Request::get(&["journal", "attachments", "usage"]))
            .await
    }
}
