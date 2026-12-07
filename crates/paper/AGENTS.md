# crates/paper: paper trading engine

A deterministic, pure (no I/O) engine that simulates an account: orders, fills, positions, P&L, fees, margin. It is used by:
- the **server** (authoritative state of users' paper accounts, fed with live ticks);
- **Pine `strategy.*`** backtests (fed with historical bars) through the same engine, so tester results and live paper trading behave alike.

## Features

- Several accounts per user: base currency, starting balance, reset, deposits/withdrawals (adjustments are logged).
- Order types: market, limit, stop, stop-limit; TIF (GTC, day); brackets (TP/SL) and OCO; reduce-only; partial fills (optional).
- Fill model: configurable slippage (ticks or %), fill on the next tick or bar, intrabar path assumptions for backtests (OHLC order heuristic, documented).
- Commission models: per order, per unit (share/contract), % of notional, tiered; min/max per order. Futures: contract multiplier and per-contract fees.
- Leverage and margin: per-account leverage, initial and maintenance margin, margin calls and **liquidation** rules; long/short.
- Journal hooks: every fill carries an id the journal can reference.

## Rules

- Money math uses `rust_decimal::Decimal`. Convert from `f64` prices once, at the boundary, rounded to the instrument's tick size.
- The engine is event-sourced: state = fold(events). This makes server persistence, replays and audits simple.
- Exact-value tests for every fee, margin and P&L scenario, including edge cases (flip long→short in one order, partial fill + cancel, liquidation gap).

## Status

Not started.
