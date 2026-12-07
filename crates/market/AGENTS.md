# crates/market: market data providers

Read first: [docs/data-providers.md](../../docs/data-providers.md), [docs/architecture.md](../../docs/architecture.md).

This crate is used **only by the server**. It contains the `Provider` trait and one module per provider. Apps never call providers directly.

## Contract

```rust
#[async_trait]   // or native async fn in traits
pub trait Provider: Send + Sync {
    fn id(&self) -> ProviderId;                       // "BINANCE", "ALPACA", "YAHOO", ...
    fn capabilities(&self) -> Capabilities;           // timeframes, max history, delay, needs_key
    async fn search(&self, query: &str) -> Result<Vec<Instrument>>;
    async fn instrument(&self, ticker: &str) -> Result<Instrument>;
    async fn history(&self, req: HistoryRequest) -> Result<Vec<Bar>>;   // handles pagination
    async fn subscribe(&self, req: StreamRequest) -> Result<BoxStream<'static, Result<StreamEvent>>>;
}
```

Credentials are passed per call or per provider instance (one instance per user key set); the server decides. Never log keys or full signed URLs.

## Rules

- Respect rate limits: a token bucket per provider and key, plus backoff on HTTP 429 and 5xx.
- Normalise everything to `candela-model` types (UTC ms, `f64` prices, volume as `f64`).
- Bars the provider doesn't natively support (e.g. 2h, 3m) are **resampled** from smaller bars here, in one shared resampler.
- Tests use **recorded fixtures** (JSON in `tests/fixtures/<provider>/`) with no network in CI. Live tests sit behind `#[ignore]` and an env var.
- Yahoo is unofficial and best-effort: isolate it, expect breakage, and degrade gracefully.

## Status

Not started. First session: model types + Binance (no key) + Alpaca + resampler.
