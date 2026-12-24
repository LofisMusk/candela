# UI design spec

**Principle: it should feel like the charting platform traders already know.** Dense, flat, calm, fast. Every pixel serves the chart. Layout, panel placement and interaction patterns follow the TradingView conventions closely; visuals (icons, logo, name) are our own.

## Hard rules (no "AI slop")

- No gradients, glows, glassmorphism on desktop or web, neon accents, emoji in UI, or drop shadows beyond a subtle 1px elevation on popovers.
- No big rounded cards, no hero sections, no illustrations, no marketing copy inside the app.
- Corner radius: 4px for controls, 6px for popovers and dialogs. Spacing on a 4px grid. Dense toolbars (36–38px high).
- Font: the system UI font (SF Pro, Segoe UI Variable, Cantarell/Inter on Linux, `system-ui` on the web). Numbers use **tabular figures**.
- Icons: **[Lucide](https://lucide.dev)** (ISC, some icons MIT), one set everywhere. **Never copy TradingView icons.**
  - Pick the icon that shows what the button **does** or the thing it opens, not one that looks good, and look at it next to its neighbours at its real size: two buttons side by side must never look alike.
  - What Lucide does not have (Fibonacci tools, patterns, positions, most chart types) we draw by its rules: 24px grid, 2px stroke, round caps and joins, about 1px of padding, 2px between separate shapes, no fills except solid candles and the flyout marker. Points of a drawing are circles of radius 2; chart types stand on the axis of Lucide's `chart-line`.
  - Sizes: 18px in toolbars and menus, 24px in icon bars and phone tabs, 14–16px in dense rows. The stroke is **1.5px on screen** from 18px up, so large icons are not bolder than small ones, and Lucide's own 2 units of the grid below that.
- Motion: fast and functional only (≤150 ms), honouring "reduce motion".

## Colour tokens

| Token | Dark | Light |
|---|---|---|
| `bg.chart` | `#0F0F0F` | `#FFFFFF` |
| `bg.panel` | `#131722` | `#FFFFFF` |
| `bg.toolbar` | `#131722` | `#FFFFFF` |
| `bg.hover` | `#2A2E39` | `#F0F3FA` |
| `border` | `#2A2E39` | `#E0E3EB` |
| `text.primary` | `#D1D4DC` | `#131722` |
| `text.secondary` | `#787B86` | `#6A6D78` |
| `accent` | `#2962FF` | `#2962FF` |
| `up` | `#089981` | `#089981` |
| `down` | `#F23645` | `#F23645` |
| `grid` | `#1E222D` | `#F0F3FA` |
| `crosshair` | `#9598A1` | `#9598A1` |

Tokens live in one place per platform and are generated from `docs/design-tokens.json` (to be created by the first UI session). The chart renderer reads the same tokens.

## Desktop and web layout

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ Top toolbar: [symbol ▾][+ compare] [1m 5m 15m 1h 4h D ▾] [chart type ▾]      │
│              [ƒ Indicators] [templates] [alert ⏰] [replay ⏪]   … [layout ▾] [⚙] [ ⛶ ] │
├──┬────────────────────────────────────────────────────────┬──┬───────────────┤
│L │                                                        │  │ Right panel   │
│e │                                                        │R │ (one at once):│
│f │                  CHART (panes, scales)                 │a │ watchlist,    │
│t │                                                        │i │ details,      │
│  │                                                        │l │ alerts,       │
│t │                                                        │  │ object tree,  │
│o │                                                        │i │ journal       │
│o │                                                        │c │               │
│l │────────────────────── indicator panes ─────────────────│o │               │
│s │                                                        │n │               │
│  ├────────────────────────────────────────────────────────┤s │               │
│  │ date range [1D 5D 1M 3M 6M YTD 1Y 5Y All]  time zone   %  log  auto        │
├──┴────────────────────────────────────────────────────────┴──┴───────────────┤
│ Bottom panel (collapsible, tabs): Pine Editor | Strategy Tester | Paper Trading | Journal │
└──────────────────────────────────────────────────────────────────────────────┘
```

- **Chart area:** one to four charts (layout button). With several, a 1 px accent border marks the active one, and the toolbars, panels and shortcuts work on it. The layout menu lists the splits and, under the heading "Sync", checkboxes for what the charts share: Symbol, Interval, Crosshair, Time. The menu stays open while they are ticked; with one chart they are disabled.
- **Left toolbar:** drawing tool groups (cursor, lines, fib/gann, patterns, shapes/text, measure, zoom, magnet, lock, hide, delete). Groups open flyouts with the last-used tool remembered. Every tool in a flyout has a star that adds it to the favorites or takes it off; the flyout stays open.
- **Favorites bar:** appears over the chart area with the first favorite tool and goes with the last one. One bar for all charts, tools in the order they were added; a click works like in the left toolbar. First a handle (drag it, or focus it and use the arrow keys: 16 px, with Shift 1 px; `Esc` cancels a drag), then collapse (to the handle and a star that opens it again), turn (horizontal or vertical), then the tools. 30 px buttons with 18 px icons, 44 px under a finger.
  - It never leaves the chart area. Near the right or the bottom edge it keeps its distance to that edge, so it unfolds and turns to the inside; when the area shrinks it moves in, and goes back when there is room again. Tools that do not fit wrap, then scroll. Where fewer than three tools fit below each other it stays horizontal.
  - It lies above the charts and below the style bar, menus and dialogs.
  - Favorites, position, collapsed and direction are remembered on this device per user, not synced. The phone layout has no bar and no stars: it would cover the chart, and the tools are in the bottom sheet.
- **Right icon rail:** a button opens its panel in the right panel, the button of the open panel closes it. Then only the rail stays and the chart takes the space. A "×" inside a panel closes it too; it does not go back to the panel before. Whatever needs a panel (an alert toast, the buy and sell keys, "Objects on the chart") opens it. The panel's left edge resizes it (320–600 px, less in small windows). Panel, state and width are remembered per device.
- **Watchlist:** rows are dragged to another place, a section header with all its rows. An accent line shows where they go, the dragged rows are dimmed, the list scrolls near its edges and `Esc` cancels. A section fits only between sections. "Move up/down" in the row's menu does the same without dragging.
- **Style bar:** floats over the chart while a drawing is selected. It starts with the templates of the drawing's kind (Save as…, Reset to default, the saved ones with apply, overwrite, rename, delete), then the settings of the kind, lock and delete. A new drawing starts with the style last used for its kind. On phones the bar sits at the bottom of the chart and the templates open as a sheet.
- **Right icon rail:** switches the right panel. The panel is resizable and can collapse to the rail.
- **Bottom panel:** tabs with resizable height; Paper Trading shows positions, orders, history and account summary, with an account switcher.
- **Dialogs:** symbol search (opens when you start typing on the chart or click its title; see [Symbol search](#symbol-search)), indicators (search + categories + "My scripts"), indicator settings (Inputs / Style / Visibility tabs), chart settings (Symbol / Status line / Scales / Appearance / Trading), alerts.
- **Settings and account** are separate windows or pages, never inside the chart view.
- macOS: real menu bar, native windows/tabs, sidebar material where appropriate. Windows: Mica backdrop on the window and title bar only, Fluent controls. Linux: libadwaita header bar and adaptive layouts.

### Symbol search

- **Empty field:** "Recent", the symbols picked last in the search, newest first (12 at most; "×" or `Delete` removes one, "Clear" all), then "Popular" to fill up to 12 rows; with more than 6 recent symbols "Popular" is left out. Adding a symbol to the watchlist with "+" does not make it recent.
- **Typing:** matching recent and popular symbols show with the first letter, without waiting for the server: by the start of the ticker or of a word of the name, 6 at most. Order: typed in full, recent, popular by ticker, popular by name. The server's results join below, without the symbols already shown. An error or "Searching…" shows under the rows.
- **Nothing jumps:** rows on screen keep their place, the dialog keeps its size, and a highlight never moves by itself.
- **What `Enter` picks:** the highlighted row, never another. A symbol typed in full (`F`, `NQ1!`, `BTC` for Bitcoin) is highlighted at once. For anything else the highlight waits for the server, which may know a ticker spelled exactly like that (`MET` is MetLife, not the start of META): that row gets it, or else the first one. After 1.5 s without an answer the first suggestion gets it. `Enter` before that is remembered until the answer; arrows and clicks always work at once.
- On phones the same as a full screen, without scrolling to the highlight.

### Chart loading

- A 2 px bar at the top edge while a request is on its way. After 3 s without bars one line says who the chart waits for: "Waiting for Yahoo…".
- After a failure: one sentence that names the source that did not answer ("Yahoo did not answer.", or the Candela server when that was it), below it "Trying again in 8 s" and the button "Try again". The chart retries by itself after 2 s, doubling to 60 s, never sooner than the server asks, and stops when the symbol or timeframe changes. What cannot get better (an unknown symbol, a used-up budget) has no countdown; a button only where the user can fix it (a rejected key).
- Plain text in the middle of an empty chart, no card and no icon. A chart that shows bars of its symbol and timeframe keeps them, with the same words as a small note at the bottom left. Bars of another symbol or timeframe go once the chart says that it waits.
- Every chart of a layout has its own state. Under a finger the button is 44 px high.

## Mobile layout (iOS / Android)

Native navigation with a bottom tab bar (Android: Material 3 navigation bar; the iPhone has its own, see below). Phone tabs:

1. **Watchlist**: lists, quotes, sparkline, swipe actions. Tap opens the chart, hold and drag moves a row or a section.
2. **Chart**: full-bleed chart. A compact top bar (symbol, interval, chart type, indicators). Drawing tools in a bottom sheet or floating toolbar. Landscape gives a full-screen chart.
3. **Trade**: paper accounts, positions, orders, order ticket (as a sheet).
4. **Alerts**: list, create/edit (sheet), history.
5. **More**: journal, Pine scripts library, account, settings, server connection.

**iPhone app (owner, Dec 2026): Candela's screens, Apple's glass bars.** Flat screens on neutral graphite in the dark (`#121212`, not the web's navy panels; white in the light), 6 px corners, 1 px lines, in-screen tabs with an accent underline, no system grouped lists. The bars are the system's Liquid Glass: the tab bar, the navigation bars and the chart's bars. Keyboard, menus, sheets and alerts are the system's. Simple words for people who are new to trading. The theme follows the system.

- Tab bar: Watchlist, Trade, Alerts, More. The chart is no tab: it opens over everything at full screen (from a watchlist row, or the minimized chart in the tab bar's accessory: logo, symbol, interval, price) and hides the tab bar. An arrow in its top left corner minimizes it.
- Above the chart, as on the website's status line: the arrow, the logo, the symbol, interval and exchange; the chart's own status line under it shows the prices and the indicators.
- Under the chart, one glass bar: logo and symbol (a tap opens the search), interval (a tap opens a grid of intervals by name: "1 hour", "1 day"), **Draw** (a glass row over the bar: Select, the tools, keep drawing, hide all, and on its right the magnet and 45° snapping, since a phone has no `Shift`; a selected drawing shows a glass bar at the top of the chart with colour, line, extend, settings, lock and delete, and its settings sheet has the rest: background and opacity, extend left and right, text, levels, labels, hide, clone), **Trade** (one button: the order ticket, where Buy or Sell is picked), and "…": indicators, alert, chart type, objects on the chart, price scale. Holding the symbol or the interval turns it into a slider: move left or right through the watchlist or the intervals, let go to switch. Later in "…": compare, replay, chart split, chart settings, Pine editor.
- Logos: round, before the symbol, the first letter where there is none. A logo with its own background fills the circle (cropped slightly so its rim does not show); a transparent one sits on a white plate. Elbstream's pictures only where their credit link is on screen (watchlist and search show it at the bottom then); on the chart's bars the letter stands in for them.
- Sign-in: the name with its two-candle mark, the fields, one button; the server is candelatrade.online unless changed in a small line at the bottom.

The **mobile web app (PWA, M1)** uses this same tab structure and screen split, built with our own flat tokens instead of platform materials.

Tablets (iPad, Android tablets) use a sidebar plus chart, closer to the desktop layout. Settings use standard platform settings patterns (grouped lists / preference screens). Use native sheets, menus, context menus, haptics, Dynamic Type and Material You colour only for chrome, **never for chart colours**.

## Chart look

- Candles: body `up`/`down`, wick same colour, no border by default. Volume at 50% opacity in the main pane bottom 20%.
- The user can change the type of the main series, the candle parts (body, wick, border; each can be off), background, grid, crosshair and scale text. Colours that were not picked follow the theme. An unfinished Renko, line break, Kagi or point & figure bar is drawn at 45% opacity.
- Kagi lines are thick in `up` above the last shoulder and thin in `down` below the last waist. Line types use `accent`; baseline uses `up`/`down`.
- Price scale on the right, time scale at the bottom, last price label in candle colour, countdown to bar close under it.
- Crosshair: dashed, with value labels on both scales. Status line (top left): symbol, interval, exchange, OHLC values, change; one line per indicator with values and eye/settings/remove icons on hover. The title (symbol, interval, exchange) opens the symbol search for its chart on a click or tap; under the mouse it gets a pointer cursor and a faint background, and the crosshair hides so it does not strike the text through.
- Compared symbols: 2 px lines in their own colour (a fixed set, the user can change it), a status line and an axis label in that colour.
- Bar replay: a row under the chart with an accent top edge and the word "Replay" for as long as it is on, and "Replay" in the chart's status line. Order entry works on a practice account: the ticket and the Paper Trading panel carry the tag "Replay account" in the accent colour, the user's own paper accounts are out of reach, and until the start is picked a note stands in their place, never just greyed-out controls. The row shows the account's equity and open P&L (on phones a second line of the row). Leaving the replay after a trade opens "Replay results". Live prices of the symbols on the chart show as "—".
- Watermark: optional symbol watermark (off by default).
