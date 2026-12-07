# crates/pine: Pine Script v6 interpreter

Read first: [docs/pine.md](../../docs/pine.md) (scope and phases).

## Legal and source rules

- Implement from the **public Pine v6 reference manual and user manual**. Don't copy code from other Pine implementations unless their license is compatible (MIT/Apache/BSD), and record any such source in `NOTICE`. Never use TradingView code.
- Test scripts in `tests/scripts/` must be written by us or carry a compatible license with attribution.

## Pipeline

```
source ─► lexer (indent-aware tokens) ─► parser (AST + spans) ─► resolver / type checker
       ─► lowering to IR ─► runtime (bar-by-bar VM) ─► outputs (plots, drawings, alerts, strategy orders)
```

- **Lexer:** Pine's indentation blocks (4 spaces or 1 tab), line continuation (wrapped lines indented by a non-multiple of 4), `//` comments, annotations (`//@version=6`, `//@description`, …), string escapes, colour literals `#RRGGBB[AA]`.
- **Type checker:** type and qualifier inference (`const < input < simple < series`), overload resolution for built-ins, compile errors with spans and messages close to what Pine users expect.
- **Runtime:** executes the script once per bar; series values have history; built-in function calls with state (e.g. `ta.ema`) keep state **per call site**; `var`/`varip` semantics; `na` propagation; safety limits (loop iterations, execution time per bar, max bars back).
- Built-ins are registered in a table (name, signatures, qualifiers, implementation) so adding one never touches the parser.

## Outputs

The runtime produces a `ScriptOutput` per bar update: plot values, shapes, drawings (line/label/box/table objects with ids), alert events and strategy orders. `candela-chart` renders plots and drawings; `candela-paper` executes strategy orders; the server consumes alert events.

## Tests

- **Golden tests:** `tests/scripts/*.pine` + `tests/expected/*.json` (plot values on a fixed bar set from `tests/data/`). Update goldens with `UPDATE_GOLDEN=1 cargo test -p candela-pine`, and review the diff.
- Error tests: scripts that must fail with a given message and span.
- Fuzz the lexer and parser (`cargo fuzz`, later).

## Status

Not started. Phase 1 order: lexer → parser → type checker → runtime core → `ta.*`/`math.*` built-ins → plot outputs.
