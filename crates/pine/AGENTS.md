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

- **Parser golden tests** (`tests/golden.rs`): every `tests/scripts/*.pine` is parsed and its AST dump (`candela_pine::dump`: one node per line with `@line:col..line:col` spans, then diagnostics) is compared with `tests/expected/<name>.ast`. Scripts named `error_*` must produce diagnostics; all others must parse cleanly. The same file also parses every prefix of every script (editor use: no panics on partial input) and checks deep nesting.
- **Runtime golden tests** (later): `tests/scripts/*.pine` + `tests/expected/*.json` (plot values on a fixed bar set from `tests/data/`).
- Update goldens with `UPDATE_GOLDEN=1 cargo test -p candela-pine`, and review the diff.
- Fuzz the lexer and parser (`cargo fuzz`, later).

## Status

- **Done:** lexer (`src/lexer.rs`), AST (`src/ast.rs`), parser with error recovery (`src/parser.rs`), AST dump (`src/dump.rs`). Public API: `parse(src) -> Parsed { script, diagnostics }`, `lex(src)`, `dump(src, &parsed)`, `LineIndex` for line/column. The front-end uses only `std`; the crate builds for `wasm32-unknown-unknown`.
- **Next:** resolver / type checker → runtime core → `ta.*`/`math.*` built-ins → plot outputs.

## Front-end notes and gotchas

- **Layout is decided in the lexer.** It emits `Newline` / `Indent` / `Dedent`; the parser never looks at whitespace. A tab advances to the next multiple of 4 columns. A line indented by a non-multiple of 4 continues the previous line. Inside `(`/`[` a line also continues when it is indented deeper than the current block or starts with `)`/`]` (Pine v6 accepts wrapped arguments at 4 spaces and a closing `)` at column 0). An unclosed bracket ends at the next line that starts a statement, so one missing `)` does not swallow the rest of the file.
- **Contextual keywords.** Only `and or not if else switch for while break continue var varip true false` are lexer keywords. `type`, `enum`, `method`, `import`, `export`, `as`, `to`, `by`, `in` and the qualifiers `const input simple series` are identifiers that the parser recognises by position (`input` is also the `input.*` namespace). `na` is a literal unless it is called (`na(x)`).
- **Declaration vs expression** is decided by token lookahead: `[qualifier] [type] name =` is a declaration; `name(...) =>` is a function definition; `[a, b] =` is tuple destructuring. Types may be dotted (`chart.point`, `lib.Type`), generic (`map<string, float>`) or legacy arrays (`float[]`).
- **Generic calls** (`array.new<float>()`) are recognised only when `<types>` is directly followed by `(`, so `a < b` stays a comparison.
- **`if`/`switch`/`for`/`while` are expressions** (`ExprKind`), allowed at the start of a statement and right after `=`, `:=` and `=>`. One-line bodies after `=>` (functions, switch cases) are a `Block` like indented ones. Several statements may share a line, separated by commas.
- **String escapes:** `\n`, `\t`, `\\`, `\"`, `\'`. Any other backslash sequence is kept verbatim so regex patterns like `"\d+"` survive (assumption; revisit if the reference says otherwise).
- **Colours** are stored as `0xRRGGBBAA`; `#RRGGBB` gets alpha `FF`.
- **Error recovery:** one diagnostic per failed statement; the parser then skips to the end of the logical line plus any block (and `else` branches) belonging to it. Nesting is capped (`MAX_DEPTH`) to keep recursion safe on the small WASM stack. `//@version` below 5 is reported with a "convert to v6" message.
- Spans are byte offsets (`u32`). `LineIndex` gives 1-based line and character column; the WASM layer must convert to UTF-16 offsets for browser editors.
