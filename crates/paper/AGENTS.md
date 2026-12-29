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

**Engine implemented** (pure logic, compiles for `wasm32-unknown-unknown`, 39 tests). The crate docs (`src/lib.rs`) are the reference for the fill, margin and liquidation rules; keep them in sync with the code.

- `Engine` = one account. Commands: `place_order`, `place_oco`, `cancel_order`, `modify_order`, `close_position`, `expire_day_orders`, `expire_order`, `deposit`, `withdraw`, `reset`, `set_config`, `register_symbol` (tick size + multiplier). Data: `on_bar`, `on_tick`, `on_price`. Queries: `summary`, `positions`, `account`, `marks`.
- Event-sourced: every change is an `EventRecord { seq, time, event }`; `Account::apply` is the only mutator, `Account::from_events` / `Engine::restore` rebuild the ledger. Marks (last prices) are not in the log. Events and the `Account` snapshot are serde types; `Decimal`s serialise as JSON strings.
- Fill ids (`FillId`) and order ids are per-account, monotonic, never reused (also not after a reset): the journal references fills by `(account, fill id)`.
- Orders: market, limit, stop, stop-limit; GTC and Day (the host calls `expire_day_orders` at session end, or `expire_order` per order when it tracks each order's own session end, as the server does); reduce-only; brackets (TP limit + SL stop, reduce-only, OCO-linked, grow with partial entry fills, survive cancelling a partially filled entry); OCO pairs (a fill reduces the siblings by the filled quantity). Order prices are rounded to the nearest tick.
- Fill model: market orders fill at the next tick / next bar open; bars walk `open -> nearer extreme -> other extreme -> close` (ties: high first); jumps fill at the jump price, continuous moves at the order price; slippage in ticks or % on market/stop fills only; optional partial fills via `volume_limit` (fraction of bar/tick volume, one fill per order per data event).
- Commission: per order + per unit + % of notional, clamped to min/max per order, charged incrementally over partial fills; kept exact (no rounding to cents).
- Margin: margin used = notional at mark / leverage; fills that open or grow exposure are rejected (order cancelled) if equity would fall below margin used, and the same check refuses such an order when it is placed (`Error::InsufficientMargin`; at its limit/stop price, or the mark for market orders; not for reduce-only orders or symbols without a mark; `check_margin_on_place(false)` leaves it to the fill, which Pine's broker uses because it fills at its own prices); pending orders reserve nothing. Liquidation when equity <= margin used x `maintenance_margin` (default 0.5); exact intrabar liquidation price (rounded against the trader); gaps liquidate at the gap price and may leave a negative balance; everything is closed and all orders cancelled.
- `import`: order history from a file. `parse_order_history(text, &Timezone)` reads the CSV (columns by name, both decimal styles, issues per line instead of failing), `plan(engine, …)` turns the filled orders into ordinary events at their real times with `Fill::imported`, without slippage or margin checks. `HistoryOrder::key` identifies an order across files. Rules and how sure the format is: [docs/api-paper.md](../../docs/api-paper.md#import).
- `practice`: `Practice` is the account of one bar replay (web app, through `candela-wasm`): an `Engine` fed only with bars that have closed (`advance`), so an order fills from the next bar on and nothing depends on later prices. After a change of timeframe only prices after the last known one count (`seen_until`). `report` gives net P&L, trades from flat to flat, win rate, profit factor and the drawdown at bar closes. The rules are in the crate docs ("Bar replay"); exact-value tests in `tests/practice.rs`.

Not done yet (next sessions):
- Tiered commissions, liquidation fees, funding/borrow costs, margin-call warning events (before liquidation).
- FX conversion (all symbols are assumed to be quoted in the account currency) and quantity step / lot size validation.
- Pine `strategy.*` mapping (pyramiding, `strategy.entry` reversal semantics, `process_orders_on_close`) lives in the Pine workstream; `on_price` exists for fill-on-close.
- Negative prices are rejected (orders and data).
