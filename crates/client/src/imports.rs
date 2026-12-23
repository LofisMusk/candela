//! Reading files exported from another platform (`docs/api-paper.md#import`).
//! Pine files need no call of their own: save them as scripts.

use candela_model::{Symbol, TimestampMs};
use reqwest::Method;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::http::Request;
use crate::paper::PaperAccount;
use crate::{Client, Result};

/// A line of the file that was left out.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SkippedLine {
    /// Line in the file, from 1.
    pub line: u32,
    /// What it says, shortened. Show it as plain text.
    pub text: String,
    /// Why it was left out.
    pub reason: String,
}

/// What a watchlist file contains. The app puts the entries into its list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WatchlistImport {
    /// In the order of the file.
    pub entries: Vec<ImportedEntry>,
    /// Entries without a counterpart here.
    pub skipped: Vec<SkippedLine>,
    /// Entries that repeat a symbol.
    pub duplicates: u32,
}

/// An entry of a watchlist file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ImportedEntry {
    /// A header for the symbols after it.
    Section {
        /// Its title.
        title: String,
    },
    /// A symbol.
    Symbol {
        /// Line in the file, from 1.
        line: u32,
        /// As written in the file.
        source: String,
        /// The symbol to add.
        symbol: Symbol,
        /// Another source of the same pair than the file names.
        substitute: bool,
    },
}

/// A trading history to import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaperImportRequest {
    /// The CSV file's text, at most 5 MiB.
    pub content: String,
    /// IANA time zone of the file's times, which the user has to choose.
    pub timezone: String,
    /// Name of the new account.
    pub name: Option<String>,
    /// Balance of the new account before its first order; 100 000 by default.
    pub starting_balance: Option<Decimal>,
}

/// Where the orders of a file go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaperImportTarget {
    /// To a new account.
    NewAccount,
    /// To the account of an earlier import.
    ExistingAccount,
    /// Nowhere: there is nothing new.
    Nothing,
    /// Nowhere: see [`PaperImportReport::conflict`].
    Conflict,
}

/// An account in an import report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PaperImportAccount {
    /// Id.
    pub id: String,
    /// Name.
    pub name: String,
}

/// A symbol in an import report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PaperImportSymbol {
    /// As written in the file.
    pub source: String,
    /// In the account.
    pub symbol: Symbol,
    /// Another source of the same pair than the file names.
    pub substitute: bool,
    /// Imported orders.
    pub orders: u32,
    /// Realised P&L before commission.
    pub realized_pnl: Decimal,
    /// Value of one unit per point.
    pub multiplier: Decimal,
    /// The multiplier was computed from the margins in the file.
    pub multiplier_from_file: bool,
}

/// A position that is open after an import.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PaperImportPosition {
    /// The symbol.
    pub symbol: Symbol,
    /// Negative for a short.
    pub quantity: Decimal,
    /// Average price.
    pub average_price: Decimal,
}

/// What an import does or did.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PaperImportReport {
    /// Where the orders go.
    pub target: PaperImportTarget,
    /// The existing account that takes or has them.
    pub account: Option<PaperImportAccount>,
    /// Why the file cannot be imported and what to do.
    pub conflict: Option<String>,
    /// Imported orders.
    pub orders: u32,
    /// Orders that were imported before.
    pub already_imported: u32,
    /// Cancelled, rejected and working orders.
    pub not_executed: u32,
    /// Lines left out in all.
    pub skipped_total: u32,
    /// The first 200 of them.
    pub skipped: Vec<SkippedLine>,
    /// What had to be assumed.
    pub warnings: Vec<String>,
    /// The account's currency.
    pub currency: String,
    /// The highest leverage in the file.
    pub leverage: Decimal,
    /// Balance before the first imported order.
    pub balance_before: Decimal,
    /// Balance after the last one.
    pub balance_after: Decimal,
    /// Realised P&L before commission.
    pub realized_pnl: Decimal,
    /// Commission.
    pub commission: Decimal,
    /// Time of the first imported order, UTC ms.
    pub first_at: Option<TimestampMs>,
    /// Time of the last one, UTC ms.
    pub last_at: Option<TimestampMs>,
    /// The symbols, most orders first.
    pub symbols: Vec<PaperImportSymbol>,
    /// Positions open afterwards.
    pub positions: Vec<PaperImportPosition>,
}

/// The result of an import.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PaperImportResult {
    /// What happened.
    pub report: PaperImportReport,
    /// The account with the orders; `None` when nothing was imported.
    pub account: Option<PaperAccount>,
}

impl Client {
    /// Reads an exported watchlist. Changes nothing.
    pub async fn read_watchlist_file(&self, content: String) -> Result<WatchlistImport> {
        let body = json!({ "content": content });
        self.fetch(Request::new(Method::POST, &["imports", "watchlist"]).json(&body)?)
            .await
    }

    /// What [`Client::import_paper_history`] would do. Changes nothing.
    pub async fn preview_paper_import(
        &self,
        request: PaperImportRequest,
    ) -> Result<PaperImportReport> {
        let path = ["imports", "paper", "preview"];
        self.fetch(Request::new(Method::POST, &path).json(&request)?)
            .await
    }

    /// Imports a trading history. Repeating it adds nothing twice.
    pub async fn import_paper_history(
        &self,
        request: PaperImportRequest,
    ) -> Result<PaperImportResult> {
        self.fetch(Request::new(Method::POST, &["imports", "paper"]).json(&request)?)
            .await
    }
}
