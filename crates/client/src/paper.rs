//! Paper trading over REST (`docs/api-paper.md`). The orders fill on the server;
//! follow an account live with [`MarketStream::account`](crate::MarketStream::account).
//!
//! Money is `Decimal` throughout, and the types of orders, fills and events are
//! those of the engine itself (`candela-paper`).

use candela_model::{Symbol, TimestampMs};
use candela_paper::{
    AccountConfig, AccountSummary, EventRecord, Fill, Order, OrderId, OrderModify, OrderRequest,
    PositionView,
};
use reqwest::Method;
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::http::Request;
use crate::{Client, Result};

/// A paper account with its current state.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PaperAccount {
    /// Id.
    pub id: String,
    /// Name, unique per user.
    pub name: String,
    /// When it was opened, UTC ms.
    pub created_at: TimestampMs,
    /// Its settings.
    pub config: AccountConfig,
    /// Balance, equity and margin at the last prices.
    pub summary: AccountSummary,
    /// Open positions.
    pub positions: Vec<PositionView>,
    /// Open orders.
    pub orders: Vec<Order>,
}

/// A fill in the history.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PaperFill {
    /// Its place in the account's event log.
    pub seq: u64,
    /// When, UTC ms.
    pub time: TimestampMs,
    /// The fill.
    pub fill: Fill,
}

/// A page of fills, newest first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PaperFillsPage {
    /// The fills.
    pub fills: Vec<PaperFill>,
    /// Pass it as `before` for the next, older page; `None` on the last one.
    pub next_before: Option<u64>,
}

/// A page of the event log, newest first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PaperEventsPage {
    /// The events, without kinds this version does not know.
    #[serde(deserialize_with = "known_events")]
    pub events: Vec<EventRecord>,
    /// Pass it as `before` for the next, older page; `None` on the last one.
    pub next_before: Option<u64>,
}

/// Leaves out what a newer server may add, instead of losing all of it.
pub(crate) fn known_events<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<EventRecord>, D::Error> {
    let events = Vec::<Value>::deserialize(deserializer)?;
    Ok(events
        .into_iter()
        .filter_map(|event| {
            serde_json::from_value(event)
                .inspect_err(|err| tracing::debug!(error = %err, "unknown paper event"))
                .ok()
        })
        .collect())
}

const ACCOUNTS: [&str; 2] = ["paper", "accounts"];

fn request(method: Method, account: &str, rest: &[&str]) -> Request {
    Request::new(method, &[&ACCOUNTS, &[account][..], rest].concat())
}

impl Client {
    /// The user's paper accounts, oldest first.
    pub async fn paper_accounts(&self) -> Result<Vec<PaperAccount>> {
        self.fetch(Request::get(&ACCOUNTS)).await
    }

    /// Opens an account (at most 20 per user).
    pub async fn create_paper_account(
        &self,
        name: String,
        config: AccountConfig,
    ) -> Result<PaperAccount> {
        let body = json!({ "name": name, "config": config });
        self.fetch(Request::new(Method::POST, &ACCOUNTS).json(&body)?)
            .await
    }

    /// One account.
    pub async fn paper_account(&self, account: String) -> Result<PaperAccount> {
        self.fetch(request(Method::GET, &account, &[])).await
    }

    /// Renames an account or replaces its settings, or both. The new settings
    /// apply to the next fills; the starting balance to the next reset.
    pub async fn update_paper_account(
        &self,
        account: String,
        name: Option<String>,
        config: Option<AccountConfig>,
    ) -> Result<PaperAccount> {
        let body = json!({ "name": name, "config": config });
        self.fetch(request(Method::PATCH, &account, &[]).json(&body)?)
            .await
    }

    /// Deletes an account with its history. Journal entries stay.
    pub async fn delete_paper_account(&self, account: String) -> Result<()> {
        self.call(request(Method::DELETE, &account, &[])).await?;
        Ok(())
    }

    /// Drops positions and orders and sets the balance, by default to the
    /// configured starting balance.
    pub async fn reset_paper_account(
        &self,
        account: String,
        starting_balance: Option<Decimal>,
    ) -> Result<PaperAccount> {
        let body = json!({ "starting_balance": starting_balance });
        self.fetch(request(Method::POST, &account, &["reset"]).json(&body)?)
            .await
    }

    /// Adds money (a positive amount).
    pub async fn deposit(
        &self,
        account: String,
        amount: Decimal,
        note: Option<String>,
    ) -> Result<PaperAccount> {
        let body = json!({ "amount": amount, "note": note });
        self.fetch(request(Method::POST, &account, &["deposit"]).json(&body)?)
            .await
    }

    /// Takes money out (a positive amount, at most the free margin).
    pub async fn withdraw(
        &self,
        account: String,
        amount: Decimal,
        note: Option<String>,
    ) -> Result<PaperAccount> {
        let body = json!({ "amount": amount, "note": note });
        self.fetch(request(Method::POST, &account, &["withdraw"]).json(&body)?)
            .await
    }

    /// Places an order. It comes back unfilled: also a market order fills with
    /// the next trade, which the live account reports.
    ///
    /// After [`Error::Network`](crate::Error::Network) or a timeout the order may
    /// have been placed all the same: look at the account before trying again.
    pub async fn place_order(&self, account: String, order: OrderRequest) -> Result<Order> {
        self.fetch(request(Method::POST, &account, &["orders"]).json(&order)?)
            .await
    }

    /// Places two orders of which one cancels the other (OCO).
    pub async fn place_oco(
        &self,
        account: String,
        first: OrderRequest,
        second: OrderRequest,
    ) -> Result<Vec<Order>> {
        let body = json!({ "orders": [first, second] });
        self.fetch(request(Method::POST, &account, &["oco"]).json(&body)?)
            .await
    }

    /// Changes an open order; what is `None` stays.
    pub async fn modify_order(
        &self,
        account: String,
        order: OrderId,
        change: OrderModify,
    ) -> Result<Order> {
        let path = ["orders", &order.0.to_string()];
        self.fetch(request(Method::PATCH, &account, &path).json(&change)?)
            .await
    }

    /// Cancels an open order.
    pub async fn cancel_order(&self, account: String, order: OrderId) -> Result<()> {
        let path = ["orders", &order.0.to_string()];
        self.call(request(Method::DELETE, &account, &path)).await?;
        Ok(())
    }

    /// Closes a position with a market order. `NotFound` when there is none.
    pub async fn close_position(&self, account: String, symbol: Symbol) -> Result<Order> {
        let path = ["positions", &symbol.to_string(), "close"];
        self.fetch(request(Method::POST, &account, &path)).await
    }

    /// Fills, newest first; `limit` is 100 by default and at most 500.
    pub async fn paper_fills(
        &self,
        account: String,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> Result<PaperFillsPage> {
        let req = request(Method::GET, &account, &["fills"])
            .query_opt("before", before)
            .query_opt("limit", limit);
        self.fetch(req).await
    }

    /// The account's complete history, newest first; pages as in
    /// [`Client::paper_fills`].
    pub async fn paper_events(
        &self,
        account: String,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> Result<PaperEventsPage> {
        let req = request(Method::GET, &account, &["events"])
            .query_opt("before", before)
            .query_opt("limit", limit);
        self.fetch(req).await
    }
}
